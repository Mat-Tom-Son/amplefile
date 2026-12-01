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

import { readerFormat } from "./document-formats.js";
import { extname } from "node:path";
import { isStructuredExport, indexExtractionBounds, indexedContentKindForPath } from "./extract.js";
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
 * 9: content outcomes replace retry dates and launch numbers, in place.
 * 10: Chat change identity and partial coverage, preserving chunks and vectors.
 * 11: file content keys distinguish extraction kinds. Existing matching keys remain valid.
 * 12: more formats and local OCR. 13: revisit emails, TIFFs and incomplete scans.
 * 14: retry empty Office documents and pictures, cut passages and binary-classified logs.
 * 15: revisit binary classifications and check OCR-enabled PDFs for mixed page content.
 * 16: pin exact file identity and change time for incremental reads and freshness checks.
 */
export const connectedFolderIndexSchemaVersion = 16;

/** Content kinds whose chunks are embedded (kept in step with `embeddedContentKinds` in extract.ts). */
const embeddedKindsSql = "('text', 'markdown', 'docx', 'pptx', 'pdf', 'document', 'picture', 'chat')";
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
  identity?: string | null;
  sha256: string | null;
  status: IndexedFileStatus | "read-failed";
  indexedAt: string | null;
  /** A read still marked on the next launch did not finish. */
  inProgress?: boolean;
  unfinishedReads?: number;
  reason?: "interrupted" | PdfNotReadReason | null;
  /** The reader version (`indexReaderVersion`) whose outcome for a PDF is recorded. */
  readerVersion?: number;
  /** The reader's tries of these bytes that ended `timed-out` or `reader-ended`: 0, 1, or 2 (recorded). */
  readerTries?: number;
}

export interface IndexedChatRow {
  conversationId: string;
  identity: string | null;
  messageId: string;
  role: string;
  createdAt: string;
  title: string;
  sha256: string;
}

/** Old content keys are the bare digest. New file keys append their extraction kind. */
export function contentDigest(key: string): string { return key.split(":", 1)[0]!; }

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
export async function deleteIndexDirectory(dir: string): Promise<void> {
  await rm(dir, { recursive: true, force: true });
}

const embeddingTriesSchema = `CREATE TABLE embedding_tries (
  chunk_id INTEGER NOT NULL,
  embedder TEXT NOT NULL,
  tries INTEGER NOT NULL CHECK (tries BETWEEN 1 AND 2),
  PRIMARY KEY (chunk_id, embedder)
) WITHOUT ROWID;`;

