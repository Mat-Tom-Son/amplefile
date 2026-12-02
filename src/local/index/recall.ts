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

import { existsSync } from "node:fs";
import { lstat } from "node:fs/promises";
import { join } from "node:path";

import { fileChangeIdentity } from "../file-version.js";
import { readIndexChat } from "./chat-transcript.js";
import { conversationsDir } from "../agent/chat-store.js";
import { indexFilePolicy } from "./content-policy.js";
import { embedderRankingReferenceCount } from "./embedder-calibration.js";
import { embeddedVector, embedderUnavailableReason, isEmbedMiss, noEmbedder, normalizeVector, type ConnectedFolderIndexEmbedder, type EmbedderUnavailableReason } from "./embedder.js";
import { orderRecallHits, type RecallStrength } from "./hit-order.js";
import type { PdfNotReadReason } from "./reader-contract.js";
import { indexDisabledReason } from "./embedder-words.js";
import { cachedVectors, scanVectors } from "./vector-cache.js";
import { chatMessageDigest, contentDigest, isIndexReadFailure, recallChunkScope, ConnectedFolderIndexStore, connectedFolderIndexFile, indexedFileStatuses, type ChunkLocation, type IndexedFileRow, type IndexedFileStatus } from "./store.js";

export type RecallKind = "files" | "chats";
export type RecallReason = "lexical" | "semantic";

export interface RecallOptions {
  exact?: boolean;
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
  /** Exclude this Chat, or its messages from the start of the current request onward. */
  excludeChat?: { id: string; from?: string };
  /** The caller's knowledge of a sync in progress, reported in coverage. */
  running?: boolean;
}

