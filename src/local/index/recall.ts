/**
 * Ranked search over one Connected Folder's index (docs/index-and-recall.md).
 *
 * Lexical candidates come from FTS5 (bm25) and semantic candidates from a
 * brute-force cosine scan of the folder's vectors; the two lists are merged by
 * reciprocal rank fusion with a small recency boost. Every hit is checked
 * against the disk when it is returned: a file whose size or modification
 * time no longer matches what was indexed is flagged `fresh: false` and
 * handed to `onStale` for re-indexing, never returned as current.
 *
 * `recallConnectedFolder` reads one folder's index and knows nothing of
 * other folders. Scores are rank-based, so a caller can run it over several
 * Connected Folders, tag each hit with its folder, and merge by score.
 */

import { lstat, stat } from "node:fs/promises";
import { join } from "node:path";

import { conversationsDir } from "../agent/chat-store.js";
import { embedderUnavailableReason, noEmbedder, normalizeVector, type ConnectedFolderIndexEmbedder, type EmbedderUnavailableReason } from "./embedder.js";
import { cachedVectors, scanVectors } from "./vector-cache.js";
import { ConnectedFolderIndexStore, connectedFolderIndexFile, indexedFileStatuses, type ChunkLocation, type IndexedFileRow, type IndexedFileStatus } from "./store.js";

export type RecallKind = "files" | "chats";
export type RecallReason = "lexical" | "semantic";

export interface RecallOptions {
  /** Hits to return; default 10, at most 50. */
  limit?: number;
  /** Only files at or under this Connected Folder–relative path. */
  path?: string;
  /** Which sources to search; default both. */
  kinds?: readonly RecallKind[];
  /** A Connected Folder–relative file path: return its neighbours instead of matching a query. */
  similarTo?: string;
  embedder?: ConnectedFolderIndexEmbedder;
  signal?: AbortSignal;
  /** Told about each stale hit's path so the caller can queue it for re-indexing. */
  onStale?: (path: string) => void;
  /** The caller's knowledge of a sync in progress, reported in coverage. */
  running?: boolean;
}

interface RecallHitBase {
  /** Where to look inside the source. */
  location: ChunkLocation;
  /** A bounded excerpt of the matching chunk; read the original before relying on it. */
  excerpt: string;
  /** Fused rank score: comparable between hits of one result and across folders queried the same way. */
  score: number;
  reasons: RecallReason[];
  /** The content hash the excerpt was read from. */
  sha256: string;
  indexedAt: string | null;
  /** True when the source still matches what was indexed (checked at return). */
  fresh: boolean;
}

export interface RecallFileHit extends RecallHitBase {
  source: "file";
  path: string;
  /** The file's modification time as indexed. */
  modifiedAt?: string;
  /** Other paths holding exactly the same bytes. */
  duplicates?: string[];
}

export interface RecallChatHit extends RecallHitBase {
  source: "chat";
  conversationId: string;
  messageId: string;
  title: string;
  role: string;
  createdAt: string;
}

export type RecallHit = RecallFileHit | RecallChatHit;

export interface RecallCoverage {
  /**
   * `not-indexed`: nothing is known yet; every count is then null, never
   * zero. `words-only`: every file and Chat is in the index for words, but
   * this computer has no embedder (or it is paused after a failure), so
   * nothing is ranked by meaning. `complete`: words and meaning both.
   */
  state: "not-indexed" | "partial" | "words-only" | "complete";
  /**
   * True when every indexable file and Chat has been read, its prose
   * embedded, and the walk saw the whole folder. A file is read as far as
   * the per-file bounds allow; `partlyIndexed` counts those cut short, so
   * complete never means every file was read in full.
   */
  complete: boolean;
  /** Every indexable file and Chat has been read for words (each to its per-file bounds), and the walk saw the whole folder. Absent before the first walk. */
  wordsComplete?: boolean;
  /** Indexed files whose text was cut at a per-file bound and so is indexed only in part. Absent before the first walk. */
  partlyIndexed?: number;
  /** Indexed prose files longer than the part that is embedded (a file's first 400 chunks): ranked by meaning only in that part. */
  partlyEmbedded?: number;
  /** Unreadable files given up on because reading them stopped the app (counted within `files.unreadable`). */
  stoppedTheApp?: number;
  /** Prose vectors: all made, some still to make, or none because no embedder is available. Absent before the first walk. */
  vectors?: "complete" | "partial" | "none";
  /** Files by status; null when the folder has never been indexed. */
  files: Record<IndexedFileStatus, number> | null;
  chatMessages: number | null;
  /**
   * Chunks, how many are prose and so embedded (`embeddable`; code and data
   * are ranked by words only), and how many of those the current embedder
   * has seen; null before the first sync.
   */
  chunks: { total: number; embedded: number; embeddable?: number; withoutVector?: number } | null;
  /** The embedder whose vectors ranked this result, or `none`. */
  embedder: string;
  /**
   * `hybrid` when semantic candidates took part, `lexical` otherwise. In a
   * status read with no query, what a query would use now.
   */
  ranking: "hybrid" | "lexical";
  /** Why ranking was lexical only, when it was. */
  lexicalOnlyReason?: "embedder-unavailable" | "not-embedded-yet" | "no-query-vector";
  /** With `lexicalOnlyReason: "embedder-unavailable"`: why (`describeEmbedderUnavailable` puts it in words). */
  embedderUnavailableReason?: EmbedderUnavailableReason;
  lastSyncAt: string | null;
  running: boolean;
  /** What the last walk left out and whether a bound stopped it; null before the first sync. */
  walk: { complete: boolean; stoppedBy: string | null; excluded: Record<string, number> } | null;
  /** Hits in this result that no longer match the disk. */
  staleHits: number;
}

