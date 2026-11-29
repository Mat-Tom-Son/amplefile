/**
 * Sentence embedders for the index (docs/index-and-recall.md).
 *
 * `LlamaIndexEmbedder` runs IBM's Granite Embedding 107M Multilingual model
 * (Q8_0 GGUF, shipped inside the app) with llama.cpp through
 * `node-llama-cpp`, in an index worker process of its own
 * (index-worker.ts). The host starts the worker on first use and ends it
 * after a minute idle and when the app quits; a crash, an abort, or a hang
 * there never reaches the host.
 *
 * Every worker start is checked before its first answer is used: it embeds
 * fixed texts and compares them with stored reference vectors
 * (embedder-self-test.ts). A runtime that loads the model but computes it
 * wrongly is refused, and the index ranks by words only and says why, rather
 * than storing vectors that are silently wrong.
 *
 * `none` is used when embedding is turned off (`AMPLEFILE_INDEX_EMBEDDER=none`,
 * which the test runner sets): search then ranks by words only and says so.
 *
 * Vectors are L2-normalized here, so cosine similarity is a dot product.
 */

import { existsSync } from "node:fs";
import { availableParallelism } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import indexEmbeddingModel from "../../shared/index-embedding-model.json" with { type: "json" };
import { embedderSelfTest, embedderSelfTestMinimumCosine } from "./embedder-self-test.js";
import { llamaEmbedderId, type EmbedderUnavailableReason } from "./embedder-words.js";
import { indexWorkerEntry, nodeIndexWorkerLauncher, type IndexWorkerLauncher, type IndexWorkerProcess } from "./index-worker-process.js";

export { describeEmbedder, describeEmbedderUnavailable, llamaEmbedderId, type EmbedderUnavailableReason } from "./embedder-words.js";

export interface EmbedderInput {
  text: string;
}

export interface EmbeddedVector {
  vector: Float32Array;
}

export interface ConnectedFolderIndexEmbedder {
  /** Stable id; vectors are stored under it, so a new id re-embeds lazily. */
  readonly id: string;
  /** Vector length, or 0 for `none`. */
  readonly dimension: number;
  /** False while the embedder cannot be used; callers then rank lexically. */
  available(): boolean;
  /** Why `available()` is false, or null while it is true. */
  unavailableReason?(): EmbedderUnavailableReason | null;
  /** `priority: "query"` goes ahead of indexing work waiting for the same worker. */
  embed(inputs: EmbedderInput[], signal?: AbortSignal, options?: { priority?: EmbedPriority }): Promise<Array<EmbeddedVector | null>>;
  close(): Promise<void>;
}

/** `query` requests (a person waiting on a search) go ahead of `background` indexing requests. */
export type EmbedPriority = "query" | "background";

export const noEmbedder: ConnectedFolderIndexEmbedder = Object.freeze({
  id: "none",
  dimension: 0,
  available: () => false,
  unavailableReason: () => "turned-off" as const,
  embed: async (inputs: EmbedderInput[]) => inputs.map(() => null),
  close: async () => undefined,
});

/** An embedder's reason for being unavailable, for embedders that do not say (a test's fake). */
export function embedderUnavailableReason(embedder: ConnectedFolderIndexEmbedder): EmbedderUnavailableReason | null {
  if (embedder.available()) return null;
  return embedder.unavailableReason?.() ?? "paused";
}

export function normalizeVector(values: ArrayLike<number>): Float32Array | null {
  const vector = Float32Array.from(values);
  let sum = 0;
  for (const value of vector) sum += value * value;
  if (!Number.isFinite(sum) || sum === 0) return null;
  const norm = Math.sqrt(sum);
  for (let index = 0; index < vector.length; index++) vector[index] = vector[index]! / norm;
  return vector;
}

export function dot(left: ArrayLike<number>, right: ArrayLike<number>): number {
  const length = Math.min(left.length, right.length);
  let sum = 0;
  for (let index = 0; index < length; index++) sum += left[index]! * right[index]!;
  return sum;
}

export const indexEmbeddingModelInfo = indexEmbeddingModel;