interface RecallHitBase {
  /** Where to look inside the source. */
  location: ChunkLocation;
  /** A bounded excerpt of the matching chunk; read the original before relying on it. */
  excerpt: string;
  /**
   * Fused rank score: each rank weighted by the strength of its evidence, which
   * is measured the same way in every folder, so hits of several folders
   * queried the same way merge by it (after `strength`; see hit-order.ts).
   */
  score: number;
  reasons: RecallReason[];
  /**
   * `strong`: a lexical match on enough of the query's distinctive words, or a
   * cosine well clear of what unrelated text scores for this query. `weak`:
   * neither; every weak hit is said to be "possibly related". A ranking aid,
   * not a verdict: a strong hit can be unrelated and a weak one the answer.
   */
  strength?: RecallStrength;
  /** The cosine between the query and the matching chunk, when it matched by meaning. */
  cosine?: number;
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
  /** The index file exists, but this read could not use it. Counts are unknown. */
  indexUnreadable?: true;
  disabledReason?: string;
  /**
   * `not-indexed`: nothing is known yet; every count is then null, never
   * zero. `words-only`: every file and Chat is in the index for words, but
   * there is no available embedder or no eligible prose, so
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
  /** Every indexable file has been read to its bounds, the Chats were read in full, and the walk saw the whole folder. Absent before the first walk. */
  wordsComplete?: boolean;
  /** Indexed files whose text was cut at a per-file bound and so is indexed only in part. Absent before the first walk. */
  partlyIndexed?: number;
  /** Indexed prose files longer than the part that is embedded (a file's first 400 chunks): ranked by meaning only in that part. */
  partlyEmbedded?: number;
  /** Unreadable files that were being read when AmpleFile stopped twice (counted within `files.unreadable`). */
  stoppedTheApp?: number;
  /** PDFs the reader did not read, by reason (counted within `files.unreadable`); only reasons with files appear. */
  pdfsNotRead?: Partial<Record<PdfNotReadReason, number>>;
  /** Set while the PDF reader would not start: PDFs wait, pending, until the app is launched again. */
  pdfReader?: "unavailable";
  /** Complete when all eligible passages have usable vectors; none when there is no eligible prose or available embedder. */
  vectors?: "complete" | "partial" | "none";
  /** Files by status; null when the folder has never been indexed. */
  files: Record<IndexedFileStatus, number> | null;
  chatMessages: number | null;
  chatsComplete?: boolean;
  /**
   * Chunks, how many are prose and so embedded (`embeddable`; code and data
   * are ranked by words only), and how many of those the current embedder
   * has seen; null before the first sync.
   */
  chunks: { total: number; embedded: number; embeddable?: number; withVector?: number; withoutVector?: number } | null;
  /** The embedder whose vectors ranked this result, or `none`. */
  embedder: string;
  /**
   * `hybrid` when semantic candidates took part, `lexical` otherwise. In a
   * status read with no query, what a query would use now.
   */
  ranking: "hybrid" | "lexical";
  /** Why ranking was lexical only, when it was. */
  lexicalOnlyReason?: "embedder-unavailable" | "not-embedded-yet" | "no-usable-vectors" | "no-query-vector" | "embedder-not-ready";
  /** With `lexicalOnlyReason: "embedder-unavailable"`: why (`describeEmbedderUnavailable` puts it in words). */
  embedderUnavailableReason?: EmbedderUnavailableReason;
  /** With `embedderUnavailableReason: "system-too-old"`: the system ranking by meaning needs, in words ("macOS 14.0 or later"). */
  embedderRequirement?: string;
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
 * A sanity floor, not a relevance cut: with this model unrelated texts score
 * 0.50 at the median and up to 0.74, while a short query against a long chunk
 * holding one relevant sentence can score 0.48. No absolute or per-query
 * threshold separates them (tests/fixtures/index-eval/relevance.json), so
 * meaning contributes its best `candidateCount` chunks above this floor and
 * rank fusion with the words orders them (docs/index-and-recall.md).
 */
const semanticFloor = 0.4;
/**
 * A query word found in at least this share of the folder's chunks (and in
 * at least `commonWordMinimum` of them) is too common to rank by: like "the"
 * or "für", it matches nearly everything. It is left out of the lexical half
 * when the query has other words; words below it still weigh less the more
 * chunks hold them (see `rankingWords`). Measured on the index itself, so no
 * language's word list is assumed. A quarter left out words a technical
 * folder's questions need ("folder" in this repository's docs); half keeps
 * them, and the weighting does the rest.
 */
const commonWordShare = 0.5;
const commonWordMinimum = 3;
/** Folders with fewer chunks than this rank by every word: shares mean little there. */
const commonWordMinimumChunks = 8;
const maxExcerptCharacters = 320;
/** Paths of one content checked for freshness per hit. */
const maxCheckedDuplicates = 8;

export function disabledRecall(query: string, similarTo?: string, reason = indexDisabledReason): RecallResult {
  return { query: query.trim(), ...(similarTo ? { similarTo } : {}), hits: [], coverage: {
    state: "not-indexed", complete: false, files: null, chatMessages: null, chunks: null, embedder: "none",
    ranking: "lexical", lastSyncAt: null, running: false, walk: null, staleHits: 0, disabledReason: reason,
  } };
}

export async function recallConnectedFolder(connectedFolderRoot: string, rawQuery: string, options: RecallOptions = {}): Promise<RecallResult> {
  const query = rawQuery.trim();
  const similarTo = options.similarTo ? normalizeConnectedFolderPath(options.similarTo) : undefined;
  if (!query && !similarTo) throw Object.assign(new Error("Enter something to search for."), { statusCode: 400 });
  const limit = Math.max(1, Math.min(50, Math.trunc(options.limit ?? 10)));
  const kinds = new Set<RecallKind>(options.kinds?.length ? options.kinds : ["files", "chats"]);
  const prefix = options.path ? normalizeConnectedFolderPath(options.path) : "";
  const embedder = options.embedder ?? noEmbedder;
  aborted(options.signal);
  const store = ConnectedFolderIndexStore.openReadOnly(connectedFolderRoot);
  const unavailable = (): RecallResult => ({ query, ...(similarTo ? { similarTo } : {}), hits: [], coverage: unavailableCoverage(connectedFolderRoot, embedder, options.running ?? false) });
  if (!store) return unavailable();
  try {
    const coverage = readCoverage(store, embedder, options.running ?? false);
    // Lexical candidates.
    let lexicalTerms = query ? queryTerms(query) : [];
    let similarSha: string | null = null;
    let similarVector: Float32Array | null = null;
    if (similarTo) {
      const row = store.getFile(similarTo);
      const policy = await indexFilePolicy(connectedFolderRoot).catch(() => null);
      const info = await policy?.fileInfo(similarTo, options.signal);
      if (!row?.sha256 || row.status !== "indexed" || !info || info.identity !== row.identity) {
        if (row?.status === "indexed") options.onStale?.(similarTo);
        throw Object.assign(new Error("That file is not indexed yet."), { statusCode: 409 });
      }
      similarSha = store.fileContentKey(row.sha256, similarTo);
      if (!lexicalTerms.length) lexicalTerms = salientTerms(store.chunkTextsForSha(similarSha, 3).join(" "));
      similarVector = meanVector(store.vectorsForSha(similarSha, embedder.id));
    }
    const ranking = query ? await rankingWords(store, lexicalTerms, options.signal) : { terms: lexicalTerms, weights: new Map<string, number>(), rare: new Set<string>(lexicalTerms) };
    const rankingTerms = ranking.terms;
    const scope = recallChunkScope(kinds.has("files"), kinds.has("chats"), prefix, options.excludeChat);
    const literal = options.exact ? query.replace(/\s+/gu, " ").toLocaleLowerCase() : "";
    const expression = literal ? '"' + literal.replaceAll('"', '""') + '"' : rankingTerms.map(ftsTerm).join(" OR ");
    const lexical = expression.length
      ? store.lexical(expression, candidateCount, scope)
      : [];
    // Semantic candidates.
    let semantic: Array<{ chunkId: number; score: number }> = [];
    let semanticWeights: number[] = [];
    let semanticStrong: boolean[] = [];
    const vectorCount = memoized(store, `vectors\0${embedder.id}`, () => store.countVectors(embedder.id));
    if (literal) coverage.ranking = "lexical";
    if (!literal && embedder.available() && vectorCount > 0) {
      const answer = similarTo ? null : (await embedder.embed([{ text: query }], options.signal, { priority: "query" }))[0];
      const queryVector = similarTo ? similarVector : embeddedVector(answer);
      aborted(options.signal);
      if (queryVector) {
        // The scan gives the event loop back every few milliseconds, so a
        // large folder never blocks the host. The folder's vectors are kept
        // in memory between searches (vector-cache.ts).
        const bestByChunk = new Map<number, number>();
        const vectors = await cachedVectors(store, connectedFolderRoot, embedder.id, embedder.dimension || queryVector.length, options.signal, embedder.loaded);
        await scanVectors(vectors, queryVector, semanticFloor, bestByChunk, options.signal);
        const eligible = scope && store.scopedChunkIds(scope);
        semantic = [...bestByChunk].filter(([id]) => !eligible || eligible.has(id))
          .map(([chunkId, score]) => ({ chunkId, score })).sort((a, b) => b.score - a.score).slice(0, candidateCount);
        // Against unrelated text for this query, the same in every folder:
        // the prose references weigh the rank, and all of them, text that is
        // not prose included, decide whether it is strong (embedder-calibration.ts).
        const references = embedder.calibration?.()?.filter((reference) => reference.length === queryVector.length) ?? [];
        const ranking = queryBaseline(queryVector, references.slice(0, embedderRankingReferenceCount));
        const strength = queryBaseline(queryVector, references);
        // Stored vectors use eight-bit components. Classify at the measured
        // cutoff's precision so small backend differences need not change the
        // strength label or spend another slot in the weak-result limit.
        semanticStrong = semantic.map((item) => {
          const z = (item.score - strength.mean) / strength.deviation;
          return Math.round(z * 10) / 10 >= semanticStrongZ;
        });
        semanticWeights = semantic.map((item) => evidenceWeight(((item.score - ranking.mean) / ranking.deviation - semanticNoiseZ) / (semanticFullZ - semanticNoiseZ)));
        coverage.ranking = "hybrid";
        delete coverage.lexicalOnlyReason;
        delete coverage.embedderUnavailableReason;
      } else {
        coverage.ranking = "lexical";
        // The query's vector took too long (the search answers by words now),
        // the worker failed on it, or it has no vector.
        const reason = embedderUnavailableReason(embedder);
        if (isEmbedMiss(answer) && answer.miss === "not-ready" && !reason) coverage.lexicalOnlyReason = "embedder-not-ready";
        else if (reason) Object.assign(coverage, readCoverage(store, embedder, coverage.running));
        else coverage.lexicalOnlyReason = "no-query-vector";
      }
    }
    // Fusion: reciprocal ranks, each weighted by how strong its evidence is
    // (see `evidenceWeight`), so a chunk matching one of three words, or one
    // that is only as close as the folder's bulk, does not outrank one that
    // stands out on the other list.
    const fused = new Map<number, { score: number; reasons: Set<RecallReason>; strong: boolean; cosine?: number }>();
    const add = (list: Array<{ chunkId: number }>, reason: RecallReason, weight: (index: number) => number, strong: (index: number) => boolean, cosine?: (index: number) => number) => list.forEach((item, rank) => {
      const entry = fused.get(item.chunkId) ?? { score: 0, reasons: new Set<RecallReason>(), strong: false };
      entry.score += weight(rank) / (rrfConstant + rank + 1);
      entry.reasons.add(reason);
      if (strong(rank)) entry.strong = true;
      if (cosine) entry.cosine = cosine(rank);
      fused.set(item.chunkId, entry);
    });
    const shares = lexicalShares(store, lexical, rankingTerms, ranking.weights, ranking.rare);
    add(lexical, "lexical", (index) => evidenceWeight(shares[index]?.share ?? 0), (index) => (shares[index]?.share ?? 0) >= strongWordShare && shares[index]!.telling);
    add(semantic, "semantic", (index) => semanticWeights[index] ?? evidenceFloor, (index) => semanticStrong[index] ?? false, (index) => semantic[index]!.score);
    // Resolve chunks to their sources, keeping each source's best chunk.
    const now = Date.now();
    const best = new Map<string, { hit: RecallHit; identity?: string | null; mtimeMs?: number; createdAt?: string; rows?: IndexedFileRow[] }>();
    const transcripts = new Map<string, { identity: string; digests: Map<string, string> }>();
    async function verifiedMessage(id: string, messageId: string, digest: string, indexedIdentity?: string | null) {
      const path = join(conversationsDir(connectedFolderRoot), id + ".jsonl");
      const info = await lstat(path, { bigint: true }).catch(() => null);
      if (info?.isFile()) {
        const identity = fileChangeIdentity(info);
        if (identity === indexedIdentity) return true;
        let cached = transcripts.get(id);
        if (cached?.identity !== identity) {
          const digests = new Map<string, string>();
          const chat = await readIndexChat(path, messages => {
            aborted(options.signal);
            for (const message of messages) if (!message.kind) digests.set(message.id, chatMessageDigest(message.content));
            return true;
          });
          if (!chat?.authored || chat.identity !== identity) digests.clear();
          cached = { identity, digests };
          transcripts.set(id, cached);
        }
        if (cached.digests.get(messageId) === digest) return true;
      }
      options.onStale?.(id + ".jsonl");
      return false;
    }
    for (const [chunkId, entry] of [...fused.entries()].sort((a, b) => b[1].score - a[1].score)) {
      aborted(options.signal);
      const chunk = store.chunk(chunkId);
      if (!chunk || chunk.sha256 === similarSha) continue;
      if (literal && !chunk.text.replace(/\s+/gu, " ").toLocaleLowerCase().includes(literal)) continue;
      const base = {
        location: chunk.location,
        excerpt: excerpt(chunk.text, literal ? [literal] : lexicalTerms),
        reasons: [...entry.reasons].sort() as RecallReason[],
        strength: (literal || entry.strong ? "strong" : "weak") as RecallStrength,
        ...(entry.cosine !== undefined ? { cosine: round3(entry.cosine) } : {}),
        sha256: contentDigest(chunk.sha256),
      };
      // A source keeps its best chunk: strong before weak, then by score.
      const better = (current: RecallHit | undefined, score: number) => !current
        || (current.strength === "weak" && base.strength === "strong")
        || (current.strength === base.strength && current.score < score);
      if (kinds.has("files")) {
        const files = store.filesWithSha(chunk.sha256).filter((file) => !prefix || file.path === prefix || file.path.startsWith(`${prefix}/`));
        if (files.length) {
          const [first, ...rest] = files;
          const key = `file:${chunk.sha256}`;
          const score = entry.score * recencyFactor(now - first!.mtimeMs);
          if (better(best.get(key)?.hit, score)) {
            best.set(key, {
              hit: { source: "file", path: first!.path, ...(Number.isFinite(first!.mtimeMs) ? { modifiedAt: new Date(first!.mtimeMs).toISOString() } : {}), ...(rest.length ? { duplicates: rest.map((file) => file.path) } : {}), ...base, score, indexedAt: first!.indexedAt, fresh: true },
              rows: files,
            });
          }
        }
      }
      if (kinds.has("chats") && !prefix) {
        for (const message of store.chatMessagesWithSha(chunk.sha256)) {
          const exclude = options.excludeChat;
          if (exclude?.id === message.conversationId && (!exclude.from || message.createdAt >= exclude.from)) continue;
          if (!await verifiedMessage(message.conversationId, message.messageId, chunk.sha256, message.identity)) continue;
          const key = `chat:${message.conversationId}:${message.messageId}`;
          const created = Date.parse(message.createdAt);
          const score = entry.score * recencyFactor(Number.isFinite(created) ? now - created : Number.POSITIVE_INFINITY);
          if (better(best.get(key)?.hit, score)) {
            best.set(key, {
              identity: message.identity,
              hit: { source: "chat", conversationId: message.conversationId, messageId: message.messageId, title: message.title, role: message.role, createdAt: message.createdAt, ...base, score, indexedAt: null, fresh: true },
            });
          }
        }
      }
      if (best.size >= limit * 3) break;
    }
    // Read current folder ownership and rules after ranking, which can await a cold helper.
    const policy = kinds.has("files") ? await indexFilePolicy(connectedFolderRoot).catch(() => null) : null;
    for (const [key, item] of best) {
      if (item.hit.source === "file" && item.rows) {
        // Every path holding these bytes is checked: the hit names a fresh
        // one when there is one, and lists only the fresh others.
        const fresh: IndexedFileRow[] = [];
        let eligible: IndexedFileRow | undefined;
        for (const row of item.rows.slice(0, maxCheckedDuplicates)) {
          const info = await policy?.fileInfo(row.path, options.signal);
          if (!info) { options.onStale?.(row.path); continue; }
          eligible ??= row;
          if (info.identity === row.identity) fresh.push(row);
          else options.onStale?.(row.path);
        }
        if (!eligible) { best.delete(key); continue; }
        const shown = fresh[0] ?? eligible;
        const others = fresh.slice(1).map((row) => row.path);
        item.hit = {
          ...item.hit,
          path: shown.path,
          ...(Number.isFinite(shown.mtimeMs) ? { modifiedAt: new Date(shown.mtimeMs).toISOString() } : {}),
          indexedAt: shown.indexedAt,
          fresh: fresh.length > 0,
        } as RecallFileHit;
        if (others.length) (item.hit as RecallFileHit).duplicates = others; else delete (item.hit as RecallFileHit).duplicates;
      } else if (item.hit.source === "chat" && !await verifiedMessage(item.hit.conversationId, item.hit.messageId, item.hit.sha256, item.identity)) {
        best.delete(key);
      }
    }
    // Strong hits first; weak ones found by meaning alone are few (hit-order.ts).
    const ranked = orderRecallHits([...best.values()].map((item) => ({ ...item, score: item.hit.score, strength: item.hit.strength, reasons: item.hit.reasons })), limit);
    coverage.staleHits = ranked.filter(item => !item.hit.fresh).length;
    return { query, ...(similarTo ? { similarTo } : {}), hits: ranked.map((item) => ({ ...item.hit, score: round(item.hit.score) })), coverage };
  } catch (error) {
    if (isIndexReadFailure(error)) return unavailable();
    throw error;
  } finally {
    store.close();
  }
}

/** The index's status without a query: the same coverage a ranked search reports. */
export function readConnectedFolderIndexCoverage(connectedFolderRoot: string, embedder: ConnectedFolderIndexEmbedder, running: boolean): RecallCoverage {
  const store = ConnectedFolderIndexStore.openReadOnly(connectedFolderRoot);
  if (!store) return unavailableCoverage(connectedFolderRoot, embedder, running);
  try { return readCoverage(store, embedder, running); } catch (error) {
    if (isIndexReadFailure(error)) return unavailableCoverage(connectedFolderRoot, embedder, running);
    throw error;
  } finally { store.close(); }
}

/**
 * Counts over every chunk cost tens of milliseconds on a large index and
 * change only when the index does, so they are kept per index file until its
 * change token moves.
 */
const memo = new Map<string, { token: string; value: unknown }>();
export function clearRecallMemo(): void { memo.clear(); }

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

function vectorCounts(store: ConnectedFolderIndexStore, embedder: string, available: boolean): { embedded: number; embeddable: number; vectors: number; partlyIndexed: number; partlyEmbedded: number; stoppedTheApp: number; pdfsNotRead: Partial<Record<PdfNotReadReason, number>> } {
  return memoized(store, `counts\0${embedder}\0${available}`, () => ({
    embedded: available ? store.countEmbedded(embedder) : 0,
    embeddable: store.countEmbeddableChunks(),
    vectors: available ? store.countVectors(embedder) : 0,
    partlyIndexed: store.countPartlyIndexed(),
    partlyEmbedded: store.countPartlyEmbedded(),
    stoppedTheApp: store.countStoppedTheApp(),
    pdfsNotRead: store.countPdfsNotRead(),
  }));
}

function unavailableCoverage(root: string, embedder: ConnectedFolderIndexEmbedder, running: boolean): RecallCoverage {
  const coverage = emptyCoverage(embedder, running);
  if (existsSync(connectedFolderIndexFile(root))) coverage.indexUnreadable = true;
  return coverage;
}

function emptyCoverage(embedder: ConnectedFolderIndexEmbedder, running: boolean): RecallCoverage {
  const reason = embedderUnavailableReason(embedder);
  return {
    state: "not-indexed", complete: false, files: null, chatMessages: null, chunks: null,
    embedder: reason ? "none" : embedder.id, ranking: "lexical",
    ...(reason ? { lexicalOnlyReason: "embedder-unavailable" as const, embedderUnavailableReason: reason, ...requirementOf(embedder, reason) } : { lexicalOnlyReason: "not-embedded-yet" as const }),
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
  const { embedded, embeddable, vectors, partlyIndexed, partlyEmbedded, stoppedTheApp, pdfsNotRead } = vectorCounts(store, embedder.id, available);
  let walk: RecallCoverage["walk"] = null;
  try { walk = JSON.parse(store.getMeta("walk") ?? "null") as RecallCoverage["walk"]; } catch { walk = null; }
  const chatsComplete = store.getMeta("chatsComplete") === "true";
  const wordsComplete = Boolean(walk?.complete) && files.pending === 0 && chatsComplete;
  const vectorState: NonNullable<RecallCoverage["vectors"]> = !available || embeddable === 0 ? "none" : vectors >= embeddable ? "complete" : "partial";
  const complete = wordsComplete && vectorState === "complete";
  return {
    state: complete ? "complete" : wordsComplete && vectorState === "none" ? "words-only" : "partial",
    complete,
    wordsComplete,
    chatsComplete,
    vectors: vectorState,
    files,
    chatMessages: store.countChatMessages(),
    // Keep the finished-attempt count for existing JSON readers.
    chunks: { total, embedded, embeddable, ...(available ? { withVector: vectors, withoutVector: Math.max(0, embedded - vectors) } : {}) },
    partlyIndexed,
    partlyEmbedded,
    stoppedTheApp,
    ...(Object.keys(pdfsNotRead).length ? { pdfsNotRead } : {}),
    embedder: available ? embedder.id : "none",
    // What a query would do now: the same rule `recallConnectedFolder` follows.
    ...(available && vectors > 0
      ? { ranking: "hybrid" as const }
      : reason
        ? { ranking: "lexical" as const, lexicalOnlyReason: "embedder-unavailable" as const, embedderUnavailableReason: reason, ...requirementOf(embedder, reason) }
        : { ranking: "lexical" as const, lexicalOnlyReason: embedded < embeddable ? "not-embedded-yet" as const : "no-usable-vectors" as const }),
    lastSyncAt,
    running,
    walk,
    staleHits: 0,
  };
}

/** The least weight a candidate's rank keeps however weak its evidence. */
const evidenceFloor = 0.1;
/**
 * A semantic candidate's weight grows from `semanticNoiseZ` standard
 * deviations above the query's unrelated baseline to full at `semanticFullZ`;
 * at `semanticStrongZ` it is a strong match. Measured with the reference texts
 * on the relevance sets: the best relevant document sits at 2.0 to 12 (84% at
 * 3.5 or more), the best match of a query with no answer at 1.2 to 3.4.
 */
const semanticNoiseZ = 1;
const semanticFullZ = 4.5;
const semanticStrongZ = 3.5;
/**
 * A lexical match on at least this share of the query's ranking words is
 * strong when it holds a telling word: a rare one, a word of three characters
 * or more (any length outside plain letters and digits, such as 量子) found in
 * at most `rareWordShare` of the folder's chunks, and at least in
 * `rareWordMinimum`; or every ranking word of that length as whole words close
 * together (`holdsEveryWord`), however common, so
 * "lease" in a folder of leases is strong on each lease. So "a", "ok", or
 * "N/A" matched in a large folder is weak, and so is a chunk holding only
 * half of a query's ordinary words.
 */
const strongWordShare = 0.5;
const rareWordShare = 0.02;
const rareWordMinimum = 3;
/** A word long enough to tell anything: three characters, or any length outside plain letters and digits. */
function tellingLength(term: string): boolean {
  return !/^[a-z0-9]+$/.test(term) || term.length >= 3;
}
/** The unrelated baseline when the embedder has no reference texts. */
const priorMean = 0.5;
const priorDeviation = 0.05;
const minimumDeviation = 0.02;
/** Lexical candidates whose share of the query's words is checked (the rest keep `evidenceFloor`). */
const coverageChecked = 60;

/** `evidenceFloor` at none, 1 at full: how strong one candidate's evidence is, from 0 to 1. */
function evidenceWeight(strength: number): number {
  return evidenceFloor + (1 - evidenceFloor) * Math.max(0, Math.min(1, strength));
}

/**
 * Where unrelated text sits for this query: the mean and spread of its
 * cosines to the embedder's reference texts (embedder-calibration.ts). It
 * depends on the query alone, so a hit's distance from it means the same in
 * every folder. Without reference vectors (an embedder that has none) a fixed
 * prior stands in: with this model unrelated pairs average 0.50 with a spread
 * of 0.05.
 */
function queryBaseline(query: Float32Array, anchors: readonly Float32Array[]): { mean: number; deviation: number } {
  if (anchors.length < 8) return { mean: priorMean, deviation: priorDeviation };
  const scores = anchors.map((anchor) => { let sum = 0; for (let index = 0; index < query.length; index++) sum += query[index]! * anchor[index]!; return sum; });
  const mean = scores.reduce((sum, score) => sum + score, 0) / scores.length;
  const deviation = Math.sqrt(scores.reduce((sum, score) => sum + (score - mean) ** 2, 0) / scores.length);
  return { mean, deviation: Math.max(minimumDeviation, deviation) };
}

/**
 * For the best lexical candidates, the share of the query's ranking words
 * their text holds, each word weighted by how rare it is in the folder, so a
 * chunk holding the telling words of a query outweighs one holding only its
 * everyday ones. A query word counts when a word of the text starts with its
 * first letters (all of a word of up to four letters; three fifths of a
 * longer one, at least four), or is the query word less its last letter,
 * which folds a one-letter plural or ending ("dogs" onto "dog", "Hunde" onto
 * "Hund") without a language's rules. One-word queries count every match in
 * full; candidates past `coverageChecked` count as none. `telling` says
 * whether the candidate holds a rare query word, or every ranking word of
 * telling length together (see `strongWordShare` and `holdsEveryWord`).
 */
function lexicalShares(store: ConnectedFolderIndexStore, lexical: Array<{ chunkId: number }>, terms: string[], weights: Map<string, number>, rare: ReadonlySet<string>): Array<{ share: number; telling: boolean }> {
  // One word: the index matched it, so every candidate holds it.
  if (terms.length < 2) return lexical.map(() => ({ share: 1, telling: terms.some((term) => rare.has(term) || tellingLength(term)) }));
  const stems = terms.map((term) => {
    const letters = [...term];
    const stem = letters.length <= 4 ? term : letters.slice(0, Math.max(4, Math.ceil(letters.length * 0.6))).join("");
    return { term, stem, shorter: letters.length >= 4 ? letters.slice(0, -1).join("") : null, weight: weights.get(term) ?? 1, rare: rare.has(term), telling: tellingLength(term) };
  });
  const whole = stems.reduce((sum, item) => sum + item.weight, 0) || 1;
  return lexical.map((item, index) => {
    if (index >= coverageChecked) return { share: 0, telling: false };
    const sequence = store.chunk(item.chunkId)?.text.toLocaleLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];
    const words = new Set(sequence);
    const found = stems.filter(({ stem, shorter }) => {
      if (shorter !== null && words.has(shorter)) return true;
      for (const word of words) if (word.startsWith(stem)) return true;
      return false;
    });
    return { share: found.reduce((sum, item) => sum + item.weight, 0) / whole, telling: found.some((item) => item.rare) || holdsEveryWord(sequence, stems) };
  });
}

/**
 * Whether a chunk's words hold every telling query word as a whole word (give
 * or take one final letter: "lease", "leases"), together: within a run no
 * longer than the query's words and three more. The first letters alone would
 * let "selected" stand for "select", and words far apart in a long note
 * ("select" in one sentence, "users" in another) are not the query.
 */
function holdsEveryWord(sequence: readonly string[], stems: ReadonlyArray<{ term: string; shorter: string | null; telling: boolean }>): boolean {
  const telling = stems.filter((item) => item.telling);
  if (!telling.length) return false;
  const matches = (word: string, item: { term: string; shorter: string | null }) =>
    word === item.term || word === item.shorter || (word.length === item.term.length + 1 && word.startsWith(item.term));
  if (telling.length === 1) return sequence.some((word) => matches(word, telling[0]!));
  const span = stems.length + 3;
  for (let start = 0; start < sequence.length; start++) {
    if (!telling.some((item) => matches(sequence[start]!, item))) continue;
    const window = sequence.slice(start, start + span);
    if (telling.every((item) => window.some((word) => matches(word, item)))) return true;
  }
  return false;
}

function requirementOf(embedder: ConnectedFolderIndexEmbedder, reason: EmbedderUnavailableReason): { embedderRequirement?: string } {
  const requirement = reason === "system-too-old" ? embedder.requirement?.() : null;
  return requirement ? { embedderRequirement: requirement } : {};
}

function ftsTerm(term: string): string {
  return `"${term.replace(/"/g, "\"\"")}"`;
}

/**
 * The query's words without the ones too common in this folder to rank by
 * (see `commonWordShare`; all of them when every word is common), and each
 * word's weight: how rare it is among the folder's chunks (an inverse
 * document frequency, the count capped at the threshold). Each count stops at
 * the threshold, is kept until the index changes, and the event loop is given
 * back between words. `rare` holds the words rare enough for a word match to
 * be strong (see `strongWordShare`), one-word queries included.
 */
async function rankingWords(store: ConnectedFolderIndexStore, terms: string[], signal?: AbortSignal): Promise<{ terms: string[]; weights: Map<string, number>; rare: Set<string> }> {
  const weights = new Map<string, number>();
  const rare = new Set<string>();
  const total = memoized(store, "chunkCount", () => store.countChunks());
  const threshold = Math.max(commonWordMinimum, Math.ceil(total * commonWordShare));
  const rareLimit = Math.max(rareWordMinimum, Math.ceil(total * rareWordShare));
  const kept: string[] = [];
  for (const term of terms) {
    const count = memoized(store, `df\0${term}`, () => store.countMatches(ftsTerm(term), threshold));
    // How telling the word is in this folder: rarer words weigh more.
    weights.set(term, Math.log((total + 1) / (count + 0.5)));
    if (total < commonWordMinimumChunks || count < threshold) kept.push(term);
    if (count <= rareLimit && tellingLength(term)) rare.add(term);
    await new Promise((resolve) => setImmediate(resolve));
    aborted(signal);
  }
  // One word ranks by itself: no weights, and it is never left out.
  if (terms.length < 2) return { terms, weights: new Map(), rare };
  return { terms: kept.length ? kept : terms, weights, rare };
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

function round3(value: number): number {
  return Math.round(value * 1e3) / 1e3;
}

function round(value: number): number {
  return Math.round(value * 1e6) / 1e6;
}

function aborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw Object.assign(new Error("Search cancelled."), { name: "AbortError" });
}

export { indexedFileStatuses };