export interface RecallResult {
  query: string;
  similarTo?: string;
  hits: RecallHit[];
  coverage: RecallCoverage;
}

const candidateCount = 200;
const rrfConstant = 60;
/**
 * Cosine similarity below this is not a semantic match for the Granite
 * model: on the test sets it was chosen with, every best relevant match
 * scored above it and 78% of unrelated pairs below (docs/index-and-recall.md).
 */
const semanticFloor = 0.6;
const maxExcerptCharacters = 320;
/** Paths of one content checked for freshness per hit. */
const maxCheckedDuplicates = 8;

export async function recallConnectedFolder(connectedFolderRoot: string, rawQuery: string, options: RecallOptions = {}): Promise<RecallResult> {
  const query = rawQuery.trim();
  const similarTo = options.similarTo ? normalizeConnectedFolderPath(options.similarTo) : undefined;
  if (!query && !similarTo) throw Object.assign(new Error("Enter something to search for."), { statusCode: 400 });
  const limit = Math.max(1, Math.min(50, Math.trunc(options.limit ?? 10)));
  const kinds = new Set<RecallKind>(options.kinds?.length ? options.kinds : ["files", "chats"]);
  const prefix = options.path ? normalizeConnectedFolderPath(options.path) : "";
  const embedder = options.embedder ?? noEmbedder;
  aborted(options.signal);
  const store = ConnectedFolderIndexStore.open(connectedFolderRoot, { create: false });
  if (!store) {
    return { query, ...(similarTo ? { similarTo } : {}), hits: [], coverage: emptyCoverage(embedder, options.running ?? false) };
  }
  try {
    const coverage = readCoverage(store, embedder, options.running ?? false);
    // Lexical candidates.
    let lexicalTerms = query ? queryTerms(query) : [];
    let similarSha: string | null = null;
    let similarVector: Float32Array | null = null;
    if (similarTo) {
      const row = store.getFile(similarTo);
      if (!row?.sha256 || row.status !== "indexed") {
        throw Object.assign(new Error("That file is not indexed yet."), { statusCode: 409 });
      }
      similarSha = row.sha256;
      if (!lexicalTerms.length) lexicalTerms = salientTerms(store.chunkTextsForSha(row.sha256, 3).join(" "));
      similarVector = meanVector(store.vectorsForSha(row.sha256, embedder.id));
    }
    const lexical = lexicalTerms.length
      ? store.lexical(lexicalTerms.map((term) => `"${term.replace(/"/g, "\"\"")}"`).join(" OR "), candidateCount)
      : [];
    // Semantic candidates.
    let semantic: Array<{ chunkId: number; score: number }> = [];
    const vectorCount = memoized(store, `vectors\0${embedder.id}`, () => store.countVectors(embedder.id));
    if (embedder.available() && vectorCount > 0) {
      const queryVector = similarTo
        ? similarVector
        : (await embedder.embed([{ text: query }], options.signal, { priority: "query" }))[0]?.vector ?? null;
      aborted(options.signal);
      if (queryVector) {
        // The scan gives the event loop back every few milliseconds, so a
        // large folder never blocks the host. The folder's vectors are kept
        // in memory between searches (vector-cache.ts).
        const bestByChunk = new Map<number, number>();
        const vectors = await cachedVectors(store, connectedFolderRoot, embedder.id, embedder.dimension || queryVector.length, options.signal);
        await scanVectors(vectors, queryVector, semanticFloor, bestByChunk, options.signal);
        semantic = [...bestByChunk.entries()].map(([chunkId, score]) => ({ chunkId, score })).sort((a, b) => b.score - a.score).slice(0, candidateCount);
        coverage.ranking = "hybrid";
        delete coverage.lexicalOnlyReason;
        delete coverage.embedderUnavailableReason;
      } else {
        coverage.ranking = "lexical";
        // The worker failed on the query (it is now paused) or had no vector for it.
        const reason = embedderUnavailableReason(embedder);
        if (reason) { coverage.lexicalOnlyReason = "embedder-unavailable"; coverage.embedderUnavailableReason = reason; coverage.embedder = "none"; }
        else coverage.lexicalOnlyReason = "no-query-vector";
      }
    }
    // Fusion.
    const fused = new Map<number, { score: number; reasons: Set<RecallReason> }>();
    const add = (list: Array<{ chunkId: number }>, reason: RecallReason) => list.forEach((item, rank) => {
      const entry = fused.get(item.chunkId) ?? { score: 0, reasons: new Set<RecallReason>() };
      entry.score += 1 / (rrfConstant + rank + 1);
      entry.reasons.add(reason);
      fused.set(item.chunkId, entry);
    });
    add(lexical, "lexical");
    add(semantic, "semantic");
    // Resolve chunks to their sources, keeping each source's best chunk.
    const now = Date.now();
    const best = new Map<string, { hit: RecallHit; mtimeMs?: number; createdAt?: string; rows?: IndexedFileRow[] }>();
    for (const [chunkId, entry] of [...fused.entries()].sort((a, b) => b[1].score - a[1].score)) {
      aborted(options.signal);
      const chunk = store.chunk(chunkId);
      if (!chunk || chunk.sha256 === similarSha) continue;
      const base = {
        location: chunk.location,
        excerpt: excerpt(chunk.text, lexicalTerms),
        reasons: [...entry.reasons].sort() as RecallReason[],
        sha256: chunk.sha256,
      };
      if (kinds.has("files")) {
        const files = store.filesWithSha(chunk.sha256).filter((file) => !prefix || file.path === prefix || file.path.startsWith(`${prefix}/`));
        if (files.length) {
          const [first, ...rest] = files;
          const key = `file:${chunk.sha256}`;
          const score = entry.score * recencyFactor(now - first!.mtimeMs);
          if (!best.has(key) || best.get(key)!.hit.score < score) {
            best.set(key, {
              hit: { source: "file", path: first!.path, ...(Number.isFinite(first!.mtimeMs) ? { modifiedAt: new Date(first!.mtimeMs).toISOString() } : {}), ...(rest.length ? { duplicates: rest.map((file) => file.path) } : {}), ...base, score, indexedAt: first!.indexedAt, fresh: true },
              rows: files,
            });
          }
        }
      }
      if (kinds.has("chats") && !prefix) {
        for (const message of store.chatMessagesWithSha(chunk.sha256)) {
          const key = `chat:${message.conversationId}:${message.messageId}`;
          const created = Date.parse(message.createdAt);
          const score = entry.score * recencyFactor(Number.isFinite(created) ? now - created : Number.POSITIVE_INFINITY);
          if (!best.has(key) || best.get(key)!.hit.score < score) {
            best.set(key, {
              hit: { source: "chat", conversationId: message.conversationId, messageId: message.messageId, title: message.title, role: message.role, createdAt: message.createdAt, ...base, score, indexedAt: null, fresh: true },
            });
          }
        }
      }
      if (best.size >= limit * 3) break;
    }
    const ranked = [...best.values()].sort((a, b) => b.hit.score - a.hit.score).slice(0, limit);
    // Freshness at return.
    for (const item of ranked) {
      if (item.hit.source === "file" && item.rows) {
        // Every path holding these bytes is checked: the hit names a fresh
        // one when there is one, and lists only the fresh others.
        const fresh: IndexedFileRow[] = [];
        for (const row of item.rows.slice(0, maxCheckedDuplicates)) {
          const info = await lstat(join(connectedFolderRoot, row.path)).catch(() => null);
          if (info?.isFile() && info.size === row.size && info.mtimeMs === row.mtimeMs) fresh.push(row);
          else options.onStale?.(row.path);
        }
        const shown = fresh[0] ?? item.rows[0]!;
        const others = fresh.slice(1).map((row) => row.path);
        item.hit = {
          ...item.hit,
          path: shown.path,
          ...(Number.isFinite(shown.mtimeMs) ? { modifiedAt: new Date(shown.mtimeMs).toISOString() } : {}),
          indexedAt: shown.indexedAt,
          fresh: fresh.length > 0,
        } as RecallFileHit;
        if (others.length) (item.hit as RecallFileHit).duplicates = others; else delete (item.hit as RecallFileHit).duplicates;
        if (!item.hit.fresh) coverage.staleHits++;
      } else if (item.hit.source === "chat") {
        const info = await stat(join(conversationsDir(connectedFolderRoot), `${item.hit.conversationId}.jsonl`)).catch(() => null);
        item.hit.fresh = Boolean(info?.isFile());
        if (!item.hit.fresh) coverage.staleHits++;
      }
    }
    return { query, ...(similarTo ? { similarTo } : {}), hits: ranked.map((item) => ({ ...item.hit, score: round(item.hit.score) })), coverage };
  } finally {
    store.close();
  }
}

