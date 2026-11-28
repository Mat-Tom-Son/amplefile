/**
 * Sentence embedders for the index (docs/index-and-recall.md).
 *
 * `mac-natural-language` uses macOS's own sentence embeddings
 * (NaturalLanguage's `NLEmbedding`) through one long-lived
 * `osascript -l JavaScript` child speaking line-delimited JSON on stdin and
 * stdout. It is started on first use, stopped after a minute idle and when
 * the app quits, detects each text's language and falls back to English, and
 * gives no vector for a text it cannot embed. Nothing leaves the computer and
 * no dependency is added.
 *
 * `none` is used when the helper is missing or fails (another system, an
 * error): search then ranks lexically only and says so in its coverage.
 *
 * Vectors are L2-normalized here, so cosine similarity is a dot product.
 */

import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { existsSync } from "node:fs";

export interface EmbedderInput {
  text: string;
  /** Embed in this language (a BCP 47 code such as `en`); omitted, the helper detects it. */
  language?: string;
  /**
   * Inputs of one request sharing a group (the passages of one chunk) share
   * one language detection, made on the group's first text.
   */
  group?: number;
}

export interface EmbeddedVector {
  language: string;
  vector: Float32Array;
}

export interface ConnectedFolderIndexEmbedder {
  /** Stable id; vectors are stored under it, so a new id re-embeds lazily. */
  readonly id: string;
  /** Vector length, or 0 while unknown or for `none`. */
  readonly dimension: number;
  /** False while the embedder cannot be used (another system, or a pause after a failure); callers then rank lexically. */
  available(): boolean;
  /** `priority: "query"` goes ahead of indexing work waiting for the same helper. */
  embed(inputs: EmbedderInput[], signal?: AbortSignal, options?: { priority?: "query" | "background" }): Promise<Array<EmbeddedVector | null>>;
  close(): Promise<void>;
}

export const noEmbedder: ConnectedFolderIndexEmbedder = Object.freeze({
  id: "none",
  dimension: 0,
  available: () => false,
  embed: async (inputs: EmbedderInput[]) => inputs.map(() => null),
  close: async () => undefined,
});

export function normalizeVector(values: ArrayLike<number>): Float32Array | null {
  const vector = Float32Array.from(values);
  let sum = 0;
  for (const value of vector) sum += value * value;
  if (!Number.isFinite(sum) || sum === 0) return null;
  const norm = Math.sqrt(sum);
  for (let index = 0; index < vector.length; index++) vector[index] = vector[index]! / norm;
  return vector;
}

export function dot(left: Float32Array, right: Float32Array): number {
  const length = Math.min(left.length, right.length);
  let sum = 0;
  for (let index = 0; index < length; index++) sum += left[index]! * right[index]!;
  return sum;
}

const helperScript = `
ObjC.import('Foundation'); ObjC.import('NaturalLanguage');
function run() {
  const input = $.NSFileHandle.fileHandleWithStandardInput;
  const output = $.NSFileHandle.fileHandleWithStandardOutput;
  const embeddings = {};
  const embedding = (language) => {
    if (!(language in embeddings)) {
      const value = $.NLEmbedding.sentenceEmbeddingForLanguage(language);
      embeddings[language] = value && !value.isNil() ? value : null;
    }
    return embeddings[language];
  };
  const write = (value) => {
    const text = $.NSString.alloc.initWithUTF8String(JSON.stringify(value) + '\\n');
    output.writeData(text.dataUsingEncoding($.NSUTF8StringEncoding));
  };
  let groups = {};
  const one = (item) => {
    const text = String(item.text || '');
    if (!text.trim()) return null;
    let language = item.language || (item.group !== undefined ? groups[item.group] : null) || null;
    if (!language) {
      try { const found = $.NLLanguageRecognizer.dominantLanguageForString(text); if (found && !found.isNil()) language = found.js; } catch (error) {}
      if (!language || !embedding(language)) language = 'en';
      if (item.group !== undefined) groups[item.group] = language;
    }
    const model = embedding(language);
    if (!model) return null;
    const vector = model.vectorForString(text);
    if (!vector || vector.isNil()) return null;
    return { language: language, vector: ObjC.deepUnwrap(vector) };
  };
  write({ ready: true });
  let buffer = '';
  while (true) {
    const data = input.availableData;
    if (Number(data.length) === 0) break;
    buffer += $.NSString.alloc.initWithDataEncoding(data, $.NSUTF8StringEncoding).js;
    let newline;
    while ((newline = buffer.indexOf('\\n')) >= 0) {
      const line = buffer.slice(0, newline);
      buffer = buffer.slice(newline + 1);
      if (!line.trim()) continue;
      let request;
      try { request = JSON.parse(line); } catch (error) { write({ error: 'unreadable request' }); continue; }
      let vectors;
      groups = {};
      try { vectors = request.items.map(one); } catch (error) { write({ id: request.id, error: String(error) }); continue; }
      write({ id: request.id, vectors: vectors });
    }
  }
}`;

