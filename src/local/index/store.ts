/**
 * One Connected Folder's index database (docs/index-and-recall.md).
 *
 * It lives under the folder's machine-local state directory, never in the
 * folder, and is rebuildable: a database with another schema version, or one
 * SQLite identifies as corrupt or not a database, is deleted and made again.
 *
 * Extracted text is keyed by content hash, so a rename, a move, or a
 * duplicate costs nothing: files and Chat messages point at a sha256, and
 * chunks, full-text rows, and vectors belong to that sha256. Vectors are
 * keyed by embedder id, so a different embedder later re-embeds lazily.
 */

import { createHash, randomUUID } from "node:crypto";
import { existsSync, mkdirSync, rmSync } from "node:fs";
import { rm } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync, type StatementSync } from "node:sqlite";
import { deflateRawSync, inflateRawSync } from "node:zlib";

import { connectedFolderStateDir } from "../state-paths.js";
import { isPdfNotReadReason, pdfNotReadReasons, type PdfNotReadReason } from "./reader-contract.js";

/**
 * 2: code and data are indexed by words only (`code` kind); prose chunks are
 * embedded as at most six passages, stored one row per chunk as sign bits;
 * chunk text is stored once, deflated, under a contentless full-text index.
 * A version-1 index is deleted and rebuilt, never mixed.
 * 3: files keep a count of extraction attempts, so a file whose helper failed
 * is retried a few times instead of never.
 * 4: files keep when a retry is due, so retries are spaced by time and a file
 * given up on is tried again on a slow schedule.
 * 5: files record a read in progress, reads that never finished (the app
 * stopped), the launch of the last try, why a file was given up on, and how
 * many slow retries it has had, so a file that stops the app is tried a
 * bounded number of times and slow retries back off.
 * 6: one vector per prose chunk from the llama.cpp embedder, stored as 8-bit
 * integers with one scale; the sign-bit, per-passage, per-language vectors
 * of the macOS embedder are gone.
 * 7: chunks keep strikes against them: passes in which a chunk ended the
 * embedding worker on its own. Only a chunk struck in two passes is recorded
 * without a vector, and it is tried again on a slow schedule.
 * 8: files keep the reader version that read a PDF and the reader's tries of
 * its bytes, and why a PDF was not read. A version-7 index is migrated in
 * place: the columns are added and PDFs not indexed are read again.
 */
export const connectedFolderIndexSchemaVersion = 8;

/** Content kinds whose chunks are embedded (kept in step with `embeddedContentKinds` in extract.ts). */
const embeddedKindsSql = "('text', 'markdown', 'docx', 'pptx', 'pdf', 'chat')";
/** Only a file's first chunks are embedded (`maxEmbeddedChunksPerFile` in extract.ts); the rest are found by words. */
const maxEmbeddedOrdinal = 400;

export type IndexedFileStatus = "indexed" | "pending" | "not-downloaded" | "binary" | "too-large" | "unsupported" | "unreadable";
export const indexedFileStatuses: readonly IndexedFileStatus[] = ["indexed", "pending", "not-downloaded", "binary", "too-large", "unsupported", "unreadable"];

/** Where a chunk sits in its source. Every field is optional; a chunk carries the ones its kind has. */
export interface ChunkLocation {
  /** 1-based inclusive line range in a text or Markdown file. */
  lines?: { start: number; end: number };
  /** 1-based inclusive paragraph range in a word-processing document. */
  paragraphs?: { start: number; end: number };
  /** 1-based page of a PDF. */
  page?: number;
  /** 1-based slide of a presentation. */
  slide?: number;
  /** A spreadsheet's sheet name and 1-based inclusive row range. */
  sheet?: string;
  rows?: { start: number; end: number };
  /** Markdown or document headings enclosing the chunk, outermost first. */
  headings?: string[];
  /** 1-based part of a long Chat message. */
  part?: number;
}

export interface IndexedChunk {
  ordinal: number;
  location: ChunkLocation;
  text: string;
}

export interface IndexedFileRow {
  path: string;
  size: number;
  mtimeMs: number;
  sha256: string | null;
  status: IndexedFileStatus;
  indexedAt: string | null;
  /** Failed extraction attempts of this version (a helper that failed, not the file). */
  attempts?: number;
  /** Epoch milliseconds before which a retry is not made; null when the file waits on nothing. */
  retryAfter?: number | null;
  /** A read of this version has started and not settled; still set at the next pass, it never finished (the app stopped). */
  inProgress?: boolean;
  /** Reads of this version that never finished. */
  crashes?: number;
  /** The launch (see `nextLaunch`) of the last read begun. */
  attemptLaunch?: number;
  /**
   * Why an unreadable file was given up on: `stopped-the-app` (its reading
   * stopped the app), `failed` (the reads failed for reasons that can pass),
   * or why the PDF reader did not read it (reader-contract.ts).
   */
  reason?: "stopped-the-app" | "failed" | PdfNotReadReason | null;
  /** Slow retries made so far; each failure waits longer. */
  slowRetries?: number;
  /** The reader version (`indexReaderVersion`) whose outcome for a PDF is recorded. */
  readerVersion?: number;
  /** The reader's tries of these bytes that ended `timed-out` or `reader-ended`: 0, 1, or 2 (recorded). */
  readerTries?: number;
}

