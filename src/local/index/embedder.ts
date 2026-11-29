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
 * wrongly is refused (on the GPU, it is tried once more on the CPU), and the
 * index ranks by words only and says why, rather than storing vectors that
 * are silently wrong.
 *
 * `none` is used when embedding is turned off (`AMPLEFILE_INDEX_EMBEDDER=none`,
 * which the test runner sets): search then ranks by words only and says so.
 *
 * Vectors are L2-normalized here, so cosine similarity is a dot product.
 */

import { existsSync, statSync } from "node:fs";
import { availableParallelism, totalmem } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import indexEmbeddingModel from "../../shared/index-embedding-model.json" with { type: "json" };
import { embedderReferenceTexts } from "./embedder-calibration.js";
import { embedderSelfTest, embedderSelfTestMinimumCosine } from "./embedder-self-test.js";
import { llamaEmbedderId, type EmbedderUnavailableReason } from "./embedder-words.js";
import { checkedFacts, errorFacts, failureText } from "./failure-facts.js";
import { indexRuntimeSupport, type IndexRuntimeSupport } from "./index-runtime.js";
import { indexWorkerEntry, nodeIndexWorkerLauncher, type IndexWorkerLauncher, type IndexWorkerProcess } from "./index-worker-process.js";

export { describeEmbedder, describeEmbedderUnavailable, embedderNotReadyWords, llamaEmbedderId, type EmbedderUnavailableReason } from "./embedder-words.js";

export interface EmbedderInput {
  text: string;
}

export interface EmbeddedVector {
  vector: Float32Array;
}

/**
 * A text with no answer this time, which says nothing about the text itself
 * except for `ended-worker`:
 * - `ended-worker`: the worker ended, hung, or threw on this text alone;
 * - `not-attempted`: the call stopped before this text (the worker was
 *   paused for background work, or failed);
 * - `not-ready`: a query's embedding took longer than a search may wait.
 */
export interface EmbedMiss {
  miss: "ended-worker" | "not-attempted" | "not-ready";
}

/** A vector; `null` only when the worker said the text has none (an empty text); or a miss. */
export type EmbedResult = EmbeddedVector | null | EmbedMiss;

export function isEmbedMiss(result: EmbedResult | undefined): result is EmbedMiss {
  return Boolean(result && "miss" in result);
}

export function embeddedVector(result: EmbedResult | undefined): Float32Array | null {
  return result && "vector" in result ? result.vector : null;
}

/** The host's words for a worker that could not load, by its reason. */
const unavailableMessages: Record<string, string> = {
  "model-missing": "The model file is missing.",
  "model-damaged": "The model file does not match its pinned checksum.",
  "no-runtime": "The embedding runtime could not load.",
  "load-failed": "The model could not be loaded.",
};

export interface ConnectedFolderIndexEmbedder {
  /** Stable id; vectors are stored under it, so a new id re-embeds lazily. */
  readonly id: string;
  /** Vector length, or 0 for `none`. */
  readonly dimension: number;
  /** False while the embedder cannot be used; callers then rank lexically. */
  available(): boolean;
  /** Why `available()` is false, or null while it is true. */
  unavailableReason?(): EmbedderUnavailableReason | null;
  /** For `system-too-old`: the system the runtime needs, in words ("macOS 14.0 or later"). */
  requirement?(): string | null;
  /** False while indexing work is paused (queries may still be served). */
  acceptsBackgroundWork?(): boolean;
  /** When paused indexing work may go on, or null. */
  backgroundResumesAt?(): number | null;
  /** The last failure the worker reported, bounded and with no file content, for diagnostics. */
  lastFailure?(): string | null;
  /** Whether the worker now runs on the GPU or the CPU, or null when none is running. */
  mode?(): "gpu" | "cpu" | null;
  /**
   * Vectors of the reference texts (embedder-calibration.ts) a query's
   * cosines are read against; null until the embedder has made them.
   */
  calibration?(): Float32Array[] | null;
  /** `priority: "query"` goes ahead of indexing work and has a short time budget. */
  embed(inputs: EmbedderInput[], signal?: AbortSignal, options?: { priority?: EmbedPriority }): Promise<EmbedResult[]>;
  close(): Promise<void>;
}