/** The index's status without a query: the same coverage a ranked search reports. */
export function readConnectedFolderIndexCoverage(connectedFolderRoot: string, embedder: ConnectedFolderIndexEmbedder, running: boolean): RecallCoverage {
  const store = ConnectedFolderIndexStore.open(connectedFolderRoot, { create: false });
  if (!store) return emptyCoverage(embedder, running);
  try { return readCoverage(store, embedder, running); } finally { store.close(); }
}

/**
 * Counts over every chunk cost tens of milliseconds on a large index and
 * change only when the index does, so they are kept per index file until its
 * change token moves.
 */
const memo = new Map<string, { token: string; value: unknown }>();
function memoized<T>(store: ConnectedFolderIndexStore, key: string, compute: () => T): T {
  const token = store.changeToken();
  const fullKey = `${store.file}\0${key}`;
  const known = memo.get(fullKey);
  if (known && known.token === token && token) return known.value as T;
  const value = compute();
  if (memo.size > 512) memo.clear();
  memo.set(fullKey, { token, value });
  return value;
}

function vectorCounts(store: ConnectedFolderIndexStore, embedder: string, available: boolean): { embedded: number; embeddable: number; vectors: number; partlyIndexed: number; partlyEmbedded: number; stoppedTheApp: number } {
  return memoized(store, `counts\0${embedder}\0${available}`, () => ({
    embedded: available ? store.countEmbedded(embedder) : 0,
    embeddable: store.countEmbeddableChunks(),
    vectors: available ? store.countVectors(embedder) : 0,
    partlyIndexed: store.countPartlyIndexed(),
    partlyEmbedded: store.countPartlyEmbedded(),
    stoppedTheApp: store.countStoppedTheApp(),
  }));
}

