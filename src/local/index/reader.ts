/**
 * The index reader, host side (docs/index-and-recall.md).
 *
 * PDFs are read with PDF.js, and pictures and scanned pages recognized with
 * tesseract.js, in a reader process of their own (reader-process.ts), started
 * on demand like the index worker that embeds (the same launcher: an Electron
 * utility process in the app, a forked Node child in tests and the development
 * API). It is a separate process from the embedder, so a hostile PDF that ends
 * it costs a restart of a small process, never the loaded model or the app.
 *
 * One file at a time. The host reads the file's bytes (one bounded read,
 * closed before anything else waits) and hands them over, so the reader holds
 * no file open. Every request has a deadline and an inactivity limit
 * (the reader reports each page it finishes); past either, or when the process
 * ends while reading a file, the process is ended and the file is reported as
 * having ended the reader: the indexer counts that against the file and tries
 * it again later, never at once. A stopped request (a reservation, the app
 * quitting) ends the process at once, so nothing waits on it. The process is
 * ended after a short idle time, and with the app.
 */

import { availableParallelism } from "node:os";
import { fileURLToPath } from "node:url";

import { indexReaderBounds } from "./reader-bounds.js";
import { nodeIndexWorkerLauncher, type IndexWorkerLauncher, type IndexWorkerProcess } from "./index-worker-process.js";
import type { ReaderResult } from "./reader-process.js";

export type { ReaderPage, ReaderResult } from "./reader-process.js";

export interface IndexReaderRequest {
  kind: "pdf" | "image";
  bytes: Uint8Array;
  /** Recognize pages without a text layer (a PDF) or the picture; false reads a PDF's text layer only. */
  recognize: boolean;
}

export type IndexReaderOutcome =
  | { status: "read"; result: ReaderResult }
  /** The bytes are not a document or picture the reader can read (a damaged or locked PDF, a broken picture). */
  | { status: "unreadable"; detail: string }
  /** The picture claims more pixels than the reader decodes. */
  | { status: "too-large"; detail: string }
  /** The reader failed for reasons of its own (it timed out, could not start, or recognition could not start). */
  | { status: "retry"; detail: string }
  /** The reader process ended, or stopped answering, while reading this file. */
  | { status: "ended-reader"; detail: string };

export interface IndexDocumentReader {
  /** Whether pictures and scanned pages are recognized here (it is not turned off). */
  recognizes(): boolean;
  read(request: IndexReaderRequest, signal?: AbortSignal): Promise<IndexReaderOutcome>;
  close(): Promise<void>;
}

export interface IndexReaderOptions {
  launcher?: IndexWorkerLauncher;
  entry?: string;
  /** Recognize text in pictures and scanned pages; default on unless `AMPLEFILE_INDEX_RECOGNITION=off`. */
  recognition?: boolean;
  /** Recognition threads, asked at each request; default `defaultRecognitionWorkers()`. */
  workers?: () => number;
  /** Rest between pages (on battery), asked at each request. */
  paced?: () => boolean;
  /** End the reader after this long without a request. */
  idleMs?: number;
  startTimeoutMs?: number;
  /** Added to the reader's own limits before the host gives up on a request. */
  graceMs?: number;
  /** Pause after a failed start; it doubles with each failure in a row, up to `maxBackoffMs`. */
  backoffMs?: number;
  maxBackoffMs?: number;
  exitWaitMs?: number;
  /**
   * Lower limits for the reader (a test's seam; the reader never goes above
   * its own bounds in reader-bounds.ts). The host's deadlines follow them.
   */
  limits?: Partial<Record<"maxRecognizedPages" | "maxRecognitionPixels" | "pageMs" | "recognitionFileMs" | "textFileMs", number>>;
}

/** The reader's entry beside this module: `.ts` in a checkout run through tsx, `.js` when compiled. */
export function indexReaderEntry(): string {
  const extension = import.meta.url.endsWith(".ts") ? "ts" : "js";
  return fileURLToPath(new URL(`./reader-process.${extension}`, import.meta.url));
}