export interface IndexedChatRow {
  conversationId: string;
  messageId: string;
  role: string;
  createdAt: string;
  title: string;
  sha256: string;
}

export function chatMessageDigest(content: string): string {
  return createHash("sha256").update(`chat\0${content}`).digest("hex");
}

/** Bound parameters and the eligible content hashes, shared by both candidate lists. */
export function recallChunkScope(files: boolean, chats: boolean, path: string, exclude?: { id: string; from?: string }) {
  if (files && chats && !path && !exclude) return;
  const sources: string[] = [];
  const args: string[] = [];
  if (files) {
    sources.push("SELECT sha256 FROM files f WHERE f.status = 'indexed'" +
      (path ? " AND (f.path = ? OR instr(f.path, ?) = 1)" : ""));
    if (path) args.push(path, path + "/");
  }
  if (chats && !path) {
    sources.push("SELECT sha256 FROM chat_messages m" +
      (exclude ? " WHERE (m.conversation_id <> ?" + (exclude.from ? " OR m.created_at < ?" : "") + ")" : ""));
    if (exclude) { args.push(exclude.id); if (exclude.from) args.push(exclude.from); }
  }
  return { sql: sources.join(" UNION ALL ") || "SELECT NULL WHERE 0", args };
}

export interface ChunkHitRow {
  chunkId: number;
  sha256: string;
  ordinal: number;
  location: ChunkLocation;
  text: string;
}

export function connectedFolderIndexDir(connectedFolderRoot: string): string {
  return join(connectedFolderStateDir(connectedFolderRoot), "index");
}

export function connectedFolderIndexFile(connectedFolderRoot: string): string {
  return join(connectedFolderIndexDir(connectedFolderRoot), "index.sqlite");
}

/** Removes a Connected Folder's index; it is rebuildable, so this never needs a recovery copy. */
export async function deleteConnectedFolderIndex(connectedFolderRoot: string): Promise<void> {
  await rm(connectedFolderIndexDir(connectedFolderRoot), { recursive: true, force: true });
}

const schema = `
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE files (
  path TEXT PRIMARY KEY,
  size INTEGER NOT NULL,
  mtime_ms REAL NOT NULL,
  sha256 TEXT,
  status TEXT NOT NULL,
  indexed_at TEXT,
  attempts INTEGER NOT NULL DEFAULT 0,
  retry_after REAL,
  in_progress INTEGER NOT NULL DEFAULT 0,
  crashes INTEGER NOT NULL DEFAULT 0,
  attempt_launch INTEGER NOT NULL DEFAULT 0,
  reason TEXT,
  slow_retries INTEGER NOT NULL DEFAULT 0,
  reader_version INTEGER NOT NULL DEFAULT 0,
  reader_tries INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX files_sha256 ON files(sha256);
CREATE TABLE conversations (
  conversation_id TEXT PRIMARY KEY,
  size INTEGER NOT NULL,
  mtime_ms REAL NOT NULL,
  title TEXT NOT NULL
);
CREATE TABLE chat_messages (
  conversation_id TEXT NOT NULL,
  message_id TEXT NOT NULL,
  role TEXT NOT NULL,
  created_at TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  PRIMARY KEY (conversation_id, message_id)
);
CREATE INDEX chat_messages_sha256 ON chat_messages(sha256);
CREATE TABLE contents (
  sha256 TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  chunk_count INTEGER NOT NULL,
  truncated INTEGER NOT NULL,
  extracted_at TEXT NOT NULL
);
CREATE TABLE chunks (
  id INTEGER PRIMARY KEY,
  sha256 TEXT NOT NULL,
  ordinal INTEGER NOT NULL,
  location TEXT NOT NULL,
  -- The chunk's text, raw-deflated: it is read back only for excerpts and embedding.
  body BLOB NOT NULL,
  UNIQUE (sha256, ordinal)
);
-- Contentless: the full-text index keeps only its index, never a copy of the text.
CREATE VIRTUAL TABLE chunk_text USING fts5(text, content = '', contentless_delete = 1, tokenize = 'porter unicode61');
-- One row per chunk the embedder has seen: its encoded vector, or an empty
-- blob when the embedder gave none for it.
CREATE TABLE vectors (
  chunk_id INTEGER NOT NULL,
  embedder TEXT NOT NULL,
  encoded BLOB NOT NULL,
  PRIMARY KEY (chunk_id, embedder)
) WITHOUT ROWID;
-- Passes in which a chunk ended the embedding worker on its own, the pass of
-- the last strike (a struck chunk waits for the next pass), and when a chunk
-- recorded without a vector after two strikes is tried again.
CREATE TABLE embed_strikes (
  chunk_id INTEGER NOT NULL,
  embedder TEXT NOT NULL,
  strikes INTEGER NOT NULL,
  pass INTEGER NOT NULL,
  retry_after REAL,
  slow_retries INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (chunk_id, embedder)
) WITHOUT ROWID;
`;

/**
 * A short-lived handle: open for one sync or one query, then close. No handle
 * outlives the operation, so a removal, a relocation, or a restore never
 * finds the database held open.
 */