/**
 * Where the model is: `AMPLEFILE_INDEX_MODEL` when set; otherwise the build's
 * cache, `out/index-model/`, in the checkout this module runs from (the
 * development API, unpackaged Electron, tests). The packaged app passes its
 * own path, inside the app's resources.
 */
export function resolveIndexModelPath(): string {
  const fromEnvironment = process.env.AMPLEFILE_INDEX_MODEL?.trim();
  if (fromEnvironment) return fromEnvironment;
  let directory = dirname(fileURLToPath(import.meta.url));
  for (let level = 0; level < 6; level++) {
    const candidate = join(directory, "out", "index-model", indexEmbeddingModel.file);
    if (existsSync(join(directory, "package.json")) && existsSync(candidate)) return candidate;
    directory = dirname(directory);
  }
  return join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "out", "index-model", indexEmbeddingModel.file);
}

/**
 * Threads for embedding: a small share of the computer, never all of it, so
 * indexing never saturates a laptop. One for up to seven cores, two for
 * eight, three for twelve, at most four.
 */
export function defaultIndexThreads(cores = availableParallelism()): number {
  return Math.max(1, Math.min(4, Math.floor(cores / 4)));
}

export interface LlamaIndexEmbedderOptions {
  modelPath?: string;
  /** How to start the worker: Electron's utility process in the app, a Node child otherwise. */
  launcher?: IndexWorkerLauncher;
  /** The worker entry; a test may run a fake worker speaking the same messages. */
  entry?: string;
  threads?: number;
  /** False offloads nothing to the GPU. */
  gpu?: boolean;
  /** End the worker (and unload the model) after this long without a request. */
  idleMs?: number;
  /** From start to a passed self-test: the first load of a new install compiles GPU shaders. */
  startTimeoutMs?: number;
  /** One request's deadline once the worker is ready. */
  requestTimeoutMs?: number;
  /** Pause after a failure; it doubles with each failure in a row, up to `maxBackoffMs`. */
  backoffMs?: number;
  maxBackoffMs?: number;
  /** Test seams: the checksum to ask for, and the self-test texts and vectors. */
  sha256?: string;
  selfTest?: ReadonlyArray<{ text: string; vector: readonly number[] }>;
}

/** Texts per request: a query waits for at most one such request of indexing work. */
const maxRequestTexts = 4;
/** Characters per text sent to the worker; past the model's 512 tokens the worker cuts anyway. */
const maxTextCharacters = 8_000;
/** Texts in a row that ended the worker on their own before a failure is called the worker's, not theirs. */
const maxPoisonedInARow = 3;
/** Load failures in a row before llama.cpp is taken as unable to run here. */
const maxLoadFailures = 3;
const selfTestId = "self-test";

class EmbedderFailure extends Error {
  /**
   * The worker ended, hung, or threw while working on this request after
   * passing its self-test: the request's own texts are suspect.
   */
  constructor(message: string, readonly suspect = false) { super(message); }
}

interface QueuedRequest {
  texts: string[];
  priority: EmbedPriority;
  resolve: (vectors: Array<Float32Array | null>) => void;
  reject: (error: Error) => void;
  signal?: AbortSignal;
  onAbort?: () => void;
}

interface InFlightRequest {
  id: number;
  request: QueuedRequest;
  /** The request's deadline, set once it is sent. */
  timer: NodeJS.Timeout | null;
  /** The worker it was sent to; null while that worker is starting. */
  worker: RunningWorker | null;
}

interface RunningWorker {
  process: IndexWorkerProcess;
  ready: Promise<void>;
  started: boolean;
  resolveReady: () => void;
  rejectReady: (error: Error) => void;
  startTimer: NodeJS.Timeout | null;
}