type RawVector = { language: string; vector: Float32Array } | null;

interface QueuedRequest {
  items: EmbedderInput[];
  priority: EmbedPriority;
  resolve: (vectors: RawVector[]) => void;
  reject: (error: Error) => void;
  signal?: AbortSignal;
  onAbort?: () => void;
}

/** `query` requests (a person waiting on a search) go ahead of `background` indexing requests. */
export type EmbedPriority = "query" | "background";

export interface MacNaturalLanguageEmbedderOptions {
  /** Stop the helper after this long without a request. */
  idleMs?: number;
  /** One request's deadline; a helper that misses it is stopped and retried after a pause. */
  requestTimeoutMs?: number;
  /** Test seam: the executable to run. */
  executable?: string;
  /** Pause after the first failure; it doubles with each failure in a row, up to `maxBackoffMs`. */
  backoffMs?: number;
  maxBackoffMs?: number;
}

/** One request to the helper carries at most this many texts and this many bytes of JSON. */
const maxRequestItems = 16;
const maxRequestBytes = 8 * 1024;

/**
 * JSON with every character past ASCII escaped, so the helper (which decodes
 * each chunk it reads from its pipe on its own) never sees half a character.
 */
function asciiJson(value: unknown): string {
  return JSON.stringify(value).replace(/[\u007f-￿]/gu, (character) => `\\u${character.charCodeAt(0).toString(16).padStart(4, "0")}`);
}

class EmbedderFailure extends Error {}

/** macOS sentence embeddings through one long-lived JXA helper. */
export class MacNaturalLanguageEmbedder implements ConnectedFolderIndexEmbedder {
  readonly id = "mac-natural-language";
  #dimension = 0;
  /** While set, the helper failed recently and is not used until this time. */
  #pausedUntil = 0;
  #failures = 0;
  #child: ChildProcessWithoutNullStreams | null = null;
  #ready: Promise<void> | null = null;
  #buffer = "";
  #nextId = 1;
  /** The one request the helper is answering; requests are sent one at a time. */
  #inFlight: { id: number; request: QueuedRequest; timer: NodeJS.Timeout } | null = null;
  readonly #queue: QueuedRequest[] = [];
  #idleTimer: NodeJS.Timeout | null = null;
  readonly #idleMs: number;
  readonly #requestTimeoutMs: number;
  readonly #executable: string;
  readonly #backoffMs: number;
  readonly #maxBackoffMs: number;

  constructor(options: MacNaturalLanguageEmbedderOptions = {}) {
    this.#idleMs = options.idleMs ?? 60_000;
    this.#requestTimeoutMs = options.requestTimeoutMs ?? 30_000;
    this.#executable = options.executable ?? "/usr/bin/osascript";
    this.#backoffMs = options.backoffMs ?? 5_000;
    this.#maxBackoffMs = options.maxBackoffMs ?? 5 * 60_000;
  }