const schema = `
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE files (
  path TEXT PRIMARY KEY,
  size INTEGER NOT NULL,
  mtime_ms REAL NOT NULL,
  identity TEXT,
  sha256 TEXT,
  status TEXT NOT NULL,
  indexed_at TEXT,
  in_progress INTEGER NOT NULL DEFAULT 0,
  unfinished_reads INTEGER NOT NULL DEFAULT 0,
  reason TEXT,
  reader_version INTEGER NOT NULL DEFAULT 0,
  reader_tries INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX files_sha256 ON files(sha256);
CREATE TABLE conversations (
  conversation_id TEXT PRIMARY KEY,
  identity TEXT,
  truncated INTEGER NOT NULL DEFAULT 0,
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
${embeddingTriesSchema}`;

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

  /** A status or ranked read can use the last committed WAL snapshot during a pass. */
  static openReadOnly(root: string): ConnectedFolderIndexStore | null {
    const file = connectedFolderIndexFile(root);
    let db: DatabaseSync | undefined;
    try {
      db = new DatabaseSync(file, { readOnly: true, timeout: 25 });
      if (db.prepare("PRAGMA user_version").get()?.user_version !== connectedFolderIndexSchemaVersion) {
        db.close();
        return null;
      }
      validateTables(db);
      return new ConnectedFolderIndexStore(db, file);
    } catch {
      db?.close();
      return null;
    }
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
        // A ranked request may ask for a writer refresh; it too must give up a busy lock promptly.
        db.exec("PRAGMA busy_timeout = 25; PRAGMA wal_autocheckpoint = 128");
        const version = Number((db.prepare("PRAGMA user_version").get() as { user_version: number }).user_version);
        if (options.create === false && version !== connectedFolderIndexSchemaVersion) { db.close(); return null; }
        if (version === 0) {
          const tables = db.prepare("SELECT count(*) AS n FROM sqlite_master").get() as { n: number };
          if (Number(tables.n) !== 0) throw new UnsupportedIndexSchema("An index database without a schema version.");
          db.exec("PRAGMA journal_mode = WAL");
          db.exec("BEGIN");
          db.exec(schema);
          db.exec(`PRAGMA user_version = ${connectedFolderIndexSchemaVersion}`);
          db.exec("COMMIT");
        } else if (version >= 7 && version <= connectedFolderIndexSchemaVersion) {
          validateTables(db, version);
          if (version < connectedFolderIndexSchemaVersion) migrateIndex(db);
        } else {
          throw new UnsupportedIndexSchema("The index database has another schema version.");
        }
        return new ConnectedFolderIndexStore(db, file);
      } catch (error) {
        try { db?.close(); } catch { /* Already unusable. */ }
        // Node exposes SQLite's extended result in errcode; its low byte is the primary code.
        const sqlite = error as { code?: string; errcode?: number };
        const primary = sqlite.code === "ERR_SQLITE_ERROR" && sqlite.errcode !== undefined ? sqlite.errcode & 0xff : 0;
        if (!(error instanceof UnsupportedIndexSchema) && primary !== 11 && primary !== 26) throw error; // SQLITE_CORRUPT, SQLITE_NOTADB
        if (options.create === false) return null;
        if (attempt >= 1) throw error;
        const reason = error instanceof UnsupportedIndexSchema ? error.message : "SQLite reported a damaged database.";
        console.warn(`AmpleFile is rebuilding its search index. ${reason}`);
        rmIndexFiles(file);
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
    return (this.#prepare("SELECT path, size, mtime_ms, identity, sha256, status, indexed_at, in_progress, unfinished_reads, reason, reader_version, reader_tries FROM files").all() as Array<Record<string, unknown>>).map(fileRow);
  }

  getFile(path: string): IndexedFileRow | null {
    const row = this.#prepare("SELECT path, size, mtime_ms, identity, sha256, status, indexed_at, in_progress, unfinished_reads, reason, reader_version, reader_tries FROM files WHERE path = ?").get(path) as Record<string, unknown> | undefined;
    return row ? fileRow(row) : null;
  }

  filesWithSha(sha256: string): IndexedFileRow[] {
    return (this.#prepare("SELECT path, size, mtime_ms, identity, sha256, status, indexed_at, in_progress, unfinished_reads, reason, reader_version, reader_tries FROM files WHERE sha256 = ? AND status = 'indexed' ORDER BY path").all(sha256) as Array<Record<string, unknown>>).map(fileRow);
  }

  putFile(row: IndexedFileRow): void {
    this.#prepare(`INSERT OR REPLACE INTO files (path, size, mtime_ms, identity, sha256, status, indexed_at, in_progress, unfinished_reads, reason, reader_version, reader_tries)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`).run(row.path, row.size, row.mtimeMs, row.identity ?? null, row.sha256 && this.fileContentKey(row.sha256, row.path), row.status, row.indexedAt,
        row.inProgress ? 1 : 0, row.unfinishedReads ?? 0, row.reason ?? null, row.readerVersion ?? 0, row.readerTries ?? 0);
  }

  beginRun(): void {
    this.transaction(() => {
      this.#prepare("UPDATE files SET status = 'pending' WHERE status = 'read-failed'").run();
      this.#prepare("UPDATE files SET in_progress = 0, unfinished_reads = 0, status = 'pending', reason = NULL WHERE in_progress = 1 OR reason = 'interrupted'").run();
    });
  }

  configurePictureReading(enabled: boolean): void {
    const setting = enabled ? "yes" : "no";
    const previous = this.getMeta("pictureReading");
    if (previous === setting) return;
    this.transaction(() => {
      if (previous !== null || !enabled) {
        for (const { path } of this.listFiles()) {
          const format = readerFormat(extname(path));
          if (format === "pdf" || format === "picture" || format === "tiff") this.#prepare("UPDATE files SET status = 'pending', reason = NULL, reader_tries = 0 WHERE path = ?").run(path);
        }
      }
      this.setMeta("pictureReading", setting);
    });
  }

  needsAnotherLaunch(): boolean {
    return !!this.#prepare("SELECT 1 FROM files WHERE status IN ('pending','read-failed') LIMIT 1").get();
  }

  fileIssues() {
    const clause = "FROM files f LEFT JOIN contents c ON c.sha256 = f.sha256 WHERE f.status NOT IN ('indexed','pending') OR (f.status = 'indexed' AND (c.chunk_count = 0 OR c.truncated = 1))";
    const rows = this.#prepare("SELECT f.path, f.status, f.reason, c.chunk_count " + clause + " ORDER BY f.path").all();
    return rows.map(row => ({ path: String(row.path), reason: String(row.reason ?? (row.status === "indexed" ? (row.chunk_count ? "partial" : "empty") : row.status)) }));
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
      const status = row.status === "read-failed" ? "unreadable" : row.status;
      if ((indexedFileStatuses as readonly string[]).includes(status)) counts[status as IndexedFileStatus] += Number(row.n);
    }
    return counts;
  }

  fileContentKey(digest: string, path: string): string {
    const kind = indexedContentKindForPath(path);
    const format = readerFormat(extname(path));
    if (format === "tiff" || format === "email") return `${digest}:${format}:3`;
    if (format && !["docx", "xlsx", "pptx", "pdf"].includes(format)) return `${digest}:${format}:2`;
    if (format === "pdf") {
      if (this.getMeta("pictureReading") === "no") return digest + ":pdf:text";
      return digest + ":pdf:ocr5";
    }
    // Reuse legacy chunks, their rowids and their vectors for the kind that produced them.
    const legacy = this.#prepare("SELECT 1 FROM contents WHERE sha256 = ? AND kind = ?").get(digest, kind);
    return legacy ? digest : `${digest}:${kind}`;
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
      this.#prepare("DELETE FROM embedding_tries WHERE chunk_id = ?").run(id);
    }
    this.#prepare("DELETE FROM chunks WHERE sha256 = ?").run(sha256);
  }

  /** Removes chunks of a content whose write never finished (no content row). Run only between writes. */
  dropUnfinishedChunks(): void {
    const ids = (this.#prepare("SELECT id FROM chunks WHERE sha256 NOT IN (SELECT sha256 FROM contents)").all() as Array<{ id: number }>).map((row) => Number(row.id));
    for (const id of ids) {
      this.#prepare("DELETE FROM chunk_text WHERE rowid = ?").run(id);
      this.#prepare("DELETE FROM vectors WHERE chunk_id = ?").run(id);
      this.#prepare("DELETE FROM embedding_tries WHERE chunk_id = ?").run(id);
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
    if (kind === "pdf" && sha256.endsWith(":pdf:ocr5")) {
      // Earlier readers lacked page-image coverage. Reuse an embedding only when the same
      // file, passage ordinal, compressed text and embedder still match after re-extraction.
      const digest = contentDigest(sha256);
      const copied = this.#prepare(`INSERT OR IGNORE INTO vectors (chunk_id,embedder,encoded)
        SELECT fresh.id,v.embedder,v.encoded FROM chunks old
        JOIN vectors v ON v.chunk_id = old.id
        JOIN chunks fresh ON fresh.sha256 = ? AND fresh.ordinal = old.ordinal AND fresh.body = old.body
        WHERE old.sha256 IN (?, ?, ?) AND length(v.encoded) > 0`)
        .run(sha256, digest + ":pdf:ocr2", digest + ":pdf:ocr3", digest + ":pdf:text");
      if (copied.changes) this.#vectorsChanged();
    }
  }

  putContent(sha256: string, kind: string, chunks: IndexedChunk[], truncated: boolean): void {
    if (this.hasContent(sha256)) {
      // An earlier schema kept the same Chat chunks without recording their cut.
      if (truncated) this.#prepare("UPDATE contents SET truncated = 1 WHERE sha256 = ?").run(sha256);
      return;
    }
    this.#prepare("INSERT INTO contents (sha256, kind, chunk_count, truncated, extracted_at) VALUES (?, ?, ?, ?, ?)")
      .run(sha256, kind, chunks.length, truncated ? 1 : 0, new Date().toISOString());
    const insertChunk = this.#prepare("INSERT INTO chunks (sha256, ordinal, location, body) VALUES (?, ?, ?, ?)");
    const insertText = this.#prepare("INSERT INTO chunk_text (rowid, text) VALUES (?, ?)");
    for (const chunk of chunks) {
      const { lastInsertRowid } = insertChunk.run(sha256, chunk.ordinal, JSON.stringify(chunk.location), deflateRawSync(Buffer.from(chunk.text, "utf8")));
      insertText.run(lastInsertRowid, chunk.text);
    }
  }

  listConversationVersions(): Map<string, string | null> {
    const rows = this.#prepare("SELECT conversation_id, identity FROM conversations").all() as Array<{ conversation_id: string; identity: string | null }>;
    return new Map(rows.map(row => [row.conversation_id, row.identity]));
  }

  setConversation(id: string, identity: string | null, title: string, truncated: boolean): void {
    this.#prepare("INSERT OR REPLACE INTO conversations (conversation_id, identity, title, truncated) VALUES (?, ?, ?, ?)").run(id, identity, title, Number(truncated));
  }

  hasConversation(id: string): boolean {
    return !!this.#prepare("SELECT 1 FROM conversations WHERE conversation_id = ?").get(id);
  }

  messageDigests(id: string): Map<string, string> {
    const rows = this.#prepare("SELECT message_id, sha256 FROM chat_messages WHERE conversation_id = ?").all(id);
    return new Map(rows.map(row => [String(row.message_id), String(row.sha256)]));
  }

  putMessage(id: string, message: { id: string; role: string; createdAt: string }, sha: string): void {
    this.#prepare("INSERT OR REPLACE INTO chat_messages (conversation_id, message_id, role, created_at, sha256) VALUES (?, ?, ?, ?, ?)").run(id, message.id, message.role, message.createdAt, sha);
  }

  removeMessage(id: string, messageId: string): void {
    this.#prepare("DELETE FROM chat_messages WHERE conversation_id = ? AND message_id = ?").run(id, messageId);
  }

  hasPartialChats(): boolean {
    return !!this.#prepare("SELECT 1 FROM conversations WHERE truncated = 1 LIMIT 1").get()
      || !!this.#prepare("SELECT 1 FROM contents c JOIN chat_messages m ON m.sha256 = c.sha256 WHERE c.truncated = 1 LIMIT 1").get();
  }

  deleteConversation(conversationId: string): void {
    this.#prepare("DELETE FROM chat_messages WHERE conversation_id = ?").run(conversationId);
    this.#prepare("DELETE FROM conversations WHERE conversation_id = ?").run(conversationId);
  }

  chatMessagesWithSha(sha256: string): IndexedChatRow[] {
    return (this.#prepare(`SELECT m.conversation_id, m.message_id, m.role, m.created_at, m.sha256, c.title, c.identity
      FROM chat_messages m JOIN conversations c ON c.conversation_id = m.conversation_id WHERE m.sha256 = ? ORDER BY m.created_at`).all(sha256) as Array<Record<string, unknown>>)
      .map((row) => ({
        conversationId: String(row.conversation_id), identity: row.identity as string | null, messageId: String(row.message_id), role: String(row.role),
        createdAt: String(row.created_at), title: String(row.title), sha256: String(row.sha256),
      }));
  }

  countChatMessages(): number {
    return Number((this.#prepare("SELECT count(*) AS n FROM chat_messages").get() as { n: number }).n);
  }

  /** The cursor visits a passage at most once per pass, including a first failed try. */
  chunksToEmbed(embedder: string, limit: number, after = 0): Array<{ chunkId: number; text: string }> {
    return (this.#prepare(`SELECT c.id AS chunk_id, c.body FROM chunks c JOIN contents t ON t.sha256 = c.sha256
      LEFT JOIN vectors v ON v.chunk_id = c.id AND v.embedder = ?
      WHERE c.id > ? AND v.chunk_id IS NULL AND t.kind IN ${embeddedKindsSql} AND c.ordinal < ${maxEmbeddedOrdinal}
      ORDER BY c.id LIMIT ?`).all(embedder, after, limit) as Array<{ chunk_id: number; body: Uint8Array }>)
      .map((row) => ({ chunkId: Number(row.chunk_id), text: inflateText(row.body) }));
  }

  recordHelperEnding(chunkId: number, embedder: string): void {
    const row = this.#prepare(`INSERT INTO embedding_tries VALUES (?, ?, 1)
      ON CONFLICT(chunk_id, embedder) DO UPDATE SET tries = 2 RETURNING tries`).get(chunkId, embedder);
    if (row?.tries === 2) this.putVector(chunkId, embedder, null);
  }

  countStoppedTheApp(): number {
    return Number((this.#prepare("SELECT count(*) AS n FROM files WHERE status = 'unreadable' AND reason = 'interrupted'").get() as { n: number }).n);
  }

  /** Unreadable PDFs by why the reader did not read them; only reasons with files appear. */
  countPdfsNotRead(): Partial<Record<PdfNotReadReason, number>> {
    const counts: Partial<Record<PdfNotReadReason, number>> = {};
    for (const row of this.#prepare(`SELECT reason, count(*) AS n FROM files WHERE status = 'unreadable' AND lower(path) LIKE '%.pdf' AND reason IN (${pdfNotReadReasons.map(() => "?").join(", ")}) GROUP BY reason`).all(...pdfNotReadReasons) as Array<{ reason: string; n: number }>) {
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
    if (vector) this.#prepare("DELETE FROM embedding_tries WHERE chunk_id = ? AND embedder = ?").run(chunkId, embedder);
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
    return this.getMeta("vectorsToken") ?? this.changeToken();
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
          this.#prepare("DELETE FROM embedding_tries WHERE chunk_id = ?").run(id);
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

function validateTables(db: DatabaseSync, version = connectedFolderIndexSchemaVersion): void {
  const tables = new Set(db.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'").all().map(row => row.name));
  for (const name of ["meta", "files", "conversations", "chat_messages", "contents", "chunks", "vectors", version < 9 ? "embed_strikes" : "embedding_tries",
    "chunk_text", "chunk_text_data", "chunk_text_idx", "chunk_text_docsize", "chunk_text_config"]) {
    if (!tables.has(name)) throw new UnsupportedIndexSchema(`Missing index table: ${name}.`);
  }
  db.prepare("SELECT 1 FROM chunks LIMIT 1").get();
}

export class IndexReadUnavailable extends Error {}

export function isIndexReadFailure(error: unknown): boolean {
  return error instanceof IndexReadUnavailable || (error as NodeJS.ErrnoException)?.code === "ERR_SQLITE_ERROR";
}

/** Preserve content, FTS rowids and encoded vectors across supported schema versions. */
function migrateIndex(db: DatabaseSync): void {
  try {
    db.exec("BEGIN IMMEDIATE");
    const version = Number(db.prepare("PRAGMA user_version").get()!.user_version);
    if (version === 7) {
      db.exec(`ALTER TABLE files ADD COLUMN reader_version INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE files ADD COLUMN reader_tries INTEGER NOT NULL DEFAULT 0;
        UPDATE files SET status = 'pending', attempts = 0, in_progress = 0, crashes = 0, reason = NULL
          WHERE lower(path) LIKE '%.pdf' AND status NOT IN ('indexed', 'not-downloaded')`);
    }
    if (version === 7 || version === 8) {
      db.exec(`${embeddingTriesSchema}
        INSERT INTO embedding_tries SELECT chunk_id, embedder, CASE WHEN slow_retries > 0 THEN 2 ELSE 1 END FROM embed_strikes;
        DROP TABLE embed_strikes;
        UPDATE files SET status = 'read-failed', reason = NULL WHERE reason = 'failed' OR (status = 'pending' AND attempts > 0 AND in_progress = 0);
        UPDATE files SET reason = 'interrupted', crashes = min(2, crashes) WHERE crashes > 0 OR reason = 'stopped-the-app';
        UPDATE files SET status = 'unreadable' WHERE reason = 'interrupted' AND crashes = 2 AND in_progress = 0;
        ALTER TABLE files RENAME COLUMN crashes TO unfinished_reads;
        ALTER TABLE files DROP COLUMN attempts;
        ALTER TABLE files DROP COLUMN attempt_launch;
        ALTER TABLE files DROP COLUMN retry_after;
        ALTER TABLE files DROP COLUMN slow_retries;
        DELETE FROM meta WHERE key IN ('launch', 'embedPass', 'embedHoldPasses', 'embedHoldUntil')`);
    }
    if (version === 7 || version === 8 || version === 9) {
      db.exec(`ALTER TABLE conversations DROP COLUMN size;
        ALTER TABLE conversations DROP COLUMN mtime_ms;
        ALTER TABLE conversations ADD COLUMN identity TEXT;
        ALTER TABLE conversations ADD COLUMN truncated INTEGER NOT NULL DEFAULT 0;
        UPDATE meta SET value = 'false' WHERE key = 'chatsComplete' AND EXISTS (SELECT 1 FROM conversations)`);
    }
    if (version < 12) {
      db.function("file_kind", { deterministic: true }, path => indexedContentKindForPath(String(path)));
      db.exec(`UPDATE files SET status = 'pending' WHERE status = 'indexed' AND EXISTS
        (SELECT 1 FROM contents c WHERE c.sha256 = files.sha256 AND c.kind <> file_kind(files.path))`);
      db.function("new_reader", { deterministic: true }, path => Number(Boolean(readerFormat(extname(String(path))))));
      // Revisit unread formats and empty scanned PDFs. Searchable Office files keep their locations and vectors.
      db.exec(`UPDATE files SET status = 'pending', reader_tries = 0, reason = NULL
        WHERE new_reader(path) AND (status IN ('unsupported','binary','unreadable') OR
          (lower(path) LIKE '%.pdf' AND status = 'indexed'))`);
    }
    if (version < 13) db.exec(`UPDATE files SET status = 'pending', reader_tries = 0, reason = NULL
      WHERE status NOT IN ('pending','not-downloaded','too-large') AND (
        lower(path) LIKE '%.eml' OR lower(path) LIKE '%.tif' OR lower(path) LIKE '%.tiff' OR
        (lower(path) LIKE '%.pdf' AND (status = 'unreadable' OR EXISTS
          (SELECT 1 FROM contents WHERE sha256 = files.sha256 AND (truncated = 1 OR chunk_count = 0)))))`);
    if (version < 14) {
      // Mark every alias before invalidating the old extraction. Requeueing just the file
      // would reuse its old content row and silently discard the new reader's result.
      db.function("reader_format", { deterministic: true }, path => readerFormat(extname(String(path))) ?? "");
      db.function("partial_export", { deterministic: true }, path => Number(isStructuredExport(String(path))));
      db.exec(`CREATE TEMP TABLE revisit (sha256 TEXT PRIMARY KEY);
        INSERT OR IGNORE INTO revisit SELECT c.sha256 FROM files f JOIN contents c ON c.sha256 = f.sha256
          WHERE (c.truncated = 1 AND c.kind IN ('text','markdown','code','docx','xlsx','pptx'))
             OR (c.chunk_count = 0 AND reader_format(f.path) IN ('picture','docx','xlsx','pptx'));
        DELETE FROM revisit WHERE sha256 IN (SELECT sha256 FROM chat_messages);
        UPDATE files SET status = 'pending', reason = NULL, reader_tries = 0
          WHERE (status = 'indexed' AND sha256 IN (SELECT sha256 FROM revisit))
             OR (status = 'binary' AND lower(path) LIKE '%.log')
             OR (status = 'too-large' AND partial_export(path) AND size <= ${indexExtractionBounds.maxExportBytes});
        CREATE TEMP TABLE revisit_chunks (id INTEGER PRIMARY KEY);
        INSERT INTO revisit_chunks SELECT id FROM chunks WHERE sha256 IN (SELECT sha256 FROM revisit);
        DELETE FROM chunk_text WHERE rowid IN (SELECT id FROM revisit_chunks);
        DELETE FROM embedding_tries WHERE chunk_id IN (SELECT id FROM revisit_chunks);
        DELETE FROM vectors WHERE chunk_id IN (SELECT id FROM revisit_chunks);
        DELETE FROM chunks WHERE id IN (SELECT id FROM revisit_chunks);
        DELETE FROM contents WHERE sha256 IN (SELECT sha256 FROM revisit);
        DROP TABLE revisit_chunks;
        DROP TABLE revisit;
        DELETE FROM meta WHERE key = 'passFinished'`);
      // Readers must discard vector caches made before the invalidated rows were removed.
      db.prepare("INSERT OR REPLACE INTO meta (key,value) VALUES ('vectorsToken',?),('changeToken',?)").run(randomUUID(), randomUUID());
    }
    if (version < 15) {
      // Old PDFs have no per-page record of which images they skipped. Recheck them once
      // under a fresh content key. Text-only mode retains its original cache.
      db.exec(`UPDATE files SET status = 'pending', reason = NULL, reader_tries = 0
        WHERE status = 'binary' OR (status = 'indexed' AND lower(path) LIKE '%.pdf'
          AND COALESCE((SELECT value FROM meta WHERE key = 'pictureReading'), 'yes') <> 'no');
        DELETE FROM meta WHERE key = 'passFinished' AND EXISTS (SELECT 1 FROM files WHERE status = 'pending')`);
    }
    if (version < 16) db.exec("ALTER TABLE files ADD COLUMN identity TEXT; DELETE FROM meta WHERE key = 'passFinished'");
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
    identity: typeof row.identity === "string" ? row.identity : null,
    sha256: row.sha256 === null || row.sha256 === undefined ? null : contentDigest(String(row.sha256)),
    status: String(row.status) as IndexedFileRow["status"],
    indexedAt: row.indexed_at === null || row.indexed_at === undefined ? null : String(row.indexed_at),
    inProgress: Number(row.in_progress) === 1,
    unfinishedReads: Number(row.unfinished_reads),
    reason: row.reason === "interrupted" || isPdfNotReadReason(row.reason) ? row.reason : null,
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