/** llama.cpp sentence embeddings in an index worker process. */
export class LlamaIndexEmbedder implements ConnectedFolderIndexEmbedder {
  readonly id = llamaEmbedderId;
  readonly dimension = indexEmbeddingModel.dimension;
  readonly #modelPath: string;
  readonly #launcher: IndexWorkerLauncher;
  readonly #entry: string;
  readonly #threads: number;
  readonly #gpu: boolean;
  readonly #idleMs: number;
  readonly #startTimeoutMs: number;
  readonly #requestTimeoutMs: number;
  readonly #backoffMs: number;
  readonly #maxBackoffMs: number;
  readonly #sha256: string;
  readonly #selfTest: ReadonlyArray<{ text: string; vector: readonly number[] }>;
  #worker: RunningWorker | null = null;
  /** Set when embedding cannot work in this run of the app (no model, a damaged one, no runtime, a failed self-test). */
  #permanent: EmbedderUnavailableReason | null = null;
  #pausedUntil = 0;
  #failures = 0;
  #loadFailures = 0;
  #poisonedInARow = 0;
  /** The model file this run already checked against its checksum; later starts skip the hash. */
  #verified: { size: number; mtimeMs: number } | null = null;
  #nextId = 1;
  /** The one request the worker is answering (or waiting to start for); requests are sent one at a time. */
  #inFlight: InFlightRequest | null = null;
  readonly #queue: QueuedRequest[] = [];
  #idleTimer: NodeJS.Timeout | null = null;
  #modelSeen: { at: number; present: boolean } = { at: 0, present: false };
  #closed = false;

  constructor(options: LlamaIndexEmbedderOptions = {}) {
    this.#modelPath = options.modelPath ?? resolveIndexModelPath();
    this.#launcher = options.launcher ?? nodeIndexWorkerLauncher;
    this.#entry = options.entry ?? indexWorkerEntry();
    this.#threads = options.threads ?? defaultIndexThreads();
    this.#gpu = options.gpu ?? true;
    this.#idleMs = options.idleMs ?? 60_000;
    this.#startTimeoutMs = options.startTimeoutMs ?? 120_000;
    this.#requestTimeoutMs = options.requestTimeoutMs ?? 30_000;
    this.#backoffMs = options.backoffMs ?? 5_000;
    this.#maxBackoffMs = options.maxBackoffMs ?? 5 * 60_000;
    this.#sha256 = options.sha256 ?? indexEmbeddingModel.sha256;
    this.#selfTest = options.selfTest ?? embedderSelfTest;
  }

  available(): boolean {
    return this.unavailableReason() === null;
  }

