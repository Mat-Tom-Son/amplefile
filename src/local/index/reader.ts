/**
 * The host side of the index reader (docs/index-and-recall.md): starts the
 * reader process (reader-process.ts) on demand, hands it one PDF's bytes at a
 * time, and turns whatever happens into exactly one outcome.
 *
 * - One process, one request at a time. Anything abnormal (the deadline, a
 *   malformed answer, a stop) ends the process; the next request gets a new
 *   one. Nothing is drained, cancelled in place, or shared between requests.
 * - Whether the reader works is learned at its start: it says `ready` once
 *   PDF.js has loaded. A start that fails is never the file's; two in a row
 *   make the reader unavailable until the app is launched again. After a
 *   good start, every failure is the file's.
 * - Only page text, whole numbers, and values from closed lists cross from
 *   the reader, and they are checked here. Every word shown is the host's
 *   (reader-contract.ts).
 *
 * Its whole state: the running process, one deadline timer per request, one
 * idle timer, the count of starts that failed in a row, and the latch.
 */

import { fileURLToPath } from "node:url";

import { nodeIndexWorkerLauncher, type IndexWorkerLauncher, type IndexWorkerProcess } from "./index-worker-process.js";
import { indexReaderBounds, type PdfNotReadReason } from "./reader-contract.js";

export type PdfReadOutcome =
  | { outcome: "read"; pages: string[]; truncated: boolean }
  | { outcome: "not-read"; reason: PdfNotReadReason }
  /** An outside stop: nothing is recorded, and the file is still pending. */
  | { outcome: "stopped" }
  /** The reader would not start: nothing is recorded. */
  | { outcome: "unavailable" };

/** What extraction needs of a PDF reader; tests pass a fake. */
export interface IndexPdfReader {
  /** False once the reader is unavailable until the app is launched again. */
  available(): boolean;
  /** `fresh`: any running reader is ended first, so these bytes are read by a new one. */
  read(bytes: Uint8Array, signal?: AbortSignal, options?: { fresh?: boolean }): Promise<PdfReadOutcome>;
  close(): void;
}

export interface IndexReaderOptions {
  launcher?: IndexWorkerLauncher;
  entry?: string;
  requestMs?: number;
  idleMs?: number;
  heapMb?: number;
}

type Event = { kind: "message"; message: unknown } | { kind: "ended" } | { kind: "deadline" } | { kind: "stopped" };

interface Running {
  process: IndexWorkerProcess;
  ended: boolean;
  /** The one wait on this process now: its start or its request. */
  waiting: ((event: Event) => void) | null;
}

/** The reader entry beside this module: `.ts` in a checkout run through tsx, `.js` when compiled. */
export function indexReaderEntry(): string {
  const extension = import.meta.url.endsWith(".ts") ? "ts" : "js";
  return fileURLToPath(new URL(`./reader-process.${extension}`, import.meta.url));
}

export class IndexReader implements IndexPdfReader {
  readonly #launcher: IndexWorkerLauncher;
  readonly #entry: string;
  readonly #requestMs: number;
  readonly #idleMs: number;
  readonly #heapMb: number;
  #running: Running | null = null;
  #idleTimer: NodeJS.Timeout | null = null;
  #failedStarts = 0;
  #unavailable = false;

  constructor(options: IndexReaderOptions = {}) {
    this.#launcher = options.launcher ?? nodeIndexWorkerLauncher;
    this.#entry = options.entry ?? indexReaderEntry();
    this.#requestMs = options.requestMs ?? indexReaderBounds.requestMs;
    this.#idleMs = options.idleMs ?? indexReaderBounds.idleMs;
    this.#heapMb = options.heapMb ?? indexReaderBounds.heapMb;
  }

  available(): boolean {
    return !this.#unavailable;
  }