/** `query` requests (a person waiting on a search) go ahead of `background` indexing requests. */
export type EmbedPriority = "query" | "background";

export const noEmbedder: ConnectedFolderIndexEmbedder = Object.freeze({
  id: "none",
  dimension: 0,
  available: () => false,
  unavailableReason: () => "turned-off" as const,
  embed: async (inputs: EmbedderInput[]) => inputs.map((): EmbedResult => ({ miss: "not-attempted" })),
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

/** Memory below which the GPU is not used: the worker holds 1.15–1.5 GB with it, about 0.9 GB without. */
export const gpuMinimumMemoryBytes = 16 * 1024 ** 3;

/**
 * GPU or CPU for this computer: the GPU (about three times faster) only with
 * 16 GB of memory or more and, when the caller can tell, not on battery.
 */
export function defaultUseGpu(options: { memoryBytes?: number; onBattery?: boolean } = {}): boolean {
  return (options.memoryBytes ?? totalmem()) >= gpuMinimumMemoryBytes && options.onBattery !== true;
}

export interface LlamaIndexEmbedderOptions {
  modelPath?: string;
  /** How to start the worker: Electron's utility process in the app, a Node child otherwise. */
  launcher?: IndexWorkerLauncher;
  /** The worker entry; a test may run a fake worker speaking the same messages. */
  entry?: string;
  threads?: number;
  /** Whether to offload to the GPU, asked at each worker start; default `defaultUseGpu()`. */
  gpu?: boolean | (() => boolean);
  /** End the worker (and unload the model) after this long without a request. */
  idleMs?: number;
  /** From start to a passed self-test: the first load of a new install compiles GPU shaders. */
  startTimeoutMs?: number;
  /** One indexing request's deadline once the worker is ready. */
  requestTimeoutMs?: number;
  /** How long a query may wait for its vector: once the worker is up, and while it starts. */
  queryBudgetMs?: number;
  queryStartBudgetMs?: number;
  /** Pause after a failure; it doubles with each failure in a row, up to `maxBackoffMs`. */
  backoffMs?: number;
  maxBackoffMs?: number;
  /** Slow retries of a runtime that would not run or failed its self-test: an hour, six, then a day. */
  slowRetryMs?: readonly number[];
  /** How long a stopped worker has to exit before it is killed outright. */
  exitWaitMs?: number;
  /** Test seams: the system support check, the checksum to ask for, and the self-test texts and vectors. */
  runtimeSupport?: IndexRuntimeSupport;
  sha256?: string;
  selfTest?: ReadonlyArray<{ text: string; vector: readonly number[] }>;
  /** The reference texts to embed once per run (embedder-calibration.ts); a test may give none. */
  calibrationTexts?: readonly string[];
}

/** Texts per request: a query waits for at most one such request of indexing work. */
const maxRequestTexts = 4;
/** Characters per text sent to the worker; past the model's 512 tokens the worker cuts anyway. */
const maxTextCharacters = 8_000;
/**
 * Texts in one call that ended the worker on their own before the rest of the
 * call is left for later: the caller then offers other text first.
 */
const maxPoisonedPerCall = 3;
/** Load failures in a row before llama.cpp is taken as unable to run here, for a while. */
const maxLoadFailures = 3;
/** The longest failure detail kept. */
const maxDetail = 300;
const selfTestId = "self-test";
const calibrationId = "calibration";

class EmbedderFailure extends Error {
  /**
   * `suspect`: the worker ended, hung, or threw while working on this
   * request after passing its self-test, so the request's texts are suspect.
   * `requeue`: the worker is being started again (on the CPU); the request
   * waits for it rather than failing.
   */
  constructor(message: string, readonly suspect = false, readonly requeue = false) { super(message); }
}

class NotReady extends Error {}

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
  /** This start offloads to the GPU. */
  gpu: boolean;
  resolveReady: () => void;
  rejectReady: (error: Error) => void;
  startTimer: NodeJS.Timeout | null;
  exited: Promise<void>;
  markExited: () => void;
}

/** llama.cpp sentence embeddings in an index worker process. */
export class LlamaIndexEmbedder implements ConnectedFolderIndexEmbedder {
  readonly id = llamaEmbedderId;
  readonly dimension = indexEmbeddingModel.dimension;
  readonly #modelPath: string;
  readonly #launcher: IndexWorkerLauncher;
  readonly #entry: string;
  readonly #threads: number;
  readonly #gpu: () => boolean;
  readonly #idleMs: number;
  readonly #startTimeoutMs: number;
  readonly #requestTimeoutMs: number;
  readonly #queryBudgetMs: number;
  readonly #queryStartBudgetMs: number;
  readonly #backoffMs: number;
  readonly #maxBackoffMs: number;
  readonly #slowRetryMs: readonly number[];
  readonly #exitWaitMs: number;
  readonly #support: IndexRuntimeSupport;
  /** The mode of the last worker that passed its self-test, for status while none runs. */
  #lastMode: "gpu" | "cpu" | null = null;
  readonly #sha256: string;
  readonly #selfTest: ReadonlyArray<{ text: string; vector: readonly number[] }>;
  #worker: RunningWorker | null = null;
  /** Workers told to stop that have not exited yet; no new one starts until they have. */
  readonly #stopping = new Set<RunningWorker>();
  /**
   * A verdict that holds for a while: the runtime would not run, failed its
   * self-test, or the model is damaged. Tried again on the slow schedule.
   */
  #blocked: { reason: "no-runtime" | "self-test-failed" | "model-damaged"; until: number } | null = null;
  #blockedCount = 0;
  #pausedUntil = 0;
  #failures = 0;
  #loadFailures = 0;
  /** Indexing work (not queries) waits until then after texts in a row ended the worker. */
  /** The GPU failed its self-test in this run and the CPU passed: stay on the CPU. */
  #cpuOnly = false;
  /** The next start is the CPU retry after a GPU self-test failure. */
  #cpuRetry = false;
  #lastFailure: string | null = null;
  readonly #calibrationTexts: readonly string[];
  #anchors: Float32Array[] | null = null;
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
    const gpu = options.gpu ?? (() => defaultUseGpu());
    this.#gpu = typeof gpu === "function" ? gpu : () => gpu;
    this.#idleMs = options.idleMs ?? 60_000;
    this.#startTimeoutMs = options.startTimeoutMs ?? 120_000;
    this.#requestTimeoutMs = options.requestTimeoutMs ?? 30_000;
    this.#queryBudgetMs = options.queryBudgetMs ?? 2_000;
    this.#queryStartBudgetMs = options.queryStartBudgetMs ?? 5_000;
    this.#backoffMs = options.backoffMs ?? 5_000;
    this.#maxBackoffMs = options.maxBackoffMs ?? 5 * 60_000;
    this.#slowRetryMs = options.slowRetryMs ?? [60 * 60_000, 6 * 60 * 60_000, 24 * 60 * 60_000];
    this.#exitWaitMs = options.exitWaitMs ?? 2_000;
    this.#support = options.runtimeSupport ?? indexRuntimeSupport();
    this.#sha256 = options.sha256 ?? indexEmbeddingModel.sha256;
    this.#selfTest = options.selfTest ?? embedderSelfTest;
    this.#calibrationTexts = options.calibrationTexts ?? embedderReferenceTexts;
  }

  calibration(): Float32Array[] | null {
    return this.#anchors;
  }

  /** The worker's mode now, or the last one's while none runs (null before any started). */
  mode(): "gpu" | "cpu" | null {
    const worker = this.#worker;
    return worker?.started ? (worker.gpu ? "gpu" : "cpu") : this.#lastMode;
  }

  available(): boolean {
    return this.unavailableReason() === null;
  }

  unavailableReason(): EmbedderUnavailableReason | null {
    if (this.#closed) return "paused";
    if (this.#support.unsupported) return "platform-unsupported";
    if (this.#support.tooOld) return "system-too-old";
    if (this.#blocked && Date.now() < this.#blocked.until) return this.#blocked.reason;
    if (!this.#modelPresent()) return "model-missing";
    if (Date.now() < this.#pausedUntil) return "paused";
    return null;
  }

  requirement(): string | null {
    return this.#support.requirement;
  }

  acceptsBackgroundWork(): boolean {
    return this.available();
  }

  backgroundResumesAt(): number | null {
    const at = Math.max(this.#pausedUntil, this.#blocked?.until ?? 0);
    return at > Date.now() && Number.isFinite(at) ? at : null;
  }

  lastFailure(): string | null {
    return this.#lastFailure;
  }

  /**
   * Embeds the inputs in requests of a few texts each. Each answer must hold
   * one finite vector of the model's dimension, or an explicit none, per
   * text; anything else is a failure of the worker. A text gets `null` only
   * when the worker said it has no vector.
   *
   * Indexing work: when a request ends the worker (a native abort, a crash,
   * a hang, or a throw), its texts are tried one at a time in a new worker,
   * and a text that ends it alone is returned as `ended-worker` (the caller
   * counts it against that text). After a few such texts in one call the
   * rest are `not-attempted`, so the caller can offer other text first.
   * Nothing is paused for it, for this folder or any other: a worker that
   * fails on every text fails its self-test when it starts again, which is a
   * failed start with its own pause.
   *
   * A query never waits long: its budget is a couple of seconds once the
   * worker is up and a little more while it starts; past it, `not-ready`.
   * A query is never retried alone.
   */
  async embed(inputs: EmbedderInput[], signal?: AbortSignal, options: { priority?: EmbedPriority } = {}): Promise<EmbedResult[]> {
    if (!inputs.length) return [];
    const priority = options.priority ?? "background";
    const notAttempted = (count: number): EmbedResult[] => Array.from({ length: count }, () => ({ miss: "not-attempted" }));
    if (!this.available() || (priority === "background" && !this.acceptsBackgroundWork())) return notAttempted(inputs.length);
    if (signal?.aborted) throw abortError();
    const texts = inputs.map((input) => String(input.text ?? "").slice(0, maxTextCharacters));
    const results: EmbedResult[] = [];
    const wrap = (vectors: Array<Float32Array | null>): EmbedResult[] => vectors.map((vector) => vector ? { vector } : null);
    try {
      if (priority === "query") {
        // One budget for the whole call, spent in requests of the usual size.
        const deadline = Date.now() + (this.#worker?.started ? this.#queryBudgetMs : this.#queryStartBudgetMs);
        for (let start = 0; start < texts.length; start += maxRequestTexts) {
          const part = texts.slice(start, start + maxRequestTexts);
          try {
            results.push(...wrap(await this.#enqueue(part, priority, signal, deadline)));
          } catch (error) {
            if (error instanceof NotReady) results.push(...part.map((): EmbedResult => ({ miss: "not-ready" })));
            else if (error instanceof EmbedderFailure && error.suspect) results.push(...part.map((): EmbedResult => ({ miss: "ended-worker" })));
            else throw error;
          }
        }
        return results;
      }
      let poisonedThisCall = 0;
      for (let start = 0; start < texts.length; start += maxRequestTexts) {
        const part = texts.slice(start, start + maxRequestTexts);
        if (!this.acceptsBackgroundWork() || poisonedThisCall >= maxPoisonedPerCall) { results.push(...notAttempted(part.length)); continue; }
        try {
          results.push(...wrap(await this.#enqueue(part, priority, signal)));
        } catch (error) {
          if (!(error instanceof EmbedderFailure) || !error.suspect) throw error;
          // One at a time in a fresh worker, to find the text that ended it.
          for (const text of part) {
            if (!this.acceptsBackgroundWork() || poisonedThisCall >= maxPoisonedPerCall) { results.push(...notAttempted(1)); continue; }
            try {
              results.push(...wrap(await this.#enqueue([text], priority, signal)));
                } catch (single) {
              if (!(single instanceof EmbedderFailure) || !single.suspect) throw single;
              results.push({ miss: "ended-worker" });
              poisonedThisCall++;
            }
          }
        }
      }
      this.#failures = 0;
      return results;
    } catch (error) {
      if ((error as Error).name === "AbortError") throw error;
      // The worker failed: what was answered stands, the rest was not attempted.
      return [...results, ...notAttempted(inputs.length - results.length)];
    } finally {
      this.#armIdle();
    }
  }

  async close(): Promise<void> {
    this.#closed = true;
    const error = new EmbedderFailure("The index worker was closed.");
    for (const request of this.#queue.splice(0)) this.#settle(request, error);
    this.#stopWorker(error);
    await this.#stoppedWorkersGone();
  }

  /**
   * Waits for stopped workers to exit, but never longer than their force-kill
   * time and a second more: an exit event that never comes must not stop
   * embedding (or closing) for the rest of the run.
   */
  async #stoppedWorkersGone(): Promise<void> {
    const waiting = [...this.#stopping];
    if (!waiting.length) return;
    let timer: NodeJS.Timeout | undefined;
    await Promise.race([
      Promise.all(waiting.map((worker) => worker.exited)),
      new Promise<void>((resolve) => { timer = setTimeout(resolve, this.#exitWaitMs + 1_000); timer.unref(); }),
    ]);
    clearTimeout(timer);
    for (const worker of waiting) this.#stopping.delete(worker);
  }

  #note(detail: unknown): void {
    const text = String(detail ?? "").replace(/\s+/gu, " ").trim().slice(0, maxDetail);
    if (!text || text === this.#lastFailure) return;
    this.#lastFailure = text;
    console.warn(`AmpleFile's index worker: ${text}`);
  }

  #modelPresent(): boolean {
    // A cheap check, but `available()` is asked often: once a few seconds is enough.
    const now = Date.now();
    if (now - this.#modelSeen.at > 5_000) this.#modelSeen = { at: now, present: existsSync(this.#modelPath) };
    return this.#modelSeen.present;
  }

  #enqueue(texts: string[], priority: EmbedPriority, signal?: AbortSignal, deadline?: number): Promise<Array<Float32Array | null>> {
    return new Promise((resolve, reject) => {
      const request: QueuedRequest = { texts, priority, resolve, reject, ...(signal ? { signal } : {}) };
      // Leaves the queue (or, once sent, drops its answer when it comes).
      const giveUp = (error: Error) => {
        const at = this.#queue.indexOf(request);
        if (at >= 0) this.#queue.splice(at, 1);
        this.#settle(request, error);
      };
      if (signal) {
        request.onAbort = () => giveUp(abortError());
        signal.addEventListener("abort", request.onAbort, { once: true });
      }
      if (deadline !== undefined) {
        const timer = setTimeout(() => giveUp(new NotReady("Ranking by meaning was not ready in time.")), Math.max(0, deadline - Date.now()));
        timer.unref();
        const { resolve: done, reject: failed } = request;
        request.resolve = (value) => { clearTimeout(timer); done(value); };
        request.reject = (error) => { clearTimeout(timer); failed(error); };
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
    // A worker told to stop must be gone before another starts (each holds about a gigabyte).
    if (!this.#worker && this.#stopping.size) {
      void this.#stoppedWorkersGone().then(() => this.#pump());
      return;
    }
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
      const detail = failureText("The index worker could not start.", errorFacts(error));
      this.#note(detail);
      this.#settle(request, new EmbedderFailure(detail));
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
      if (error instanceof EmbedderFailure && error.requeue) this.#queue.unshift(request);
      else this.#settle(request, error);
      this.#pump();
    });
  }

  #ensureWorker(): RunningWorker {
    if (this.#worker) return this.#worker;
    const gpu = !this.#cpuOnly && !this.#cpuRetry && this.#gpu();
    const process = this.#launcher(this.#entry);
    let resolveReady!: () => void;
    let rejectReady!: (error: Error) => void;
    const ready = new Promise<void>((resolve, reject) => { resolveReady = resolve; rejectReady = reject; });
    ready.catch(() => undefined);
    let markExited!: () => void;
    const exited = new Promise<void>((resolve) => { markExited = resolve; });
    const worker: RunningWorker = { process, ready, started: false, gpu, resolveReady, rejectReady, startTimer: null, exited, markExited };
    this.#worker = worker;
    worker.startTimer = setTimeout(() => {
      if (this.#worker !== worker || worker.started) return;
      this.#loadFailed("The index worker did not start in time.");
    }, this.#startTimeoutMs);
    process.onMessage((message) => this.#onMessage(worker, message));
    process.onExit(() => this.#onExit(worker));
    process.send({ type: "load", modelPath: this.#modelPath, sha256: this.#sha256, threads: this.#threads, gpu, ...(this.#verified ? { verified: this.#verified } : {}) });
    return worker;
  }

  /** A verdict for a while: tried again an hour later, then six, then a day. */
  #block(reason: "no-runtime" | "self-test-failed" | "model-damaged", detail: string): void {
    const wait = this.#slowRetryMs[Math.min(this.#blockedCount, this.#slowRetryMs.length - 1)]!;
    this.#blockedCount++;
    this.#blocked = { reason, until: Date.now() + wait };
    this.#loadFailures = 0;
    this.#note(detail);
    this.#fail(new EmbedderFailure(detail), { pause: false });
  }

  /** A start that failed for a reason that can pass (memory, the GPU, a slow machine); a few in a row block for a while. */
  #loadFailed(detail: string): void {
    if (++this.#loadFailures >= maxLoadFailures) { this.#block("no-runtime", detail); return; }
    this.#note(detail);
    this.#fail(new EmbedderFailure(detail));
  }

  #onMessage(worker: RunningWorker, raw: unknown): void {
    if (this.#worker !== worker || !raw || typeof raw !== "object") return;
    const message = raw as { type?: unknown; id?: unknown; reason?: unknown; vectors?: unknown; verified?: unknown; detail?: unknown };
    if (message.type === "ready" && !worker.started) {
      const verified = message.verified as { size?: unknown; mtimeMs?: unknown } | undefined;
      if (typeof verified?.size === "number" && typeof verified.mtimeMs === "number") this.#verified = { size: verified.size, mtimeMs: verified.mtimeMs };
      // The self-test: fixed texts against stored reference vectors.
      worker.process.send({ type: "embed", id: selfTestId, texts: this.#selfTest.map((item) => item.text) });
      return;
    }
    if (message.type === "unavailable" && !worker.started) {
      // The host's own words, chosen by the reason; only safe facts from the worker (failure-facts.ts).
      // Only a reason of the table's own (never an inherited property), in the host's words.
      const reason = typeof message.reason === "string" && Object.hasOwn(unavailableMessages, message.reason) ? message.reason : null;
      const detail = failureText(reason ? unavailableMessages[reason]! : "The index worker could not load the model.", checkedFacts((message as { facts?: unknown }).facts));
      if (message.reason === "model-missing") {
        // The file may come back (a build in progress); `available()` checks for it.
        this.#modelSeen = { at: 0, present: false };
        this.#note(detail);
        this.#fail(new EmbedderFailure(detail));
      } else if (message.reason === "model-damaged") {
        this.#verified = null;
        this.#block("model-damaged", detail);
      } else if (message.reason === "no-runtime") {
        this.#block("no-runtime", detail);
      } else {
        this.#loadFailed(detail);
      }
      return;
    }
    if ((message.type === "embedded" || message.type === "failed") && message.id === selfTestId && !worker.started) {
      if (message.type === "failed") {
        // A throw is not a wrong answer: it may pass (a GPU allocation, memory).
        this.#loadFailed(failureText("The self-test could not run.", checkedFacts((message as { facts?: unknown }).facts)));
      } else if (this.#selfTestPasses(message.vectors)) {
        if (this.#cpuRetry) {
          this.#cpuRetry = false;
          this.#cpuOnly = true;
          this.#note("The GPU gave wrong results in the self-test; the index embeds on the CPU for this run.");
        }
        // The reference texts, once per run, before anything else is answered.
        if (!this.#anchors && this.#calibrationTexts.length) worker.process.send({ type: "embed", id: calibrationId, texts: [...this.#calibrationTexts] });
        else this.#ready(worker);
      } else if (worker.gpu) {
        // Wrong on the GPU: once more on the CPU before refusing.
        this.#cpuRetry = true;
        this.#note("The GPU gave wrong results in the self-test; trying the CPU.");
        this.#stopWorker(new EmbedderFailure("Starting again on the CPU.", false, true));
        this.#pump();
      } else {
        // Wrong vectors are worse than none: nothing this runtime makes is used, for a while.
        this.#cpuRetry = false;
        this.#block("self-test-failed", "The index worker gave wrong results in its self-test.");
      }
      return;
    }
    if ((message.type === "embedded" || message.type === "failed") && message.id === calibrationId && !worker.started) {
      // Without them a fixed prior stands in (recall.ts); the start still counts.
      const vectors = message.type === "embedded" ? this.#readVectors(message.vectors, this.#calibrationTexts.length) : null;
      if (vectors?.every((vector) => vector !== null)) this.#anchors = vectors as Float32Array[];
      this.#ready(worker);
      return;
    }
    const inFlight = this.#inFlight;
    if (!inFlight || inFlight.worker !== worker || message.id !== inFlight.id) return;
    if (message.type === "failed") {
      // It threw on this request and is still running: the texts are suspect.
      if (inFlight.timer) clearTimeout(inFlight.timer);
      this.#inFlight = null;
      // Never the worker's message: it can quote the text that failed.
      this.#note(failureText("The index worker could not embed a text.", checkedFacts((message as { facts?: unknown }).facts)));
      this.#settle(inFlight.request, new EmbedderFailure("The index worker could not embed a text.", true));
      this.#pump();
      return;
    }
    if (message.type !== "embedded") return;
    const vectors = this.#readVectors(message.vectors, inFlight.request.texts.length);
    if (!vectors) {
      this.#note("The index worker answered with malformed vectors.");
      this.#fail(new EmbedderFailure("The index worker answered with malformed vectors."));
      return;
    }
    if (inFlight.timer) clearTimeout(inFlight.timer);
    this.#inFlight = null;
    this.#settle(inFlight.request, vectors);
    this.#pump();
  }

  #ready(worker: RunningWorker): void {
    worker.started = true;
    this.#lastMode = worker.gpu ? "gpu" : "cpu";
    this.#loadFailures = 0;
    this.#blockedCount = 0;
    if (worker.startTimer) clearTimeout(worker.startTimer);
    worker.resolveReady();
  }

  /**
   * One entry per text: the worker's explicit null (no vector), or a vector
   * of the model's dimension that is finite and not zero, normalized. Anything
   * else (a wrong count or length, a NaN or an infinity, a zero vector) makes
   * the whole answer malformed: null.
   */
  #readVectors(raw: unknown, count: number): Array<Float32Array | null> | null {
    if (!Array.isArray(raw) || raw.length !== count) return null;
    const vectors: Array<Float32Array | null> = [];
    for (const item of raw) {
      if (item === null) { vectors.push(null); continue; }
      if (!Array.isArray(item) && !(item instanceof Float32Array)) return null;
      if (item.length !== this.dimension) return null;
      const vector = normalizeVector(item as ArrayLike<number>);
      if (!vector) return null;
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
    worker.markExited();
    this.#stopping.delete(worker);
    if (this.#worker !== worker) return;
    this.#worker = null;
    if (worker.startTimer) clearTimeout(worker.startTimer);
    if (!worker.started) {
      // It stopped before it could answer anything: the worker's failure, not a text's.
      // (Put back for a moment so the failure path rejects what waits on it.)
      this.#worker = worker;
      this.#loadFailed("The index worker stopped while starting.");
      return;
    }
    const inFlight = this.#inFlight;
    if (inFlight && inFlight.worker === worker) {
      if (inFlight.timer) clearTimeout(inFlight.timer);
      this.#inFlight = null;
      this.#settle(inFlight.request, new EmbedderFailure("The index worker stopped.", true));
    }
    this.#pump();
  }

  #backoff(): number {
    return Math.min(this.#maxBackoffMs, this.#backoffMs * 2 ** Math.max(0, this.#failures - 1));
  }

  /** Ends the worker, pauses before the next start (unless told not to), and fails what was waiting. */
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

  /** Asks the worker to end, then ends it outright if it has not exited shortly after. */
  #stopWorker(error?: Error): void {
    if (this.#idleTimer) { clearTimeout(this.#idleTimer); this.#idleTimer = null; }
    const worker = this.#worker;
    this.#worker = null;
    const inFlight = this.#inFlight;
    if (inFlight) {
      this.#inFlight = null;
      if (inFlight.timer) clearTimeout(inFlight.timer);
      if (error instanceof EmbedderFailure && error.requeue) this.#queue.unshift(inFlight.request);
      else this.#settle(inFlight.request, error ?? new EmbedderFailure("The index worker stopped."));
    }
    if (!worker) return;
    if (worker.startTimer) clearTimeout(worker.startTimer);
    worker.rejectReady(error ?? new EmbedderFailure("The index worker stopped."));
    this.#stopping.add(worker);
    void worker.exited.then(() => this.#stopping.delete(worker));
    // Held until it has exited, so the end is seen and no second worker overlaps it.
    worker.process.setActive?.(true);
    worker.process.kill();
    const force = setTimeout(() => worker.process.kill(true), this.#exitWaitMs);
    force.unref();
    void worker.exited.then(() => clearTimeout(force));
  }
}

/**
 * The embedder the index uses: llama.cpp with the shipped model, or none
 * when `AMPLEFILE_INDEX_EMBEDDER=none` (the test runner sets it).
 * `AMPLEFILE_INDEX_EMBEDDER=cpu` keeps the model off the GPU, and `gpu` keeps
 * it on the GPU whatever the machine.
 */
export function createDefaultConnectedFolderIndexEmbedder(options: LlamaIndexEmbedderOptions = {}): ConnectedFolderIndexEmbedder {
  const setting = process.env.AMPLEFILE_INDEX_EMBEDDER?.trim();
  if (setting === "none") return noEmbedder;
  return new LlamaIndexEmbedder({ ...options, ...(setting === "cpu" ? { gpu: false } : setting === "gpu" ? { gpu: true } : {}) });
}

/** The model file's identity, for diagnostics. */
export function indexModelFileInfo(path: string): { size: number; mtimeMs: number } | null {
  try { const info = statSync(path); return { size: info.size, mtimeMs: info.mtimeMs }; } catch { return null; }
}

function abortError(): Error {
  return Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
}