  unavailableReason(): EmbedderUnavailableReason | null {
    if (this.#closed) return "paused";
    if (this.#permanent) return this.#permanent;
    if (!this.#modelPresent()) return "model-missing";
    if (Date.now() < this.#pausedUntil) return "paused";
    return null;
  }

  /**
   * Embeds the inputs in requests of a few texts each. Each answer must hold
   * one vector of the model's dimension, or none, per text; anything else is
   * a failure. On a failure every input gets null and `available()` turns
   * false until the pause ends, so a caller can tell "no vector" from "the
   * worker failed" and never stores the latter.
   *
   * A text that ends the worker on its own (llama.cpp aborts, hangs, or
   * throws on it) gets null and the rest are embedded: when a request ends the
   * worker, its texts are tried one at a time in a new worker. A few such
   * texts in a row are taken as the worker failing, not the texts.
   */
  async embed(inputs: EmbedderInput[], signal?: AbortSignal, options: { priority?: EmbedPriority } = {}): Promise<Array<EmbeddedVector | null>> {
    if (!inputs.length) return [];
    if (!this.available()) return inputs.map(() => null);
    if (signal?.aborted) throw abortError();
    const priority = options.priority ?? "background";
    const texts = inputs.map((input) => String(input.text ?? "").slice(0, maxTextCharacters));
    const results: Array<EmbeddedVector | null> = [];
    const wrap = (vectors: Array<Float32Array | null>) => vectors.map((vector) => vector ? { vector } : null);
    try {
      for (let start = 0; start < texts.length; start += maxRequestTexts) {
        const part = texts.slice(start, start + maxRequestTexts);
        try {
          results.push(...wrap(await this.#enqueue(part, priority, signal)));
          this.#poisonedInARow = 0;
        } catch (error) {
          if (!(error instanceof EmbedderFailure) || !error.suspect) throw error;
          // One at a time in a fresh worker, to find the text that ended it.
          for (const text of part) {
            try {
              results.push(...wrap(await this.#enqueue([text], priority, signal)));
              this.#poisonedInARow = 0;
            } catch (single) {
              if (!(single instanceof EmbedderFailure) || !single.suspect) throw single;
              if (++this.#poisonedInARow >= maxPoisonedInARow) {
                this.#fail(new EmbedderFailure("The index worker kept stopping."));
                throw single;
              }
              results.push(null);
            }
          }
        }
      }
      this.#failures = 0;
      return results;
    } catch (error) {
      if ((error as Error).name === "AbortError") throw error;
      return inputs.map(() => null);
    } finally {
      this.#armIdle();
    }
  }

  async close(): Promise<void> {
    this.#closed = true;
    const error = new EmbedderFailure("The index worker was closed.");
    for (const request of this.#queue.splice(0)) this.#settle(request, error);
    this.#stopWorker(error);
  }

  #modelPresent(): boolean {
    // A cheap check, but `available()` is asked often: once a few seconds is enough.
    const now = Date.now();
    if (now - this.#modelSeen.at > 5_000) this.#modelSeen = { at: now, present: existsSync(this.#modelPath) };
    return this.#modelSeen.present;
  }

  #enqueue(texts: string[], priority: EmbedPriority, signal?: AbortSignal): Promise<Array<Float32Array | null>> {
    return new Promise((resolve, reject) => {
      const request: QueuedRequest = { texts, priority, resolve, reject, ...(signal ? { signal } : {}) };
      if (signal) {
        request.onAbort = () => {
          const at = this.#queue.indexOf(request);
          if (at >= 0) this.#queue.splice(at, 1);
          // A request already sent is still answered, and its answer is dropped.
          this.#settle(request, abortError());
        };
        signal.addEventListener("abort", request.onAbort, { once: true });
      }
      this.#queue.push(request);
      this.#pump();
    });
  }

  #settle(request: QueuedRequest, outcome: Error | Array<Float32Array | null>): void {
    if (request.signal && request.onAbort) request.signal.removeEventListener("abort", request.onAbort);
    const { resolve, reject } = request;
    request.resolve = () => undefined;
    request.reject = () => undefined;
    if (outcome instanceof Error) reject(outcome); else resolve(outcome);
  }

  #pump(): void {
    if (this.#inFlight || !this.#queue.length) return;
    if (this.#idleTimer) { clearTimeout(this.#idleTimer); this.#idleTimer = null; }
    const index = Math.max(0, this.#queue.findIndex((request) => request.priority === "query"));
    const request = this.#queue.splice(index, 1)[0]!;
    if (!this.available()) { this.#settle(request, new EmbedderFailure("The index worker is unavailable.")); this.#pump(); return; }
    const id = this.#nextId++;
    const inFlight: InFlightRequest = { id, request, timer: null, worker: null };
    this.#inFlight = inFlight;
    let worker: RunningWorker;
    try {
      worker = this.#ensureWorker();
    } catch (error) {
      this.#inFlight = null;
      this.#settle(request, error as Error);
      this.#pump();
      return;
    }
    worker.process.setActive?.(true);
    worker.ready.then(() => {
      if (this.#inFlight !== inFlight || this.#worker !== worker) return;
      inFlight.worker = worker;
      inFlight.timer = setTimeout(() => {
        if (this.#inFlight !== inFlight) return;
        // A hang on this request: the worker is ended and the texts are suspect.
        this.#inFlight = null;
        this.#stopWorker();
        this.#settle(request, new EmbedderFailure("The index worker did not answer in time.", true));
        this.#pump();
      }, this.#requestTimeoutMs);
      worker.process.send({ type: "embed", id, texts: request.texts });
    }, (error: Error) => {
      if (this.#inFlight !== inFlight) return;
      this.#inFlight = null;
      this.#settle(request, error);
      this.#pump();
    });
  }

  #ensureWorker(): RunningWorker {
    if (this.#worker) return this.#worker;
    const process = this.#launcher(this.#entry);
    let resolveReady!: () => void;
    let rejectReady!: (error: Error) => void;
    const ready = new Promise<void>((resolve, reject) => { resolveReady = resolve; rejectReady = reject; });
    ready.catch(() => undefined);
    const worker: RunningWorker = { process, ready, started: false, resolveReady, rejectReady, startTimer: null };
    this.#worker = worker;
    worker.startTimer = setTimeout(() => {
      if (this.#worker !== worker || worker.started) return;
      if (++this.#loadFailures >= maxLoadFailures) this.#permanent = "no-runtime";
      this.#fail(new EmbedderFailure("The index worker did not start in time."));
    }, this.#startTimeoutMs);
    process.onMessage((message) => this.#onMessage(worker, message));
    process.onExit(() => this.#onExit(worker));
    process.send({ type: "load", modelPath: this.#modelPath, sha256: this.#sha256, threads: this.#threads, gpu: this.#gpu, ...(this.#verified ? { verified: this.#verified } : {}) });
    return worker;
  }

  #onMessage(worker: RunningWorker, raw: unknown): void {
    if (this.#worker !== worker || !raw || typeof raw !== "object") return;
    const message = raw as { type?: unknown; id?: unknown; reason?: unknown; vectors?: unknown; verified?: unknown };
    if (message.type === "ready" && !worker.started) {
      const verified = message.verified as { size?: unknown; mtimeMs?: unknown } | undefined;
      if (typeof verified?.size === "number" && typeof verified.mtimeMs === "number") this.#verified = { size: verified.size, mtimeMs: verified.mtimeMs };
      // The self-test: fixed texts against stored reference vectors.
      worker.process.send({ type: "embed", id: selfTestId, texts: this.#selfTest.map((item) => item.text) });
      return;
    }
    if (message.type === "unavailable" && !worker.started) {
      const reason = message.reason;
      if (reason === "model-missing" || reason === "model-damaged" || reason === "no-runtime") {
        this.#permanent = reason;
        if (reason === "model-damaged") this.#verified = null;
        this.#fail(new EmbedderFailure(`The index worker cannot embed: ${reason}.`), { pause: false });
      } else {
        // A load that failed (memory, the GPU) may pass; a few in a row mean it will not.
        if (++this.#loadFailures >= maxLoadFailures) this.#permanent = "no-runtime";
        this.#fail(new EmbedderFailure("The index worker could not load the model."));
      }
      return;
    }
    if ((message.type === "embedded" || message.type === "failed") && message.id === selfTestId && !worker.started) {
      if (message.type === "embedded" && this.#selfTestPasses(message.vectors)) {
        worker.started = true;
        this.#loadFailures = 0;
        if (worker.startTimer) clearTimeout(worker.startTimer);
        worker.resolveReady();
      } else {
        // Wrong vectors are worse than none: nothing this runtime makes is used.
        this.#permanent = "self-test-failed";
        this.#fail(new EmbedderFailure("The index worker failed its self-test."), { pause: false });
      }
      return;
    }
    const inFlight = this.#inFlight;
    if (!inFlight || inFlight.worker !== worker || message.id !== inFlight.id) return;
    if (message.type === "failed") {
      // It threw on this request and is still running: the texts are suspect.
      if (inFlight.timer) clearTimeout(inFlight.timer);
      this.#inFlight = null;
      this.#settle(inFlight.request, new EmbedderFailure("The index worker could not embed a text.", true));
      this.#pump();
      return;
    }
    if (message.type !== "embedded") return;
    const vectors = this.#readVectors(message.vectors, inFlight.request.texts.length);
    if (!vectors) {
      this.#fail(new EmbedderFailure("The index worker answered with the wrong vectors."));
      return;
    }
    if (inFlight.timer) clearTimeout(inFlight.timer);
    this.#inFlight = null;
    this.#settle(inFlight.request, vectors);
    this.#pump();
  }

  /** One entry per text, each none or a finite vector of the model's dimension, normalized; null when the answer is malformed. */
  #readVectors(raw: unknown, count: number): Array<Float32Array | null> | null {
    if (!Array.isArray(raw) || raw.length !== count) return null;
    const vectors: Array<Float32Array | null> = [];
    for (const item of raw) {
      if (item === null) { vectors.push(null); continue; }
      if (!Array.isArray(item) && !(item instanceof Float32Array)) return null;
      if (item.length !== this.dimension) return null;
      const vector = normalizeVector(item as ArrayLike<number>);
      if (!vector) { vectors.push(null); continue; }
      vectors.push(vector);
    }
    return vectors;
  }

  #selfTestPasses(raw: unknown): boolean {
    const vectors = this.#readVectors(raw, this.#selfTest.length);
    if (!vectors) return false;
    return this.#selfTest.every((item, index) => {
      const vector = vectors[index];
      const reference = normalizeVector(item.vector);
      return Boolean(vector && reference && dot(vector, reference) > embedderSelfTestMinimumCosine);
    });
  }

  #onExit(worker: RunningWorker): void {
    if (this.#worker !== worker) return;
    this.#worker = null;
    if (worker.startTimer) clearTimeout(worker.startTimer);
    if (!worker.started) {
      // It stopped before it could answer anything: the worker's failure, not a
      // text's. A few in a row mean llama.cpp cannot run here.
      if (++this.#loadFailures >= maxLoadFailures) this.#permanent = "no-runtime";
      this.#failures++;
      this.#pausedUntil = Date.now() + this.#backoff();
      const error = new EmbedderFailure("The index worker stopped while starting.");
      worker.rejectReady(error);
      for (const request of this.#queue.splice(0)) this.#settle(request, error);
      return;
    }
    const inFlight = this.#inFlight;
    if (inFlight && inFlight.worker === worker) {
      if (inFlight.timer) clearTimeout(inFlight.timer);
      this.#inFlight = null;
      this.#settle(inFlight.request, new EmbedderFailure("The index worker stopped.", true));
      this.#pump();
    }
  }

  #backoff(): number {
    return Math.min(this.#maxBackoffMs, this.#backoffMs * 2 ** Math.max(0, this.#failures - 1));
  }

  /** Ends the worker, pauses before the next start (unless the failure is permanent), and fails what was waiting. */
  #fail(error: EmbedderFailure, options: { pause?: boolean } = {}): void {
    if (options.pause !== false) {
      this.#failures++;
      this.#pausedUntil = Date.now() + this.#backoff();
    }
    this.#stopWorker(error);
    for (const request of this.#queue.splice(0)) this.#settle(request, error);
  }

  #armIdle(): void {
    if (this.#idleTimer) clearTimeout(this.#idleTimer);
    this.#idleTimer = null;
    const worker = this.#worker;
    if (!worker) return;
    if (!this.#inFlight && !this.#queue.length) worker.process.setActive?.(false);
    this.#idleTimer = setTimeout(() => {
      this.#idleTimer = null;
      if (!this.#inFlight && !this.#queue.length) this.#stopWorker();
    }, this.#idleMs);
    this.#idleTimer.unref();
  }

  #stopWorker(error?: Error): void {
    if (this.#idleTimer) { clearTimeout(this.#idleTimer); this.#idleTimer = null; }
    const worker = this.#worker;
    this.#worker = null;
    const inFlight = this.#inFlight;
    if (inFlight) {
      this.#inFlight = null;
      if (inFlight.timer) clearTimeout(inFlight.timer);
      this.#settle(inFlight.request, error ?? new EmbedderFailure("The index worker stopped."));
    }
    if (!worker) return;
    if (worker.startTimer) clearTimeout(worker.startTimer);
    worker.rejectReady(error ?? new EmbedderFailure("The index worker stopped."));
    worker.process.kill();
  }
}

/**
 * The embedder the index uses: llama.cpp with the shipped model, or none
 * when `AMPLEFILE_INDEX_EMBEDDER=none` (the test runner sets it).
 * `AMPLEFILE_INDEX_EMBEDDER=cpu` keeps the model off the GPU.
 */
export function createDefaultConnectedFolderIndexEmbedder(options: LlamaIndexEmbedderOptions = {}): ConnectedFolderIndexEmbedder {
  const setting = process.env.AMPLEFILE_INDEX_EMBEDDER?.trim();
  if (setting === "none") return noEmbedder;
  return new LlamaIndexEmbedder({ ...(setting === "cpu" ? { gpu: false } : {}), ...options });
}

function abortError(): Error {
  return Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
}
