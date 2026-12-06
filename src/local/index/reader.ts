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

import type { IndexedChunk } from "./store.js";
import { readImageHeader } from "../image-header.js";
import type { ReaderFormat } from "./document-formats.js";
import { fileURLToPath } from "node:url";

import { nodeIndexWorkerLauncher, type IndexWorkerLauncher, type IndexWorkerProcess } from "./index-worker-process.js";
import { indexReaderBounds, type PdfNotReadReason } from "./reader-contract.js";

export type PdfReadOutcome =
  | { outcome: "located"; chunks: IndexedChunk[]; truncated: boolean }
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
  read(bytes: Uint8Array, signal?: AbortSignal, options?: { fresh?: boolean; format?: ReaderFormat; ocr?: boolean }): Promise<PdfReadOutcome>;
  close(): void | Promise<void>;
}

export interface IndexReaderOptions {
  launcher?: IndexWorkerLauncher;
  entry?: string;
  requestMs?: number;
  idleMs?: number;
  heapMb?: number;
}

/** One request's outcome; a read also carries the document's page count. */
type Answer = Exclude<PdfReadOutcome, { outcome: "read" }> | { outcome: "read"; pages: string[]; truncated: boolean; pageCount: number };

type Event ={ kind: "message"; message: unknown } | { kind: "ended" } | { kind: "deadline" } | { kind: "stopped" };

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

  /**
   * A PDF is asked for in batches: each request reads on from a page and
   * recognizes at most `pdfBatchPages` pages, under its own deadline. A batch
   * that times out or ends the reader loses only its own pages, and the next
   * goes to a fresh reader; two such batches in a row end the reading. The
   * PDF is not read only when no batch could read any of it.
   */
  async read(bytes: Uint8Array, signal?: AbortSignal, options: { fresh?: boolean; format?: ReaderFormat; ocr?: boolean } = {}): Promise<PdfReadOutcome> {
    if (options.format && options.format !== "pdf" && options.format !== "tiff") {
      let single = await this.#request(bytes, signal, options);
      if (options.format === "picture" && options.ocr !== false && single.outcome === "read" && single.pages.every(page => !page.trim())) {
        const header = readImageHeader(bytes);
        if (header && Math.max(header.width, header.height) >= 48) {
          // The two WASM engines have separate heaps. Reclaim the page reader before
          // looking for sparse lettering, then retire the label reader after its answer.
          await this.close();
          single = await this.#request(bytes, signal, { format: "picture-labels" });
        }
      }
      return single.outcome === "read" ? { outcome: "read", pages: single.pages, truncated: single.truncated } : single;
    }
    const { maxPdfPages, maxPdfCharacters, maxRecognizedPdfPages, pdfBatchPages } = indexReaderBounds;
    const pages: string[] = [];
    let truncated = false, characters = 0, recognized = 0, readPages = 0, end: number = maxPdfPages;
    let failed: PdfNotReadReason | null = null;
    for (let from = 1; from <= end;) {
      // TIFF needs recognition on every page. A PDF can still have native text past the OCR limit.
      if (options.format === "tiff" && recognized >= maxRecognizedPdfPages) { truncated = true; break; }
      const ocrPages = Math.min(pdfBatchPages, maxRecognizedPdfPages - recognized);
      const batch = await this.#request(bytes, signal, { ...options, fresh: options.fresh === true && from === 1 }, { from, ocrPages });
      if (batch.outcome === "stopped" || batch.outcome === "unavailable" || batch.outcome === "located") return batch;
      recognized += ocrPages;
      if (batch.outcome === "read") {
        failed = null;
        end = Math.min(batch.pageCount, maxPdfPages);
        truncated ||= batch.truncated || batch.pageCount > maxPdfPages;
        for (const page of batch.pages) {
          const kept = page.slice(0, maxPdfCharacters - characters);
          pages.push(kept);
          characters += kept.length;
        }
        readPages += batch.pages.length;
        from += batch.pages.length;
        if (characters >= maxPdfCharacters) { truncated ||= from <= end; break; }
        continue;
      }
      // The reader's answer about the bytes themselves stands for the whole PDF.
      if (from === 1 && (batch.reason === "damaged" || batch.reason === "locked")) return batch;
      if (failed || !ocrPages) { truncated = true; failed = batch.reason; break; }
      failed = batch.reason;
      // This batch's pages stay empty, so later pages keep their numbers.
      const skipped = Math.min(ocrPages, end - from + 1);
      pages.push(...Array<string>(skipped).fill(""));
      from += skipped;
      truncated = true;
    }
    pages.length = Math.min(pages.length, end);
    if (!readPages && failed) return { outcome: "not-read", reason: failed };
    return { outcome: "read", pages, truncated };
  }

  /** A browser text read extracts one numbered batch without OCR. */
  async readPdfPages(bytes: Uint8Array, from: number, signal?: AbortSignal) {
    return this.#request(bytes, signal, { ocr: false }, { from, ocrPages: 0, limit: indexReaderBounds.pdfBatchPages });
  }

  async #request(bytes: Uint8Array, signal: AbortSignal | undefined, options: { fresh?: boolean; format?: ReaderFormat | "picture-labels"; ocr?: boolean }, batch?: { from: number; ocrPages: number; limit?: number }): Promise<Answer> {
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
        const started = request.running = this.#launch(options.format === "picture-labels");
        const event = started ? await next(started, request) : { kind: "ended" as const };
        if (event.kind !== "message" || !shaped(event.message, "ready", [])) {
          if (started) this.#end(started);
          if (event.kind === "stopped") return { outcome: "stopped" };
          if (options.format === "picture-labels") return { outcome: "not-read", reason: event.kind === "deadline" ? "timed-out" : "reader-ended" };
          if (++this.#failedStarts >= 2) this.#unavailable = true;
          return { outcome: "unavailable" };
        }
        this.#failedStarts = 0;
      }
      const running = request.running!;
      running.process.setActive?.(true);
      // A process that has just gone can refuse the message: that is the process ending, like any other.
      try { running.process.send({ type: "read", bytes, ...(options.format && { format: options.format }), ...(options.ocr === false && { ocr: false }), ...batch }); } catch { this.#end(running); return { outcome: "not-read", reason: "reader-ended" }; }
      const event = await next(running, request);
      const outcome = event.kind === "message" ? answer(event.message, batch?.from ?? 1, batch?.limit) : null;
      if (outcome) {
        if (options.format === "picture-labels") await this.close();
        else this.#idle(running);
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

  close(): Promise<void> | void {
    this.#clearIdle();
    const running = this.#running;
    if (running) {
      running.process.setActive?.(true);
      const exited = new Promise<void>((resolve) => running.process.onExit(() => resolve()));
      this.#end(running);
      return exited;
    }
  }

  #launch(labels: boolean): Running | null {
    let process: IndexWorkerProcess;
    try {
      const entry = labels ? fileURLToPath(new URL(import.meta.url.endsWith(".ts") ? "./picture-label-process.ts" : "./picture-label-process.js", import.meta.url)) : this.#entry;
      process = this.#launcher(entry, { heapMb: this.#heapMb, serviceName: "AmpleFile Index Reader" });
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
function answer(message: unknown, from: number, limit: number = indexReaderBounds.maxPdfPages): Answer | null {
  if (shaped(message, "located", ["chunks", "truncated"])) {
    if (!Array.isArray(message.chunks) || message.chunks.length > 2_000 || typeof message.truncated !== "boolean") return null;
    if (!message.chunks.every((chunk, index) => validChunk(chunk, index))) return null;
    return { outcome: "located", chunks: message.chunks, truncated: message.truncated };
  }
  if (shaped(message, "not-read", ["reason"])) return message.reason === "damaged" || message.reason === "locked" ? { outcome: "not-read", reason: message.reason } : null;
  if (!shaped(message, "read", ["pageCount", "pages", "truncated"])) return null;
  const { pageCount, pages, truncated } = message;
  if (!Number.isSafeInteger(pageCount) || typeof truncated !== "boolean" || !Array.isArray(pages)) return null;
  // A batch's pages run on from the page it was asked for and stay within the document.
  if ((!pages.length && (pageCount as number) >= from) || pages.length > limit || (pageCount as number) < 0 || (pages.length > 0 && (pageCount as number) < from - 1 + pages.length)) return null;
  let characters = 0;
  for (const page of pages) {
    if (typeof page !== "string") return null;
    characters += page.length;
  }
  if (characters > indexReaderBounds.maxPdfCharacters) return null;
  return { outcome: "read", pages: [...pages], pageCount: pageCount as number, truncated };
}

function validChunk(chunk: IndexedChunk | null, index: number): boolean {
  if (!chunk || chunk.ordinal !== index || typeof chunk.text !== "string" || chunk.text.length > 8_000 ||
      !chunk.location || typeof chunk.location !== "object" || Array.isArray(chunk.location)) return false;
  const positive = (value: unknown): boolean => typeof value === "number" && Number.isSafeInteger(value) && value > 0;
  for (const [key, value] of Object.entries(chunk.location)) {
    if (key === "paragraphs" || key === "rows") {
      if (!value || !positive(value.start) || !positive(value.end) || value.start > value.end) return false;
    } else if (key === "slide") { if (!positive(value)) return false; }
    else if (key === "sheet") { if (typeof value !== "string" || value.length > 512) return false; }
    else if (key === "headings") {
      if (!Array.isArray(value) || value.length > 9 || value.some(label => typeof label !== "string" || label.length > 512)) return false;
    } else return false;
  }
  return true;
}
