/**
 * A Connected Folder's prose vectors held in memory between ranked searches
 * (docs/index-and-recall.md), as flat arrays: one sign-bit row and one scale
 * per passage, with the chunk it belongs to. Reading 240,000 passages out of
 * SQLite row by row cost about as much as scoring them, and a search of six
 * such folders at once spent most of its time doing that again for every
 * keystroke. The copy is keyed by the index file and a token the store
 * changes whenever its vectors change, so a stale copy is never used, and
 * the cache as a whole is bounded (least recently used first out).
 */

import { ConnectedFolderIndexStore, connectedFolderIndexFile, signCosineCorrection, signLookupTable } from "./store.js";

interface LanguageVectors {
  /** Bytes of sign bits per passage. */
  groups: number;
  count: number;
  chunkIds: Int32Array;
  scales: Float32Array;
  bits: Uint8Array;
}

interface FolderVectors {
  token: string;
  byLanguage: Map<string, LanguageVectors>;
  bytes: number;
}

/** The most memory every folder's copy may take together. */
export const maxVectorCacheBytes = 160 * 1024 * 1024;
/** The longest a load or a scan runs before yielding to the event loop. */
const sliceMs = 12;

const cache = new Map<string, FolderVectors>();
const loading = new Map<string, Promise<FolderVectors>>();
let cachedBytes = 0;

function yieldTurn(): Promise<void> {
  return new Promise((resolve) => setImmediate(resolve));
}

function aborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw Object.assign(new Error("Search cancelled."), { name: "AbortError" });
}

/** Drops every copy taken from this index file (its folder was forgotten). */
export function forgetCachedVectors(indexFile: string): void {
  for (const [key, value] of cache) {
    if (key.startsWith(`${indexFile}\0`)) { cachedBytes -= value.bytes; cache.delete(key); }
  }
}

/**
 * The folder's vectors for one embedder, from memory when the copy is
 * current. Callers asking at once share one load, which reads through a
 * handle of its own and belongs to no caller: a caller's signal stops only
 * that caller's wait, never the load another caller is waiting on.
 */
export async function cachedVectors(store: ConnectedFolderIndexStore, connectedFolderRoot: string, embedder: string, signal?: AbortSignal): Promise<FolderVectors> {
  const indexFile = connectedFolderIndexFile(connectedFolderRoot);
  const key = `${indexFile}\0${embedder}`;
  const token = store.vectorsToken();
  const current = cache.get(key);
  if (current?.token === token) {
    // Most recently used last.
    cache.delete(key); cache.set(key, current);
    return current;
  }
  const loadKey = `${key}\0${token}`;
  let pending = loading.get(loadKey);
  if (!pending) {
    pending = loadOwn(connectedFolderRoot, embedder, token).finally(() => loading.delete(loadKey));
    pending.catch(() => undefined);
    loading.set(loadKey, pending);
  }
  const loaded = await waitFor(pending, signal);
  if (cache.get(key) !== loaded) {
    const previous = cache.get(key);
    if (previous) { cachedBytes -= previous.bytes; cache.delete(key); }
    if (loaded.bytes <= maxVectorCacheBytes) {
      cache.set(key, loaded);
      cachedBytes += loaded.bytes;
      for (const [oldKey, value] of cache) {
        if (cachedBytes <= maxVectorCacheBytes) break;
        cache.delete(oldKey); cachedBytes -= value.bytes;
      }
    }
  }
  return loaded;
}

/** Waits for a shared load, giving up (for this caller alone) when its signal aborts. */
function waitFor<T>(pending: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return pending;
  aborted(signal);
  return new Promise<T>((resolve, reject) => {
    const onAbort = () => reject(Object.assign(new Error("Search cancelled."), { name: "AbortError" }));
    signal.addEventListener("abort", onAbort, { once: true });
    pending.then(
      (value) => { signal.removeEventListener("abort", onAbort); resolve(value); },
      (error: unknown) => { signal.removeEventListener("abort", onAbort); reject(error); },
    );
  });
}

/** Loads through a handle opened for the load and closed when it ends, whoever is still waiting. */
async function loadOwn(connectedFolderRoot: string, embedder: string, token: string): Promise<FolderVectors> {
  const own = ConnectedFolderIndexStore.open(connectedFolderRoot, { create: false });
  if (!own) return { token, byLanguage: new Map(), bytes: 0 };
  try {
    return await load(own, embedder, own.vectorsToken());
  } finally {
    own.close();
  }
}

async function load(store: ConnectedFolderIndexStore, embedder: string, token: string, signal?: AbortSignal): Promise<FolderVectors> {
  const counts = store.passageCounts(embedder);
  const byLanguage = new Map<string, LanguageVectors & { at: number }>();
  let sliceStart = performance.now();
  let rows = 0;
  for (const row of store.iterateAllEncodedVectors(embedder)) {
    let target = byLanguage.get(row.language);
    const size = row.encoded.byteLength / Math.max(1, row.passages);
    const groups = size - 6;
    if (!target) {
      const count = counts.get(row.language) ?? 0;
      target = { groups, count, at: 0, chunkIds: new Int32Array(count), scales: new Float32Array(count), bits: new Uint8Array(count * groups) };
      byLanguage.set(row.language, target);
    }
    if (groups !== target.groups) continue;
    const view = new DataView(row.encoded.buffer, row.encoded.byteOffset, row.encoded.byteLength);
    for (let part = 0; part < row.passages && target.at < target.count; part++) {
      const offset = part * size;
      target.chunkIds[target.at] = row.chunkId;
      target.scales[target.at] = view.getFloat32(offset, true);
      target.bits.set(row.encoded.subarray(offset + 6, offset + size), target.at * groups);
      target.at++;
    }
    if (++rows % 1024 === 0 && performance.now() - sliceStart > sliceMs) {
      await yieldTurn();
      aborted(signal);
      sliceStart = performance.now();
    }
  }
  let bytes = 0;
  const result = new Map<string, LanguageVectors>();
  for (const [language, value] of byLanguage) {
    result.set(language, { groups: value.groups, count: value.at, chunkIds: value.chunkIds, scales: value.scales, bits: value.bits });
    bytes += value.chunkIds.byteLength + value.scales.byteLength + value.bits.byteLength;
  }
  return { token, byLanguage: result, bytes };
}

/**
 * Each chunk's best passage score against a float query, for passages at
 * or above `floor`; yields to the event loop every few milliseconds.
 */
export async function scanVectors(vectors: FolderVectors, language: string, query: Float32Array, floor: number, best: Map<number, number>, signal?: AbortSignal): Promise<void> {
  const target = vectors.byLanguage.get(language);
  if (!target) return;
  const table = signLookupTable(query);
  const groups = Math.min(target.groups, Math.ceil(query.length / 8));
  const { bits, scales, chunkIds, count } = target;
  let sliceStart = performance.now();
  for (let passage = 0; passage < count; passage++) {
    let sum = 0;
    const base = passage * target.groups;
    for (let group = 0; group < groups; group++) sum += table[(group << 8) + bits[base + group]!]!;
    const score = sum * scales[passage]! * signCosineCorrection;
    if (score >= floor) {
      const chunkId = chunkIds[passage]!;
      if (score > (best.get(chunkId) ?? -1)) best.set(chunkId, score);
    }
    if ((passage & 4095) === 4095 && performance.now() - sliceStart > sliceMs) {
      await yieldTurn();
      aborted(signal);
      sliceStart = performance.now();
    }
  }
}