/**
 * Recognition threads: one on a computer with fewer than eight cores, two
 * otherwise. Pages of one file are shared between them; it never takes more
 * of the computer than that.
 */
export function defaultRecognitionWorkers(cores = availableParallelism()): number {
  return cores >= 8 ? 2 : 1;
}

/** The reader process's JavaScript heap bound: a PDF that needs more ends the reader, not the app. */
const readerHeapMb = 1_024;

class ReaderAbort extends Error {
  constructor() { super("Indexing stopped."); this.name = "AbortError"; }
}

interface RunningReader {
  process: IndexWorkerProcess;
  ready: Promise<void>;
  exited: Promise<void>;
  started: boolean;
  onMessage: ((message: Record<string, unknown>) => void) | null;
  onExit: (() => void) | null;
}

export class IndexReader implements IndexDocumentReader {
  readonly #launcher: IndexWorkerLauncher;
  readonly #entry: string;
  readonly #recognition: boolean;
  readonly #workers: () => number;
  readonly #paced: () => boolean;
  readonly #idleMs: number;
  readonly #startTimeoutMs: number;
  readonly #graceMs: number;
  readonly #backoffMs: number;
  readonly #maxBackoffMs: number;
  readonly #exitWaitMs: number;
  readonly #textFileMs: number;
  readonly #recognitionFileMs: number;
  readonly #pageMs: number;
  readonly #limits: IndexReaderOptions["limits"];
  #reader: RunningReader | null = null;
  #stopping = new Set<Promise<void>>();
  #busy: Promise<unknown> = Promise.resolve();
  #idleTimer: NodeJS.Timeout | null = null;
  #failures = 0;
  #pausedUntil = 0;
  #nextId = 1;
  #closed = false;

  constructor(options: IndexReaderOptions = {}) {
    this.#launcher = options.launcher ?? nodeIndexWorkerLauncher;
    this.#entry = options.entry ?? indexReaderEntry();
    this.#recognition = options.recognition ?? process.env.AMPLEFILE_INDEX_RECOGNITION?.trim() !== "off";
    this.#workers = options.workers ?? (() => defaultRecognitionWorkers());
    this.#paced = options.paced ?? (() => false);
    this.#idleMs = options.idleMs ?? 30_000;
    this.#startTimeoutMs = options.startTimeoutMs ?? 30_000;
    this.#graceMs = options.graceMs ?? 30_000;
    this.#backoffMs = options.backoffMs ?? 5_000;
    this.#maxBackoffMs = options.maxBackoffMs ?? 5 * 60_000;
    this.#exitWaitMs = options.exitWaitMs ?? 2_000;
    this.#limits = options.limits;
    this.#textFileMs = Math.min(indexReaderBounds.textFileMs, options.limits?.textFileMs ?? Infinity);
    this.#recognitionFileMs = Math.min(indexReaderBounds.recognitionFileMs, options.limits?.recognitionFileMs ?? Infinity);
    this.#pageMs = Math.min(indexReaderBounds.pageMs, options.limits?.pageMs ?? Infinity);
  }

  recognizes(): boolean {
    return this.#recognition && !this.#closed;
  }

  /** One request at a time; a second waits for the first. */
  read(request: IndexReaderRequest, signal?: AbortSignal): Promise<IndexReaderOutcome> {
    const run = this.#busy.then(() => this.#read(request, signal));
    this.#busy = run.catch(() => undefined);
    return run;
  }