  async read(bytes: Uint8Array, signal?: AbortSignal, options: { fresh?: boolean } = {}): Promise<PdfReadOutcome> {
    if (this.#unavailable) return { outcome: "unavailable" };
    if (signal?.aborted) return { outcome: "stopped" };
    this.#clearIdle();
    // A request a caller let go of is ended, never shared with this one; a confirming try gets a new reader.
    if (this.#running && (this.#running.waiting || options.fresh)) this.#end(this.#running);
    const request: { running: Running | null; passed: Event | null } = { running: this.#running, passed: null };
    const fire = (event: Event) => {
      request.passed ??= event;
      if (request.running) deliver(request.running, event);
    };
    const deadline = setTimeout(() => fire({ kind: "deadline" }), this.#requestMs);
    const stop = () => fire({ kind: "stopped" });
    signal?.addEventListener("abort", stop, { once: true });
    try {
      if (!request.running) {
        const started = request.running = this.#launch();
        const event = started ? await next(started, request) : { kind: "ended" as const };
        if (event.kind !== "message" || !shaped(event.message, "ready", [])) {
          if (started) this.#end(started);
          if (event.kind === "stopped") return { outcome: "stopped" };
          if (++this.#failedStarts >= 2) this.#unavailable = true;
          return { outcome: "unavailable" };
        }
        this.#failedStarts = 0;
      }
      const running = request.running!;
      running.process.setActive?.(true);
      // A process that has just gone can refuse the message: that is the process ending, like any other.
      try { running.process.send({ type: "read", bytes }); } catch { this.#end(running); return { outcome: "not-read", reason: "reader-ended" }; }
      const event = await next(running, request);
      const outcome = event.kind === "message" ? answer(event.message) : null;
      if (outcome) {
        this.#idle(running);
        return outcome;
      }
      this.#end(running);
      if (event.kind === "stopped") return { outcome: "stopped" };
      return { outcome: "not-read", reason: event.kind === "deadline" ? "timed-out" : "reader-ended" };
    } finally {
      clearTimeout(deadline);
      signal?.removeEventListener("abort", stop);
    }
  }

  close(): void {
    this.#clearIdle();
    if (this.#running) this.#end(this.#running);
  }

  #launch(): Running | null {
    let process: IndexWorkerProcess;
    try {
      process = this.#launcher(this.#entry, { heapMb: this.#heapMb, serviceName: "AmpleFile Index Reader" });
    } catch {
      return null;
    }
    const running: Running = { process, ended: false, waiting: null };
    // A message nobody waits for is not an answer: the process is ended.
    process.onMessage((message) => { if (!deliver(running, { kind: "message", message })) this.#end(running); });
    process.onExit(() => {
      running.ended = true;
      if (this.#running === running) { this.#running = null; this.#clearIdle(); }
      deliver(running, { kind: "ended" });
    });
    this.#running = running;
    return running;
  }

  /** Ends the process at once; a wait still on it ends as stopped. */
  #end(running: Running): void {
    if (this.#running === running) { this.#running = null; this.#clearIdle(); }
    deliver(running, { kind: "stopped" });
    running.process.kill(true);
  }

  #idle(running: Running): void {
    running.process.setActive?.(false);
    this.#idleTimer = setTimeout(() => this.#end(running), this.#idleMs);
    this.#idleTimer.unref();
  }

  #clearIdle(): void {
    if (this.#idleTimer) clearTimeout(this.#idleTimer);
    this.#idleTimer = null;
  }
}

function deliver(running: Running, event: Event): boolean {
  const waiting = running.waiting;
  running.waiting = null;
  waiting?.(event);
  return waiting !== null;
}

/** The next thing that happens to this process within this request. */
function next(running: Running, request: { passed: Event | null }): Promise<Event> {
  return new Promise((resolve) => {
    if (request.passed) resolve(request.passed);
    else if (running.ended) resolve({ kind: "ended" });
    else running.waiting = resolve;
  });
}

/** True when `message` is a plain object of this type with exactly these other keys. */
function shaped(message: unknown, type: string, keys: readonly string[]): message is Record<string, unknown> {
  if (!message || typeof message !== "object" || Array.isArray(message)) return false;
  const own = Object.keys(message);
  return (message as { type?: unknown }).type === type && own.length === keys.length + 1 && keys.every((key) => own.includes(key));
}

/** The reader's answer checked against its exact shape, the closed lists, and the bounds; null when malformed. */
function answer(message: unknown): PdfReadOutcome | null {
  if (shaped(message, "not-read", ["reason"])) return message.reason === "damaged" || message.reason === "locked" ? { outcome: "not-read", reason: message.reason } : null;
  if (!shaped(message, "read", ["pageCount", "pages", "truncated", "failedPages"])) return null;
  const { pageCount, pages, truncated, failedPages } = message;
  if (!Number.isSafeInteger(pageCount) || typeof truncated !== "boolean" || !Array.isArray(pages)) return null;
  // Pages PDF.js could not read: some of those sent, never all of them (that is `damaged`).
  if (!Number.isSafeInteger(failedPages) || (failedPages as number) < 0 || (failedPages as number) >= Math.max(1, pages.length)) return null;
  if (pages.length > indexReaderBounds.maxPdfPages || (pageCount as number) < pages.length) return null;
  let characters = 0;
  for (const page of pages) {
    if (typeof page !== "string") return null;
    characters += page.length;
  }
  if (characters > indexReaderBounds.maxPdfCharacters) return null;
  // A page that could not be read leaves the file read in part, like a bound does.
  return { outcome: "read", pages: pages as string[], truncated: truncated || (failedPages as number) > 0 || (pageCount as number) > pages.length };
}