  get dimension(): number { return this.#dimension; }

  /** False on another system, or for a short while after the helper failed; it is then started again. */
  available(): boolean {
    return Date.now() >= this.#pausedUntil && process.platform === "darwin" && existsSync(this.#executable);
  }

  /**
   * Embeds the inputs in requests of bounded size. Each answer must hold one
   * entry per input; anything else is a failure. On a failure every input
   * gets null and `available()` turns false until the pause ends, so a caller
   * can tell "no vector" from "the helper failed" and never stores the latter.
   */
  async embed(inputs: EmbedderInput[], signal?: AbortSignal, options: { priority?: EmbedPriority } = {}): Promise<Array<EmbeddedVector | null>> {
    if (!inputs.length) return [];
    if (!this.available()) return inputs.map(() => null);
    if (signal?.aborted) throw abortError();
    const results: Array<EmbeddedVector | null> = [];
    try {
      for (const items of splitRequests(inputs)) {
        // Enqueued one at a time, so a query can go between two parts of a long batch.
        const raw = await this.#enqueue(items, options.priority ?? "background", signal);
        for (const item of raw) {
          const vector = item ? normalizeVector(item.vector) : null;
          if (vector && !this.#dimension) this.#dimension = vector.length;
          results.push(vector && item ? { language: item.language, vector } : null);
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
    const error = new EmbedderFailure("The embedding helper was closed.");
    for (const request of this.#queue.splice(0)) this.#settle(request, error);
    this.#stop(error);
  }

  #enqueue(items: EmbedderInput[], priority: EmbedPriority, signal?: AbortSignal): Promise<RawVector[]> {
    return new Promise((resolve, reject) => {
      const request: QueuedRequest = { items, priority, resolve, reject, ...(signal ? { signal } : {}) };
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

  #settle(request: QueuedRequest, outcome: Error | RawVector[]): void {
    if (request.signal && request.onAbort) request.signal.removeEventListener("abort", request.onAbort);
    const { resolve, reject } = request;
    request.resolve = () => undefined;
    request.reject = () => undefined;
    if (outcome instanceof Error) reject(outcome); else resolve(outcome);
  }

  #pump(): void {
    if (this.#inFlight || !this.#queue.length) return;
    const index = Math.max(0, this.#queue.findIndex((request) => request.priority === "query"));
    const request = this.#queue.splice(index, 1)[0]!;
    if (!this.available()) { this.#settle(request, new EmbedderFailure("The embedding helper is paused.")); this.#pump(); return; }
    const id = this.#nextId++;
    const timer = setTimeout(() => this.#fail(new EmbedderFailure("The embedding helper did not answer in time.")), this.#requestTimeoutMs);
    this.#inFlight = { id, request, timer };
    this.#start().then(() => {
      if (this.#inFlight?.id !== id || !this.#child) return;
      this.#child.stdin.write(`${asciiJson({ id, items: request.items.map((item) => ({ text: item.text, ...(item.language ? { language: item.language } : {}), ...(item.group !== undefined ? { group: item.group } : {}) })) })}\n`);
    }, (error: Error) => this.#fail(new EmbedderFailure(error.message)));
  }

  #answer(message: { id?: number; vectors?: Array<{ language: string; vector: number[] } | null>; error?: string }): void {
    const inFlight = this.#inFlight;
    if (!inFlight || message.id !== inFlight.id) return;
    if (message.error || !Array.isArray(message.vectors) || message.vectors.length !== inFlight.request.items.length) {
      this.#fail(new EmbedderFailure(message.error ?? "The embedding helper answered with the wrong number of vectors."));
      return;
    }
    clearTimeout(inFlight.timer);
    this.#inFlight = null;
    this.#settle(inFlight.request, message.vectors.map((item) => item && Array.isArray(item.vector) ? { language: String(item.language), vector: Float32Array.from(item.vector) } : null));
    this.#pump();
  }

  /** Stops the helper, pauses before the next start, and fails what was waiting. */
  #fail(error: Error): void {
    this.#failures++;
    this.#pausedUntil = Date.now() + Math.min(this.#maxBackoffMs, this.#backoffMs * 2 ** (this.#failures - 1));
    this.#stop(error);
    for (const request of this.#queue.splice(0)) this.#settle(request, error);
  }

  #start(): Promise<void> {
    if (this.#child && this.#ready) return this.#ready;
    const child = spawn(this.#executable, ["-l", "JavaScript", "-e", helperScript], { stdio: ["pipe", "pipe", "pipe"] });
    this.#child = child;
    this.#buffer = "";
    child.stdout.setEncoding("utf8");
    child.stderr.resume();
    child.stdin.on("error", () => undefined);
    this.#ready = new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("The embedding helper did not start.")), this.#requestTimeoutMs);
      child.stdout.on("data", (chunk: string) => {
        this.#buffer += chunk;
        let newline: number;
        while ((newline = this.#buffer.indexOf("\n")) >= 0) {
          const line = this.#buffer.slice(0, newline);
          this.#buffer = this.#buffer.slice(newline + 1);
          if (!line.trim()) continue;
          let message: { ready?: boolean; id?: number; vectors?: Array<{ language: string; vector: number[] } | null>; error?: string };
          try { message = JSON.parse(line) as typeof message; } catch { continue; }
          if (message.ready) { clearTimeout(timer); resolve(); continue; }
          this.#answer(message);
        }
      });
      const gone = (error: Error) => {
        clearTimeout(timer);
        reject(error);
        if (this.#child !== child) return;
        // A helper that stops while answering is a failure; one stopped while idle is not.
        if (this.#inFlight) this.#fail(new EmbedderFailure(error.message));
        else { this.#child = null; this.#ready = null; }
      };
      child.once("error", gone);
      child.once("exit", () => gone(new Error("The embedding helper stopped.")));
    });
    // A helper that fails to start must not leave an unhandled rejection behind.
    this.#ready.catch(() => undefined);
    return this.#ready;
  }

  #armIdle(): void {
    if (this.#idleTimer) clearTimeout(this.#idleTimer);
    if (!this.#child) return;
    this.#idleTimer = setTimeout(() => { if (!this.#inFlight && !this.#queue.length) this.#stop(); }, this.#idleMs);
    this.#idleTimer.unref();
  }

  #stop(error?: Error): void {
    if (this.#idleTimer) { clearTimeout(this.#idleTimer); this.#idleTimer = null; }
    const inFlight = this.#inFlight;
    this.#inFlight = null;
    if (inFlight) { clearTimeout(inFlight.timer); this.#settle(inFlight.request, error ?? new EmbedderFailure("The embedding helper stopped.")); }
    const child = this.#child;
    this.#child = null;
    this.#ready = null;
    if (child) {
      try { child.stdin.end(); } catch { /* Already closed. */ }
      try { child.kill(); } catch { /* Already gone. */ }
    }
  }
}

/** Splits inputs into helper requests of at most `maxRequestItems` texts and `maxRequestBytes` of escaped JSON. */
function splitRequests(inputs: EmbedderInput[]): EmbedderInput[][] {
  const requests: EmbedderInput[][] = [];
  let current: EmbedderInput[] = [];
  let bytes = 0;
  for (const input of inputs) {
    const size = asciiJson(input).length + 1;
    if (current.length && (current.length >= maxRequestItems || bytes + size > maxRequestBytes)) {
      requests.push(current);
      current = []; bytes = 0;
    }
    current.push(input); bytes += size;
  }
  if (current.length) requests.push(current);
  return requests;
}

/**
 * The embedder this computer can run: macOS sentence embeddings, or none.
 * `AMPLEFILE_INDEX_EMBEDDER=none` chooses none (the test runner sets it).
 */
export function createDefaultConnectedFolderIndexEmbedder(): ConnectedFolderIndexEmbedder {
  if (process.env.AMPLEFILE_INDEX_EMBEDDER?.trim() === "none") return noEmbedder;
  return process.platform === "darwin" ? new MacNaturalLanguageEmbedder() : noEmbedder;
}

function abortError(): Error {
  return Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
}