function emptyCoverage(embedder: ConnectedFolderIndexEmbedder, running: boolean): RecallCoverage {
  const reason = embedderUnavailableReason(embedder);
  return {
    state: "not-indexed", complete: false, files: null, chatMessages: null, chunks: null,
    embedder: reason ? "none" : embedder.id, ranking: "lexical",
    ...(reason ? { lexicalOnlyReason: "embedder-unavailable" as const, embedderUnavailableReason: reason } : { lexicalOnlyReason: "not-embedded-yet" as const }),
    lastSyncAt: null, running, walk: null, staleHits: 0,
  };
}

function readCoverage(store: ConnectedFolderIndexStore, embedder: ConnectedFolderIndexEmbedder, running: boolean): RecallCoverage {
  const lastSyncAt = store.getMeta("lastSyncAt");
  // Counts are known once a walk has been recorded, even before a pass finishes.
  if (!lastSyncAt && !store.getMeta("walk")) return emptyCoverage(embedder, running);
  const files = store.countFilesByStatus();
  const total = store.countChunks();
  const reason = embedderUnavailableReason(embedder);
  const available = reason === null;
  const { embedded, embeddable, vectors, partlyIndexed, partlyEmbedded, stoppedTheApp } = vectorCounts(store, embedder.id, available);
  let walk: RecallCoverage["walk"] = null;
  try { walk = JSON.parse(store.getMeta("walk") ?? "null") as RecallCoverage["walk"]; } catch { walk = null; }
  const chatsComplete = store.getMeta("chatsComplete") === "true";
  const wordsComplete = Boolean(walk?.complete) && files.pending === 0 && chatsComplete;
  const vectorState: NonNullable<RecallCoverage["vectors"]> = !available ? "none" : embedded >= embeddable ? "complete" : "partial";
  const complete = wordsComplete && vectorState === "complete";
  return {
    state: complete ? "complete" : wordsComplete && vectorState === "none" ? "words-only" : "partial",
    complete,
    wordsComplete,
    vectors: vectorState,
    files,
    chatMessages: store.countChatMessages(),
    // Chunks the embedder saw but gave no vector are counted as seen (they are
    // never offered again) and apart, so meaning is never claimed for them.
    chunks: { total, embedded, embeddable, ...(available ? { withoutVector: Math.max(0, embedded - vectors) } : {}) },
    partlyIndexed,
    partlyEmbedded,
    stoppedTheApp,
    embedder: available ? embedder.id : "none",
    // What a query would do now: the same rule `recallConnectedFolder` follows.
    ...(available && vectors > 0
      ? { ranking: "hybrid" as const }
      : reason
        ? { ranking: "lexical" as const, lexicalOnlyReason: "embedder-unavailable" as const, embedderUnavailableReason: reason }
        : { ranking: "lexical" as const, lexicalOnlyReason: "not-embedded-yet" as const }),
    lastSyncAt,
    running,
    walk,
    staleHits: 0,
  };
}

