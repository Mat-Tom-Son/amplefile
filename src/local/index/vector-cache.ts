/**
 * A Connected Folder's prose vectors held in memory between ranked searches
 * (docs/index-and-recall.md), as flat arrays: one row of 8-bit values and one
 * scale per embedded chunk, with the chunk's id. Reading many thousands of
 * vectors out of SQLite row by row cost about as much as scoring them, and a
 * search of several large folders at once spent most of its time doing that
 * again for every keystroke. The copy is keyed by the index file and a token
 * the store changes whenever its vectors change, so a stale copy is never
 * used, and the cache as a whole is bounded (least recently used first out).
 */

import { ConnectedFolderIndexStore, connectedFolderIndexFile, readEncodedVector } from "./store.js";

interface FolderVectors {
  token: string;
  /** Values per vector; rows of any other length are left out. */
  dimension: number;
  count: number;
  chunkIds: Int32Array;
  scales: Float32Array;
  values: Int8Array;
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

/** A shared load owns its handle even after its last caller has stopped waiting. */
export async function drainVectorCache(): Promise<void> {
  await Promise.allSettled(loading.values());
  clearCachedVectors();
}

export function clearCachedVectors(): void {
  cache.clear();
  cachedBytes = 0;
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
export async function cachedVectors(store: ConnectedFolderIndexStore, connectedFolderRoot: string, embedder: string, dimension: number, signal?: AbortSignal, keepWarm?: () => boolean): Promise<FolderVectors> {
  const indexFile = connectedFolderIndexFile(connectedFolderRoot);
  const key = `${indexFile}\0${embedder}`;
  const token = store.vectorsToken();
  const current = cache.get(key);
  if (current?.token === token && current.dimension === dimension) {
    // Most recently used last.
    cache.delete(key); cache.set(key, current);
    return current;
  }
  const loadKey = `${key}\0${token}\0${dimension}`;
  let pending = loading.get(loadKey);
  if (!pending) {
    pending = loadOwn(connectedFolderRoot, embedder, dimension, token).finally(() => loading.delete(loadKey));
    pending.catch(() => undefined);
    loading.set(loadKey, pending);
  }
  const loaded = await waitFor(pending, signal);
  if (keepWarm?.() === false) return loaded;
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

function emptyVectors(token: string, dimension: number): FolderVectors {
  return { token, dimension, count: 0, chunkIds: new Int32Array(0), scales: new Float32Array(0), values: new Int8Array(0), bytes: 0 };
}

/** Loads through a handle opened for the load and closed when it ends, whoever is still waiting. */
async function loadOwn(connectedFolderRoot: string, embedder: string, dimension: number, token: string): Promise<FolderVectors> {
  const own = ConnectedFolderIndexStore.open(connectedFolderRoot, { create: false });
  if (!own) return emptyVectors(token, dimension);
  try {
    return await load(own, embedder, dimension, own.vectorsToken());
  } finally {
    own.close();
  }
}

async function load(store: ConnectedFolderIndexStore, embedder: string, dimension: number, token: string): Promise<FolderVectors> {
  const expected = store.countVectors(embedder);
  // Sized for the count read just now; a vector written meanwhile changes the
  // token, so the next search loads again, and anything past the size is left out.
  const chunkIds = new Int32Array(expected);
  const scales = new Float32Array(expected);
  const values = new Int8Array(expected * dimension);
  let count = 0;
  let sliceStart = performance.now();
  let rows = 0;
  for (const row of store.iterateEncodedVectors(embedder)) {
    if (count >= expected) break;
    const encoded = readEncodedVector(row.encoded);
    if (encoded && encoded.values.length === dimension) {
      chunkIds[count] = row.chunkId;
      scales[count] = encoded.scale;
      values.set(encoded.values, count * dimension);
      count++;
    }
    if (++rows % 1024 === 0 && performance.now() - sliceStart > sliceMs) {
      await yieldTurn();
      sliceStart = performance.now();
    }
  }
  return { token, dimension, count, chunkIds, scales, values, bytes: chunkIds.byteLength + scales.byteLength + values.byteLength };
}

/**
 * Each chunk's score against a float query (a cosine: both are normalized),
 * for chunks at or above `floor`; yields to the event loop every few
 * milliseconds. Returns the mean and spread of every score, so a caller can
 * tell how far a candidate stands out from the folder as a whole.
 */
export async function scanVectors(vectors: FolderVectors, query: Float32Array, floor: number, best: Map<number, number>, signal?: AbortSignal): Promise<{ count: number; mean: number; deviation: number }> {
  if (query.length !== vectors.dimension) return { count: 0, mean: 0, deviation: 0 };
  let total = 0;
  let squares = 0;
  const { values, scales, chunkIds, count, dimension } = vectors;
  let sliceStart = performance.now();
  for (let row = 0; row < count; row++) {
    let sum = 0;
    const base = row * dimension;
    for (let index = 0; index < dimension; index++) sum += query[index]! * values[base + index]!;
    const score = sum * scales[row]!;
    total += score;
    squares += score * score;
    if (score >= floor) {
      const chunkId = chunkIds[row]!;
      if (score > (best.get(chunkId) ?? -1)) best.set(chunkId, score);
    }
    if ((row & 1023) === 1023 && performance.now() - sliceStart > sliceMs) {
      await yieldTurn();
      aborted(signal);
      sliceStart = performance.now();
    }
  }
  const mean = count ? total / count : 0;
  return { count, mean, deviation: count ? Math.sqrt(Math.max(0, squares / count - mean * mean)) : 0 };
}