  async close(): Promise<void> {
    this.#closed = true;
    if (this.#idleTimer) { clearTimeout(this.#idleTimer); this.#idleTimer = null; }
    this.#stop(true);
    await this.#stoppedGone();
  }

  async #read(request: IndexReaderRequest, signal?: AbortSignal): Promise<IndexReaderOutcome> {
    if (signal?.aborted) throw new ReaderAbort();
    if (this.#closed) return { status: "retry", detail: "The index reader is closed." };
    if (Date.now() < this.#pausedUntil) return { status: "retry", detail: "The index reader is paused after it failed to start." };
    if (this.#idleTimer) { clearTimeout(this.#idleTimer); this.#idleTimer = null; }
    // A reader told to stop must be gone before another starts.
    await this.#stoppedGone();
    let reader: RunningReader;
    try {
      reader = await this.#ensure(signal);
    } catch (error) {
      if (error instanceof ReaderAbort) throw error;
      this.#failures++;
      this.#pausedUntil = Date.now() + Math.min(this.#maxBackoffMs, this.#backoffMs * 2 ** (this.#failures - 1));
      return { status: "retry", detail: (error as Error).message };
    }
    this.#failures = 0;
    const id = this.#nextId++;
    const recognize = request.recognize && this.#recognition;
    const deadlineMs = (recognize ? this.#recognitionFileMs + this.#textFileMs : this.#textFileMs) + this.#graceMs;
    try {
      return await new Promise<IndexReaderOutcome>((resolve, reject) => {
        let settled = false;
        let inactivity: NodeJS.Timeout | undefined;
        const finish = (outcome: IndexReaderOutcome | Error) => {
          if (settled) return;
          settled = true;
          clearTimeout(deadline);
          clearTimeout(inactivity);
          signal?.removeEventListener("abort", onAbort);
          reader.onMessage = null;
          reader.onExit = null;
          if (outcome instanceof Error) reject(outcome); else resolve(outcome);
        };
        const hung = (detail: string) => {
          // A reader that stopped answering is ended; the file it was reading is suspect.
          this.#stop(true);
          finish({ status: "ended-reader", detail });
        };
        const armInactivity = () => {
          clearTimeout(inactivity);
          inactivity = setTimeout(() => hung("The index reader stopped answering."), (recognize ? this.#pageMs * 2 : this.#textFileMs) + this.#graceMs);
        };
        const deadline = setTimeout(() => hung("The index reader did not finish in time."), deadlineMs);
        armInactivity();
        const onAbort = () => {
          // Stopped from outside: the reader is ended at once, so nothing waits on it.
          this.#stop(true);
          finish(new ReaderAbort());
        };
        signal?.addEventListener("abort", onAbort, { once: true });
        reader.onExit = () => finish({ status: "ended-reader", detail: "The index reader stopped while reading the file." });
        reader.onMessage = (message) => {
          if (message.id !== id) return;
          if (message.type === "progress") { armInactivity(); return; }
          if (message.type === "read") {
            const result = readResult(message.result);
            finish(result ? { status: "read", result } : { status: "retry", detail: "The index reader answered with a malformed result." });
            return;
          }
          if (message.type === "failed") {
            const detail = String(message.detail ?? "").slice(0, 300);
            const reason = message.reason;
            finish(reason === "unreadable" ? { status: "unreadable", detail }
              : reason === "too-large" ? { status: "too-large", detail }
              : { status: "retry", detail });
          }
        };
        reader.process.setActive?.(true);
        reader.process.send({ type: "read", id, kind: request.kind, bytes: request.bytes, recognize, paced: recognize && this.#paced(), workers: this.#workers(), ...(this.#limits ? { limits: this.#limits } : {}) });
      });
    } finally {
      this.#armIdle();
    }
  }

  #ensure(signal?: AbortSignal): Promise<RunningReader> {
    const existing = this.#reader;
    if (existing) return existing.ready.then(() => existing);
    // PDF.js's heap is bounded; pixels and the recognition model live outside it, bounded by the page and pixel budgets.
    const process = this.#launcher(this.#entry, { serviceName: "AmpleFile Index Reader", heapMb: readerHeapMb });
    let markReady!: () => void;
    let failReady!: (error: Error) => void;
    const ready = new Promise<void>((resolve, reject) => { markReady = resolve; failReady = reject; });
    ready.catch(() => undefined);
    let markExited!: () => void;
    const exited = new Promise<void>((resolve) => { markExited = resolve; });
    const reader: RunningReader = { process, ready, exited, started: false, onMessage: null, onExit: null };
    this.#reader = reader;
    const timer = setTimeout(() => { failReady(new Error("The index reader did not start in time.")); this.#stop(true); }, this.#startTimeoutMs);
    const onAbort = () => { failReady(new ReaderAbort()); this.#stop(true); };
    signal?.addEventListener("abort", onAbort, { once: true });
    process.onMessage((raw) => {
      if (!raw || typeof raw !== "object") return;
      const message = raw as Record<string, unknown>;
      if (message.type === "ready" && !reader.started) {
        reader.started = true;
        clearTimeout(timer);
        signal?.removeEventListener("abort", onAbort);
        markReady();
        return;
      }
      reader.onMessage?.(message);
    });
    process.onExit(() => {
      markExited();
      clearTimeout(timer);
      signal?.removeEventListener("abort", onAbort);
      failReady(new Error("The index reader stopped while starting."));
      if (this.#reader === reader) this.#reader = null;
      reader.onExit?.();
    });
    return ready.then(() => reader);
  }

  #armIdle(): void {
    if (this.#idleTimer) clearTimeout(this.#idleTimer);
    const reader = this.#reader;
    if (!reader) return;
    reader.process.setActive?.(false);
    this.#idleTimer = setTimeout(() => { this.#idleTimer = null; this.#stop(false); }, this.#idleMs);
    this.#idleTimer.unref();
  }

  /** Ends the reader: asks first unless `force`, and ends it outright if it has not exited shortly after. */
  #stop(force: boolean): void {
    const reader = this.#reader;
    this.#reader = null;
    if (!reader) return;
    reader.process.setActive?.(true);
    reader.process.kill(force);
    const killer = setTimeout(() => reader.process.kill(true), this.#exitWaitMs);
    killer.unref();
    const gone = reader.exited.then(() => clearTimeout(killer));
    this.#stopping.add(gone);
    void gone.then(() => this.#stopping.delete(gone));
  }

  /** Waits for stopped readers to exit, never longer than their force-kill time and a second more. */
  async #stoppedGone(): Promise<void> {
    if (!this.#stopping.size) return;
    let timer: NodeJS.Timeout | undefined;
    await Promise.race([
      Promise.all([...this.#stopping]),
      new Promise<void>((resolve) => { timer = setTimeout(resolve, this.#exitWaitMs + 1_000); timer.unref(); }),
    ]);
    clearTimeout(timer);
    this.#stopping.clear();
  }
}

/** A reader's answer, checked: anything malformed is not used. */
function readResult(raw: unknown): ReaderResult | null {
  if (!raw || typeof raw !== "object") return null;
  const value = raw as Record<string, unknown>;
  const count = (key: string) => typeof value[key] === "number" && Number.isInteger(value[key]) && (value[key] as number) >= 0 ? value[key] as number : null;
  const pageCount = count("pageCount");
  const recognized = count("recognized");
  const withoutText = count("withoutText");
  const skipped = count("skipped");
  if (pageCount === null || recognized === null || withoutText === null || skipped === null || !Array.isArray(value.pages) || !Array.isArray(value.needsRecognition)) return null;
  const pages: ReaderResult["pages"] = [];
  let characters = 0;
  for (const item of value.pages) {
    if (!item || typeof item !== "object") return null;
    const page = (item as Record<string, unknown>).page;
    const text = (item as Record<string, unknown>).text;
    if (typeof page !== "number" || !Number.isInteger(page) || page < 1 || typeof text !== "string") return null;
    characters += text.length;
    if (text.length > indexReaderBounds.maxPageCharacters || characters > indexReaderBounds.maxFileCharacters) return null;
    pages.push({ page, text, ...((item as Record<string, unknown>).recognized === true ? { recognized: true as const } : {}) });
  }
  const needsRecognition = value.needsRecognition.filter((page): page is number => typeof page === "number" && Number.isInteger(page) && page >= 1);
  const languages = Array.isArray(value.languages) ? value.languages.filter((item): item is string => typeof item === "string").slice(0, 4) : [];
  return { pageCount, pages, needsRecognition, recognized, withoutText, skipped, truncated: value.truncated === true, languages };
}

/** The reader the index uses: recognition on unless `AMPLEFILE_INDEX_RECOGNITION=off`. */
export function createDefaultIndexReader(options: IndexReaderOptions = {}): IndexDocumentReader {
  return new IndexReader(options);
}