/** Words of the query as FTS5 terms, each quoted so no query text is read as FTS syntax. */
export function queryTerms(query: string): string[] {
  const seen = new Set<string>();
  for (const match of query.toLocaleLowerCase().matchAll(/[\p{L}\p{N}]+/gu)) {
    if (seen.size >= 24) break;
    seen.add(match[0]);
  }
  return [...seen];
}

const stopWords = new Set("about after also been before being between both could does each from have here into just like more most much must only other over same should some such than that their them then there these they this those through very what when where which while will with would your".split(" "));

function salientTerms(text: string): string[] {
  const counts = new Map<string, number>();
  for (const match of text.toLocaleLowerCase().matchAll(/[\p{L}][\p{L}\p{N}]{3,}/gu)) {
    if (!stopWords.has(match[0])) counts.set(match[0], (counts.get(match[0]) ?? 0) + 1);
  }
  return [...counts.entries()].sort((a, b) => b[1] - a[1] || b[0].length - a[0].length).slice(0, 12).map(([word]) => word);
}

/** The normalized mean of a file's chunk vectors: what "similar to this file" searches with. */
function meanVector(vectors: Float32Array[]): Float32Array | null {
  const first = vectors[0];
  if (!first) return null;
  const sum = new Float32Array(first.length);
  for (const vector of vectors) {
    if (vector.length !== sum.length) continue;
    for (let index = 0; index < vector.length; index++) sum[index]! += vector[index]!;
  }
  return normalizeVector(sum);
}

/** Up to 10% more for something changed today, fading over a few months. */
function recencyFactor(ageMs: number): number {
  if (!Number.isFinite(ageMs) || ageMs < 0) return 1;
  return 1 + 0.1 * Math.exp(-ageMs / (90 * 24 * 60 * 60 * 1000));
}

function excerpt(text: string, terms: string[]): string {
  const flat = text.replace(/\s+/gu, " ").trim();
  if (flat.length <= maxExcerptCharacters) return flat;
  const lower = flat.toLocaleLowerCase();
  let at = -1;
  for (const term of terms) {
    const found = lower.indexOf(term);
    if (found >= 0 && (at < 0 || found < at)) at = found;
  }
  const start = at < 0 ? 0 : Math.max(0, at - 100);
  const body = flat.slice(start, start + maxExcerptCharacters).trim();
  return `${start ? "…" : ""}${body}${start + maxExcerptCharacters < flat.length ? "…" : ""}`;
}

/** A Connected Folder–relative path as the index stores it: `/`-separated, no leading or trailing slash. */
function normalizeConnectedFolderPath(value: string): string {
  const segments = value.replace(/\\/g, "/").split("/").filter((segment) => segment && segment !== ".");
  if (segments.includes("..")) throw Object.assign(new Error("A search path must stay inside the Connected Folder."), { statusCode: 400 });
  return segments.join("/");
}

function round(value: number): number {
  return Math.round(value * 1e6) / 1e6;
}

function aborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw Object.assign(new Error("Search cancelled."), { name: "AbortError" });
}

export { indexedFileStatuses };