export class ConnectedFolderIndexStore {
  readonly #db: DatabaseSync;
  readonly #statements = new Map<string, StatementSync>();

  /** The database file this handle reads. */
  readonly file: string;

  private constructor(db: DatabaseSync, file: string) {
    this.#db = db;
    this.file = file;
  }

  /** Opens (creating or rebuilding as needed). `create: false` returns null when no index exists yet. */
  static open(connectedFolderRoot: string, options: { create?: boolean } = {}): ConnectedFolderIndexStore | null {
    const file = connectedFolderIndexFile(connectedFolderRoot);
    if (options.create === false && !existsSync(file)) return null;
    for (let attempt = 0; ; attempt++) {
      let db: DatabaseSync | null = null;
      try {
        mkdirSync(connectedFolderIndexDir(connectedFolderRoot), { recursive: true });
        db = new DatabaseSync(file);
        db.exec("PRAGMA busy_timeout = 2000");
        // Smaller, more frequent checkpoints: one commit never copies megabytes of log back at once.
        db.exec("PRAGMA wal_autocheckpoint = 128");
        const version = Number((db.prepare("PRAGMA user_version").get() as { user_version: number }).user_version);
        if (version === 0) {
          const tables = db.prepare("SELECT count(*) AS n FROM sqlite_master").get() as { n: number };
          if (Number(tables.n) !== 0) throw new UnsupportedIndexSchema("An index database without a schema version.");
          db.exec("PRAGMA journal_mode = WAL");
          db.exec("BEGIN");
          db.exec(schema);
          db.exec(`PRAGMA user_version = ${connectedFolderIndexSchemaVersion}`);
          db.exec("COMMIT");
        } else if (version === 7) {
          migrateFromSeven(db);
        } else if (version !== connectedFolderIndexSchemaVersion) {
          throw new UnsupportedIndexSchema("The index database has another schema version.");
        } else {
          db.prepare("SELECT 1 FROM chunks LIMIT 1").get();
        }
        return new ConnectedFolderIndexStore(db, file);
      } catch (error) {
        try { db?.close(); } catch { /* Already unusable. */ }
        // Node exposes SQLite's extended result in errcode; its low byte is the primary code.
        const sqlite = error as { code?: string; errcode?: number };
        const primary = sqlite.code === "ERR_SQLITE_ERROR" && sqlite.errcode !== undefined ? sqlite.errcode & 0xff : 0;
        if (!(error instanceof UnsupportedIndexSchema) && primary !== 11 && primary !== 26) throw error; // SQLITE_CORRUPT, SQLITE_NOTADB
        rmIndexFiles(file);
        if (attempt >= 1) throw error;
      }
    }
  }

  close(): void {
    this.#statements.clear();
    try { this.#db.close(); } catch { /* Closing twice is harmless. */ }
  }

  #prepare(sql: string): StatementSync {
    let statement = this.#statements.get(sql);
    if (!statement) { statement = this.#db.prepare(sql); this.#statements.set(sql, statement); }
    return statement;
  }

  transaction<T>(operation: () => T): T {
    this.#db.exec("BEGIN IMMEDIATE");
    try {
      // Any change to files, chunks, or vectors happens in a transaction, so
      // this token says when counts derived from them may have moved.
      this.setMeta("changeToken", randomUUID());
      const result = operation();
      this.#db.exec("COMMIT");
      return result;
    } catch (error) {
      try { this.#db.exec("ROLLBACK"); } catch { /* The failure is reported below. */ }
      throw error;
    }
  }

  getMeta(key: string): string | null {
    const row = this.#prepare("SELECT value FROM meta WHERE key = ?").get(key) as { value: string } | undefined;
    return row?.value ?? null;
  }

  setMeta(key: string, value: string): void {
    this.#prepare("INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value").run(key, value);
  }

  listFiles(): IndexedFileRow[] {
    return (this.#prepare("SELECT path, size, mtime_ms, sha256, status, indexed_at, attempts, retry_after, in_progress, crashes, attempt_launch, reason, slow_retries, reader_version, reader_tries FROM files").all() as Array<Record<string, unknown>>).map(fileRow);
  }

  getFile(path: string): IndexedFileRow | null {
    const row = this.#prepare("SELECT path, size, mtime_ms, sha256, status, indexed_at, attempts, retry_after, in_progress, crashes, attempt_launch, reason, slow_retries, reader_version, reader_tries FROM files WHERE path = ?").get(path) as Record<string, unknown> | undefined;
    return row ? fileRow(row) : null;
  }

  filesWithSha(sha256: string): IndexedFileRow[] {
    return (this.#prepare("SELECT path, size, mtime_ms, sha256, status, indexed_at, attempts, retry_after, in_progress, crashes, attempt_launch, reason, slow_retries, reader_version, reader_tries FROM files WHERE sha256 = ? AND status = 'indexed' ORDER BY path").all(sha256) as Array<Record<string, unknown>>).map(fileRow);
  }

  putFile(row: IndexedFileRow): void {
    this.#prepare(`INSERT INTO files (path, size, mtime_ms, sha256, status, indexed_at, attempts, retry_after, in_progress, crashes, attempt_launch, reason, slow_retries, reader_version, reader_tries) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(path) DO UPDATE SET size = excluded.size, mtime_ms = excluded.mtime_ms, sha256 = excluded.sha256, status = excluded.status, indexed_at = excluded.indexed_at, attempts = excluded.attempts, retry_after = excluded.retry_after,
        in_progress = excluded.in_progress, crashes = excluded.crashes, attempt_launch = excluded.attempt_launch, reason = excluded.reason, slow_retries = excluded.slow_retries,
        reader_version = excluded.reader_version, reader_tries = excluded.reader_tries`)
      .run(row.path, row.size, row.mtimeMs, row.sha256, row.status, row.indexedAt, row.attempts ?? 0, row.retryAfter ?? null, row.inProgress ? 1 : 0, row.crashes ?? 0, row.attemptLaunch ?? 0, row.reason ?? null, row.slowRetries ?? 0,
        row.readerVersion ?? 0, row.readerTries ?? 0);
  }

  markPending(path: string): void {
    this.#prepare("UPDATE files SET status = 'pending' WHERE path = ?").run(path);
  }

  deleteFile(path: string): void {
    this.#prepare("DELETE FROM files WHERE path = ?").run(path);
  }

  countFilesByStatus(): Record<IndexedFileStatus, number> {
    const counts = Object.fromEntries(indexedFileStatuses.map((status) => [status, 0])) as Record<IndexedFileStatus, number>;
    for (const row of this.#prepare("SELECT status, count(*) AS n FROM files GROUP BY status").all() as Array<{ status: string; n: number }>) {
      if ((indexedFileStatuses as readonly string[]).includes(row.status)) counts[row.status as IndexedFileStatus] = Number(row.n);
    }
    return counts;
  }

  hasContent(sha256: string): boolean {
    return this.#prepare("SELECT 1 FROM contents WHERE sha256 = ?").get(sha256) !== undefined;
  }

  /** Writes one content's chunks and their full-text rows. An existing content is left as it is. */
  /**
   * Starts writing a content in slices (`putChunks`, then `finishContent`):
   * clears chunks a write that never finished left behind. Until
   * `finishContent` records the content, no reader reaches its chunks: hits
   * resolve through files marked indexed, which is written in the same
   * transaction as the content row, and embedding joins on the content row.
   */
  beginContent(sha256: string): void {
    const ids = (this.#prepare("SELECT id FROM chunks WHERE sha256 = ?").all(sha256) as Array<{ id: number }>).map((row) => Number(row.id));
    for (const id of ids) {
      this.#prepare("DELETE FROM chunk_text WHERE rowid = ?").run(id);
      this.#prepare("DELETE FROM vectors WHERE chunk_id = ?").run(id);
      this.#prepare("DELETE FROM embed_strikes WHERE chunk_id = ?").run(id);
    }
    this.#prepare("DELETE FROM chunks WHERE sha256 = ?").run(sha256);
  }

  /** Removes chunks of a content whose write never finished (no content row). Run only between writes. */
  dropUnfinishedChunks(): void {
    const ids = (this.#prepare("SELECT id FROM chunks WHERE sha256 NOT IN (SELECT sha256 FROM contents)").all() as Array<{ id: number }>).map((row) => Number(row.id));
    for (const id of ids) {
      this.#prepare("DELETE FROM chunk_text WHERE rowid = ?").run(id);
      this.#prepare("DELETE FROM vectors WHERE chunk_id = ?").run(id);
      this.#prepare("DELETE FROM embed_strikes WHERE chunk_id = ?").run(id);
      this.#prepare("DELETE FROM chunks WHERE id = ?").run(id);
    }
  }

  putChunks(sha256: string, chunks: readonly IndexedChunk[]): void {
    const insertChunk = this.#prepare("INSERT INTO chunks (sha256, ordinal, location, body) VALUES (?, ?, ?, ?)");
    const insertText = this.#prepare("INSERT INTO chunk_text (rowid, text) VALUES (?, ?)");
    for (const chunk of chunks) {
      const { lastInsertRowid } = insertChunk.run(sha256, chunk.ordinal, JSON.stringify(chunk.location), deflateRawSync(Buffer.from(chunk.text, "utf8")));
      insertText.run(lastInsertRowid, chunk.text);
    }
  }

  finishContent(sha256: string, kind: string, chunkCount: number, truncated: boolean): void {
    this.#prepare("INSERT OR REPLACE INTO contents (sha256, kind, chunk_count, truncated, extracted_at) VALUES (?, ?, ?, ?, ?)")
      .run(sha256, kind, chunkCount, truncated ? 1 : 0, new Date().toISOString());
  }

  putContent(sha256: string, kind: string, chunks: IndexedChunk[], truncated: boolean): void {
    if (this.hasContent(sha256)) return;
    this.#prepare("INSERT INTO contents (sha256, kind, chunk_count, truncated, extracted_at) VALUES (?, ?, ?, ?, ?)")
      .run(sha256, kind, chunks.length, truncated ? 1 : 0, new Date().toISOString());
    const insertChunk = this.#prepare("INSERT INTO chunks (sha256, ordinal, location, body) VALUES (?, ?, ?, ?)");
    const insertText = this.#prepare("INSERT INTO chunk_text (rowid, text) VALUES (?, ?)");
    for (const chunk of chunks) {
      const { lastInsertRowid } = insertChunk.run(sha256, chunk.ordinal, JSON.stringify(chunk.location), deflateRawSync(Buffer.from(chunk.text, "utf8")));
      insertText.run(lastInsertRowid, chunk.text);
    }
  }

  listConversationVersions(): Map<string, { size: number; mtimeMs: number; title: string }> {
    const rows = this.#prepare("SELECT conversation_id, size, mtime_ms, title FROM conversations").all() as Array<Record<string, unknown>>;
    return new Map(rows.map((row) => [String(row.conversation_id), { size: Number(row.size), mtimeMs: Number(row.mtime_ms), title: String(row.title) }]));
  }

  replaceConversation(conversationId: string, version: { size: number; mtimeMs: number; title: string }, messages: Array<Omit<IndexedChatRow, "conversationId" | "title">>): void {
    this.#prepare("DELETE FROM chat_messages WHERE conversation_id = ?").run(conversationId);
    const insert = this.#prepare("INSERT OR REPLACE INTO chat_messages (conversation_id, message_id, role, created_at, sha256) VALUES (?, ?, ?, ?, ?)");
    for (const message of messages) insert.run(conversationId, message.messageId, message.role, message.createdAt, message.sha256);
    this.#prepare(`INSERT INTO conversations (conversation_id, size, mtime_ms, title) VALUES (?, ?, ?, ?)
      ON CONFLICT(conversation_id) DO UPDATE SET size = excluded.size, mtime_ms = excluded.mtime_ms, title = excluded.title`)
      .run(conversationId, version.size, version.mtimeMs, version.title);
  }

  deleteConversation(conversationId: string): void {
    this.#prepare("DELETE FROM chat_messages WHERE conversation_id = ?").run(conversationId);
    this.#prepare("DELETE FROM conversations WHERE conversation_id = ?").run(conversationId);
  }

  chatMessagesWithSha(sha256: string): IndexedChatRow[] {
    return (this.#prepare(`SELECT m.conversation_id, m.message_id, m.role, m.created_at, m.sha256, c.title
      FROM chat_messages m JOIN conversations c ON c.conversation_id = m.conversation_id WHERE m.sha256 = ? ORDER BY m.created_at`).all(sha256) as Array<Record<string, unknown>>)
      .map((row) => ({
        conversationId: String(row.conversation_id), messageId: String(row.message_id), role: String(row.role),
        createdAt: String(row.created_at), title: String(row.title), sha256: String(row.sha256),
      }));
  }

  countChatMessages(): number {
    return Number((this.#prepare("SELECT count(*) AS n FROM chat_messages").get() as { n: number }).n);
  }

  /**
   * Prose chunks to offer the embedder in this pass, oldest first and struck
   * chunks last: chunks it has not seen, and chunks recorded without a vector
   * after strikes whose slow retry is due. A chunk struck in this pass waits
   * for the next one, so the chunks behind it are not held up.
   */
  chunksToEmbed(embedder: string, limit: number, pass = 0, now = Date.now(), fromEnd = false): Array<{ chunkId: number; text: string }> {
    return (this.#prepare(`SELECT c.id AS chunk_id, c.body FROM chunks c JOIN contents t ON t.sha256 = c.sha256
      LEFT JOIN vectors v ON v.chunk_id = c.id AND v.embedder = ?
      LEFT JOIN embed_strikes s ON s.chunk_id = c.id AND s.embedder = ?
      WHERE t.kind IN ${embeddedKindsSql} AND c.ordinal < ${maxEmbeddedOrdinal}
      AND (s.pass IS NULL OR s.pass <> ?)
      AND (v.chunk_id IS NULL OR (length(v.encoded) = 0 AND s.retry_after IS NOT NULL AND s.retry_after <= ?))
      ORDER BY s.chunk_id IS NOT NULL, c.id ${fromEnd ? "DESC" : "ASC"} LIMIT ?`).all(embedder, embedder, pass, now, limit) as Array<{ chunk_id: number; body: Uint8Array }>)
      .map((row) => ({ chunkId: Number(row.chunk_id), text: inflateText(row.body) }));
  }

  /**
   * Counts a pass in which this chunk ended the worker on its own. The first
   * strike only holds the chunk back until the next pass. A second, in another
   * pass, records it without a vector and sets a slow retry (six hours, a day,
   * then a week), so nothing is final while the text is the same.
   */
  strikeChunk(chunkId: number, embedder: string, pass: number, now = Date.now()): "held" | "without-vector" {
    const row = this.#prepare("SELECT strikes, slow_retries FROM embed_strikes WHERE chunk_id = ? AND embedder = ?").get(chunkId, embedder) as { strikes: number; slow_retries: number } | undefined;
    const strikes = Number(row?.strikes ?? 0) + 1;
    const slowRetries = Number(row?.slow_retries ?? 0);
    if (strikes < 2) {
      this.#prepare(`INSERT INTO embed_strikes (chunk_id, embedder, strikes, pass, retry_after, slow_retries) VALUES (?, ?, ?, ?, NULL, ?)
        ON CONFLICT(chunk_id, embedder) DO UPDATE SET strikes = excluded.strikes, pass = excluded.pass`).run(chunkId, embedder, strikes, pass, slowRetries);
      return "held";
    }
    const retryAfter = now + ([6 * 60 * 60_000, 24 * 60 * 60_000][slowRetries] ?? 7 * 24 * 60 * 60_000);
    this.#prepare(`INSERT INTO embed_strikes (chunk_id, embedder, strikes, pass, retry_after, slow_retries) VALUES (?, ?, 0, ?, ?, ?)
      ON CONFLICT(chunk_id, embedder) DO UPDATE SET strikes = 0, pass = excluded.pass, retry_after = excluded.retry_after, slow_retries = excluded.slow_retries`)
      .run(chunkId, embedder, pass, retryAfter, slowRetries + 1);
    this.putVector(chunkId, embedder, null);
    return "without-vector";
  }

  /** The chunk was embedded: its strikes are forgotten. */
  clearStrikes(chunkId: number, embedder: string): void {
    this.#prepare("DELETE FROM embed_strikes WHERE chunk_id = ? AND embedder = ?").run(chunkId, embedder);
  }

  /** The earliest time a struck chunk is due again (a slow retry), or null. Chunks held for the next pass count as due now. */
  nextEmbedRetryAt(embedder: string): number | null {
    const row = this.#prepare("SELECT min(CASE WHEN retry_after IS NULL THEN 0 ELSE retry_after END) AS at FROM embed_strikes WHERE embedder = ?").get(embedder) as { at: number | null } | undefined;
    return row?.at === null || row?.at === undefined ? null : Number(row.at);
  }

  /** Files given up on because reading them stopped the app. */
  countStoppedTheApp(): number {
    return Number((this.#prepare("SELECT count(*) AS n FROM files WHERE status = 'unreadable' AND reason = 'stopped-the-app'").get() as { n: number }).n);
  }

  /** Unreadable PDFs by why the reader did not read them; only reasons with files appear. */
  countPdfsNotRead(): Partial<Record<PdfNotReadReason, number>> {
    const counts: Partial<Record<PdfNotReadReason, number>> = {};
    for (const row of this.#prepare(`SELECT reason, count(*) AS n FROM files WHERE status = 'unreadable' AND reason IN (${pdfNotReadReasons.map(() => "?").join(", ")}) GROUP BY reason`).all(...pdfNotReadReasons) as Array<{ reason: string; n: number }>) {
      if (isPdfNotReadReason(row.reason)) counts[row.reason] = Number(row.n);
    }
    return counts;
  }

  /** Indexed prose files longer than the chunks that are embedded: ranked by meaning only in their first part. */
  countPartlyEmbedded(): number {
    return Number((this.#prepare(`SELECT count(*) AS n FROM files f JOIN contents c ON c.sha256 = f.sha256 WHERE f.status = 'indexed' AND c.kind IN ${embeddedKindsSql} AND c.chunk_count > ${maxEmbeddedOrdinal}`).get() as { n: number }).n);
  }

  /** Indexed files whose text was cut at a bound (read only in part). */
  countPartlyIndexed(): number {
    return Number((this.#prepare("SELECT count(*) AS n FROM files f JOIN contents c ON c.sha256 = f.sha256 WHERE f.status = 'indexed' AND c.truncated = 1").get() as { n: number }).n);
  }

  countChunks(): number {
    return Number((this.#prepare("SELECT count(*) AS n FROM chunks").get() as { n: number }).n);
  }

  /** Chunks of the kinds that are embedded (prose); the rest are searched by words only. */
  countEmbeddableChunks(): number {
    return Number((this.#prepare(`SELECT count(*) AS n FROM chunks c JOIN contents t ON t.sha256 = c.sha256 WHERE t.kind IN ${embeddedKindsSql} AND c.ordinal < ${maxEmbeddedOrdinal}`).get() as { n: number }).n);
  }

  /** Chunks this embedder has seen, with a vector or without. */
  countEmbedded(embedder: string): number {
    return Number((this.#prepare("SELECT count(*) AS n FROM vectors WHERE embedder = ?").get(embedder) as { n: number }).n);
  }

  /** Chunks this embedder gave a vector. */
  countVectors(embedder: string): number {
    return Number((this.#prepare("SELECT count(*) AS n FROM vectors WHERE embedder = ? AND length(encoded) > 0").get(embedder) as { n: number }).n);
  }

  /**
   * Records a chunk as seen by the embedder, with its vector, or with none
   * (an empty blob) when the embedder gave none: the chunk is then not
   * offered again, and coverage counts it apart (`withoutVector`).
   */
  putVector(chunkId: number, embedder: string, vector: Float32Array | null): void {
    this.#vectorsChanged();
    this.#prepare("INSERT OR REPLACE INTO vectors (chunk_id, embedder, encoded) VALUES (?, ?, ?)")
      .run(chunkId, embedder, vector ? encodeVector(vector) : new Uint8Array(0));
  }

  /** Changes with every transaction; see `transaction`. */
  changeToken(): string {
    return this.getMeta("changeToken") ?? "";
  }

  /**
   * A token that changes whenever the vectors do, so a reader can keep them
   * in memory between queries and know when its copy is out of date.
   */
  vectorsToken(): string {
    let token = this.getMeta("vectorsToken");
    if (!token) { token = randomUUID(); this.setMeta("vectorsToken", token); }
    return token;
  }

  #vectorsChanged(): void {
    this.setMeta("vectorsToken", randomUUID());
  }

  /** Every vector of one embedder, still encoded, for loading into memory. */
  *iterateEncodedVectors(embedder: string): Generator<{ chunkId: number; encoded: Uint8Array }> {
    const statement = this.#db.prepare("SELECT chunk_id, encoded FROM vectors WHERE embedder = ? AND length(encoded) > 0");
    for (const row of statement.iterate(embedder) as Iterable<{ chunk_id: number; encoded: Uint8Array }>) {
      yield { chunkId: Number(row.chunk_id), encoded: row.encoded };
    }
  }

  /** Vectors of one content's chunks, for "similar to this file". */
  vectorsForSha(sha256: string, embedder: string): Float32Array[] {
    return (this.#prepare(`SELECT v.encoded FROM vectors v JOIN chunks c ON c.id = v.chunk_id
      WHERE c.sha256 = ? AND v.embedder = ? AND length(v.encoded) > 0 ORDER BY c.ordinal`).all(sha256, embedder) as Array<{ encoded: Uint8Array }>)
      .map((row) => decodeVector(row.encoded));
  }

  chunkTextsForSha(sha256: string, limit: number): string[] {
    return (this.#prepare("SELECT body FROM chunks WHERE sha256 = ? ORDER BY ordinal LIMIT ?").all(sha256, limit) as Array<{ body: Uint8Array }>).map((row) => inflateText(row.body));
  }

  /** Chunks matching an FTS5 query, counted up to `cap` (so a very common word costs no more than the cap). */
  countMatches(match: string, cap: number): number {
    return Number((this.#prepare("SELECT count(*) AS n FROM (SELECT rowid FROM chunk_text WHERE chunk_text MATCH ? LIMIT ?)").get(match, cap) as { n: number }).n);
  }

  scopedChunkIds(scope: NonNullable<ReturnType<typeof recallChunkScope>>): Set<number> {
    const rows = this.#prepare(`SELECT id FROM chunks WHERE sha256 IN (${scope.sql})`).iterate(...scope.args);
    const ids = new Set<number>();
    for (const row of rows) ids.add(Number(row.id));
    return ids;
  }

  /** Lexical candidates by bm25 (best first). `match` is an FTS5 query this module's caller built. */
  lexical(match: string, limit: number, scope?: ReturnType<typeof recallChunkScope>): Array<{ chunkId: number; score: number }> {
    const filter = scope ? ` AND rowid IN (SELECT id FROM chunks WHERE sha256 IN (${scope.sql}))` : "";
    return (this.#prepare(`SELECT rowid AS chunk_id, bm25(chunk_text) AS score FROM chunk_text WHERE chunk_text MATCH ?${filter} ORDER BY score LIMIT ?`).all(match, ...(scope?.args ?? []), limit) as Array<{ chunk_id: number; score: number }>)
      .map((row) => ({ chunkId: Number(row.chunk_id), score: Number(row.score) }));
  }

  chunk(chunkId: number): ChunkHitRow | null {
    const row = this.#prepare("SELECT id, sha256, ordinal, location, body FROM chunks WHERE id = ?").get(chunkId) as Record<string, unknown> | undefined;
    if (!row) return null;
    let location: ChunkLocation = {};
    try { location = JSON.parse(String(row.location)) as ChunkLocation; } catch { /* An unreadable location is reported as none. */ }
    return { chunkId: Number(row.id), sha256: String(row.sha256), ordinal: Number(row.ordinal), location, text: inflateText(row.body as Uint8Array) };
  }

  /** Drops contents no file or Chat message points at any more, with their chunks, text, and vectors. */
  /** Contents no file or Chat message points at any more. */
  orphanedContents(): string[] {
    return (this.#prepare(`SELECT sha256 FROM contents WHERE sha256 NOT IN (SELECT sha256 FROM files WHERE sha256 IS NOT NULL)
      AND sha256 NOT IN (SELECT sha256 FROM chat_messages)`).all() as Array<{ sha256: string }>).map((row) => row.sha256);
  }

  /** Drops these contents with their chunks, text, and vectors, in one transaction. */
  dropContents(sha256s: readonly string[]): void {
    this.transaction(() => {
      for (const sha256 of sha256s) {
        const ids = (this.#prepare("SELECT id FROM chunks WHERE sha256 = ?").all(sha256) as Array<{ id: number }>).map((row) => Number(row.id));
        if (ids.length) this.#vectorsChanged();
        for (const id of ids) {
          this.#prepare("DELETE FROM chunk_text WHERE rowid = ?").run(id);
          this.#prepare("DELETE FROM vectors WHERE chunk_id = ?").run(id);
          this.#prepare("DELETE FROM embed_strikes WHERE chunk_id = ?").run(id);
        }
        this.#prepare("DELETE FROM chunks WHERE sha256 = ?").run(sha256);
        this.#prepare("DELETE FROM contents WHERE sha256 = ?").run(sha256);
      }
    });
  }

  /** Drops contents no file or Chat message points at any more, with their chunks, text, and vectors. */
  collectGarbage(): number {
    const orphaned = this.orphanedContents();
    this.dropContents(orphaned);
    return orphaned.length;
  }
}

class UnsupportedIndexSchema extends Error {}

/**
 * Schema 7 to 8, in place: nothing is rebuilt or embedded again. PDFs not
 * indexed (PDFKit could not read them, or this system had none) are read
 * again. On failure the transaction rolls back.
 */
function migrateFromSeven(db: DatabaseSync): void {
  try {
    db.exec("BEGIN IMMEDIATE");
    db.exec("ALTER TABLE files ADD COLUMN reader_version INTEGER NOT NULL DEFAULT 0");
    db.exec("ALTER TABLE files ADD COLUMN reader_tries INTEGER NOT NULL DEFAULT 0");
    db.exec(`UPDATE files SET status = 'pending', attempts = 0, retry_after = NULL, in_progress = 0, crashes = 0, attempt_launch = 0, reason = NULL, slow_retries = 0
      WHERE lower(path) LIKE '%.pdf' AND status NOT IN ('indexed', 'not-downloaded')`);
    db.exec(`PRAGMA user_version = ${connectedFolderIndexSchemaVersion}`);
    db.exec("COMMIT");
  } catch (error) {
    try { if (db.isTransaction) db.exec("ROLLBACK"); } catch { /* Closing ends the transaction anyway. */ }
    throw error;
  }
}

function fileRow(row: Record<string, unknown>): IndexedFileRow {
  return {
    path: String(row.path),
    size: Number(row.size),
    mtimeMs: Number(row.mtime_ms),
    sha256: row.sha256 === null || row.sha256 === undefined ? null : String(row.sha256),
    status: String(row.status) as IndexedFileStatus,
    indexedAt: row.indexed_at === null || row.indexed_at === undefined ? null : String(row.indexed_at),
    attempts: Number(row.attempts ?? 0),
    retryAfter: row.retry_after === null || row.retry_after === undefined ? null : Number(row.retry_after),
    inProgress: Number(row.in_progress ?? 0) === 1,
    crashes: Number(row.crashes ?? 0),
    attemptLaunch: Number(row.attempt_launch ?? 0),
    reason: row.reason === "stopped-the-app" || row.reason === "failed" || isPdfNotReadReason(row.reason) ? row.reason : null,
    slowRetries: Number(row.slow_retries ?? 0),
    readerVersion: Number(row.reader_version ?? 0),
    readerTries: Number(row.reader_tries ?? 0),
  };
}

/**
 * A vector is stored as 8-bit integers with one float scale (its largest
 * magnitude over 127): 390 bytes for a 384-dimension vector instead of
 * 1,536. Layout: float32 scale, uint16 dimension, then one int8 per
 * dimension. Measured on the spike's test sets, ranking with a float query
 * against these vectors matched float storage (docs/index-and-recall.md).
 */
export const encodedVectorHeaderBytes = 6;

export function encodeVector(vector: Float32Array): Uint8Array {
  const bytes = new Uint8Array(encodedVectorHeaderBytes + vector.length);
  let largest = 0;
  for (const value of vector) largest = Math.max(largest, Math.abs(value));
  const scale = largest > 0 && Number.isFinite(largest) ? largest / 127 : 0;
  const view = new DataView(bytes.buffer);
  view.setFloat32(0, scale, true);
  view.setUint16(4, vector.length, true);
  const values = new Int8Array(bytes.buffer, encodedVectorHeaderBytes, vector.length);
  for (let index = 0; index < vector.length; index++) {
    values[index] = scale ? Math.max(-127, Math.min(127, Math.round(vector[index]! / scale))) : 0;
  }
  return bytes;
}

/** The encoded vector's scale and its 8-bit values; null when the bytes are not one whole encoded vector. */
export function readEncodedVector(bytes: Uint8Array): { scale: number; values: Int8Array } | null {
  if (bytes.byteLength < encodedVectorHeaderBytes) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const dimension = view.getUint16(4, true);
  if (bytes.byteLength !== encodedVectorHeaderBytes + dimension) return null;
  const scale = view.getFloat32(0, true);
  if (!Number.isFinite(scale)) return null;
  return { scale, values: new Int8Array(bytes.buffer, bytes.byteOffset + encodedVectorHeaderBytes, dimension) };
}

export function decodeVector(bytes: Uint8Array): Float32Array {
  const encoded = readEncodedVector(bytes);
  if (!encoded) return new Float32Array(0);
  return Float32Array.from(encoded.values, (value) => value * encoded.scale);
}

/** A float query's dot product with one encoded vector: its cosine, as both are normalized. */
export function encodedVectorScore(query: Float32Array, bytes: Uint8Array): number {
  const encoded = readEncodedVector(bytes);
  if (!encoded || encoded.values.length !== query.length) return 0;
  let sum = 0;
  for (let index = 0; index < query.length; index++) sum += query[index]! * encoded.values[index]!;
  return sum * encoded.scale;
}

function inflateText(body: Uint8Array): string {
  return inflateRawSync(body).toString("utf8");
}

function rmIndexFiles(file: string): void {
  for (const suffix of ["", "-wal", "-shm", "-journal"]) {
    try { rmSync(`${file}${suffix}`, { force: true }); } catch { /* Best effort; the next open retries. */ }
  }
}
