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
 * no file open. Every request has a deadline and an inactivity limit (the
 * reader reports each page it finishes), and the host reads the reader's
 * resident memory four times a second. A PDF's pages come back one by one as
 * they are read, so a long scan is read in several readers' lifetimes. When the
 * reader says it cannot go on (recognition would not start, its own memory
 * check), the host waits for it to end before the next file, so no file is
 * charged with another's ending. A stopped request (a reservation, the app
 * quitting) ends the process at once, and what was read goes with the stop.
 * The process is ended after a short idle time, and with the app.
 *
 * What went wrong, and its one consequence (the same table is in
 * docs/index-and-recall.md); every outcome below is one of these rows:
 *
 * | What went wrong | Outcome here | Consequence |
 * | --- | --- | --- |
 * | The reader process ended or was ended while reading a file: a crash, its memory bound, its watchdog, a hang, or its deadline | `ended-reader` (with the pages read); past the memory bound, `too-large` for a picture or a text layer, and for a PDF's pages a fresh reader goes on from the next page, a page no fresh reader can hold being not read for its size | That file's: a retry counted against it, given up on as having stopped the reader after three; or settled too large. Pages read are kept. Only these count toward a folder's reader-ends hold |
 * | Recognition's engine would not start | `unavailable` (with the pages read and the resume time) | Nobody is charged; recognition pauses, five minutes doubling to an hour, and opens no file while paused; pages read are kept; the pause clears only when that same engine has started and read |
 * | One file or page failed with the reader running: unreadable, too large, recognition failed on it, its text layer's time ran out, an error of the reader's own | `unreadable`, `too-large`, or `retry` (with the pages read) | That file's ordinary retry or settled outcome; pages read are kept; nothing else pauses or waits |
 * | The file could not be handed over: its copy was not written or is gone, the reader process would not start, the reader is closed, recognition is off | `unavailable` | Nobody is charged; the file's row is untouched |
 *
 * A page whose own time runs out is a page without text (it was read); a page
 * the file's time did not reach waits, unread, for the next time.
 */

import { fileURLToPath } from "node:url";

import { checkedFacts, errorFacts, failureText, readerFailureText, recognitionEngines, type RecognitionEngine } from "./failure-facts.js";
import { indexReaderBounds } from "./reader-bounds.js";
import { readerCopiesDir } from "./reader-copies.js";
import { nodeIndexWorkerLauncher, type IndexWorkerLauncher, type IndexWorkerProcess } from "./index-worker-process.js";
import type { ReaderResult } from "./reader-process.js";

export type { ReaderPage, ReaderResult } from "./reader-process.js";

/**
 * A PDF is given as the path of the host's private copy of it (reader-copies.ts:
 * never a file in a Connected Folder), or as its bytes (tests and tools).
 */
type PdfSource = { bytes: Uint8Array; path?: undefined } | { path: string; bytes?: undefined };

export type IndexReaderRequest =
  /** A PDF's text layer: every page's text, and the pages with a short one (candidates for recognition). */
  | ({ kind: "pdf"; mode: "text" } & PdfSource)
  /**
   * Recognize these pages of a PDF; only what is read from them comes back.
   * `timeMs` bounds this call below the file's own time (the folder's slice):
   * pages it does not reach come back as `unread`.
   */
  | ({ kind: "pdf"; mode: "pages"; pages: readonly number[]; timeMs?: number } & PdfSource)
  /** Recognize a picture. */
  | { kind: "image"; bytes: Uint8Array };

export type IndexReaderOutcome =
  | { status: "read"; result: ReaderResult }
  /** The bytes are not a document or picture the reader can read (a damaged or locked PDF, a broken picture). */
  | { status: "unreadable"; detail: string }
  /** The picture claims more pixels than the reader decodes, or the file needed more memory than the reader may use. */
  | { status: "too-large"; detail: string }
  /**
   * This file failed with the reader running (recognition failed on it, its
   * text layer took too long, an error of the reader's own): tried again by the
   * file's own rules. For a PDF's pages, `partial` holds what was read before.
   */
  | { status: "retry"; detail: string; partial?: ReaderResult }
  /**
   * The reader process ended, or stopped answering, while reading this file.
   * For a PDF's pages, `partial` holds what was read before it ended; the
   * pages not tried are its `unread`.
   */
  | { status: "ended-reader"; detail: string; partial?: ReaderResult }
  /**
   * The reader is paused after failed starts, or recognition's engine would not
   * start: nothing counts against the file. For a PDF's pages, `partial` holds
   * what was read before; the pages not tried are its `unread`.
   */
  | { status: "unavailable"; detail: string; resumesAt: number; partial?: ReaderResult };

export interface IndexDocumentReader {
  /** Whether pictures and scanned pages are recognized here (it is not turned off). */
  recognizes(): boolean;
  read(request: IndexReaderRequest, signal?: AbortSignal): Promise<IndexReaderOutcome>;
  close(): Promise<void>;
  /** The reader's last failure (bounded, no file content), or null when its last read went well. */
  lastFailure?(): string | null;
  /**
   * Why recognition is not working at all (its engine would not start), while
   * it is paused for that: the app's fault, not any file's. Null otherwise.
   */
  recognitionFault?(): string | null;
  /**
   * When recognition may be tried again, while it is paused because its engine
   * would not start; null when it is not paused. Checked before a picture or a
   * PDF is opened for recognition, so a paused reader costs no read or copy.
   */
  recognitionResumesAt?(): number | null;
}

export interface IndexReaderOptions {
  launcher?: IndexWorkerLauncher;
  entry?: string;
  /** Recognize text in pictures and scanned pages; default on unless `AMPLEFILE_INDEX_RECOGNITION=off`. */
  recognition?: boolean;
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
  /** Recognition's first pause when its engine would not start (five minutes; a test's seam); it doubles to an hour. */
  recognitionPauseMs?: number;
  /** The reader's memory bound (a test's seam; never above `indexReaderBounds.memoryBytes`), and how often it is read. */
  memoryBytes?: number;
  memoryPollMs?: number;
  /**
   * Lower limits for the reader (a test's seam; the reader never goes above
   * its own bounds in reader-bounds.ts). The host's deadlines follow them.
   */
  limits?: Partial<Record<"maxRecognizedPages" | "maxRecognitionPixels" | "pageMs" | "pictureMs" | "recognitionFileMs" | "textFileMs", number>>;
}

/** The reader's entry beside this module: `.ts` in a checkout run through tsx, `.js` when compiled. */
export function indexReaderEntry(): string {
  const extension = import.meta.url.endsWith(".ts") ? "ts" : "js";
  return fileURLToPath(new URL(`./reader-process.${extension}`, import.meta.url));
}

/**
 * Pages of one file that a fresh reader could not hold (each costs readers),
 * among its last `costlyPagesWindow` pages tried, after which the rest of the
 * file is counted as not read for its size: a file of bombs, or of bombs
 * between ordinary pages, would otherwise cost readers page after page.
 * Pictures PDF.js leaves out cost nothing and do not count, so honest
 * oversize pages never end a document.
 */
const maxPagesLostForSize = 3;
const costlyPagesWindow = 6;

/** The reader process's JavaScript heap bound: a PDF that needs more ends the reader, not the app. */
const readerHeapMb = 1_024;

/** A stop from outside. For a PDF's pages, `partial` holds what was read before it; the pages not tried are its `unread`. */
class ReaderAbort extends Error {
  partial?: ReaderResult;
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
  readonly #paced: () => boolean;
  readonly #idleMs: number;
  readonly #startTimeoutMs: number;
  readonly #graceMs: number;
  readonly #backoffMs: number;
  readonly #maxBackoffMs: number;
  readonly #exitWaitMs: number;
  readonly #memoryBytes: number;
  readonly #memoryPollMs: number;
  readonly #textFileMs: number;
  readonly #recognitionFileMs: number;
  readonly #pageMs: number;
  readonly #pictureMs: number;
  readonly #limits: IndexReaderOptions["limits"];
  #reader: RunningReader | null = null;
  #stopping = new Set<Promise<void>>();
  #busy: Promise<unknown> = Promise.resolve();
  #idleTimer: NodeJS.Timeout | null = null;
  #failures = 0;
  #pausedUntil = 0;
  #lastFailure: string | null = null;
  /**
   * Recognition's engine would not start: which engine, and the words for it.
   * Recognition is paused, longer each time (five minutes, doubling to an hour),
   * until that same engine has started and read.
   */
  #recognitionFault: { engine: RecognitionEngine | null; text: string } | null = null;
  #recognitionPausedUntil = 0;
  #recognitionFaults = 0;
  readonly #recognitionPauseMs: number;
  #nextId = 1;
  #closed = false;

  constructor(options: IndexReaderOptions = {}) {
    this.#launcher = options.launcher ?? nodeIndexWorkerLauncher;
    this.#entry = options.entry ?? indexReaderEntry();
    this.#recognition = options.recognition ?? process.env.AMPLEFILE_INDEX_RECOGNITION?.trim() !== "off";
    this.#paced = options.paced ?? (() => false);
    this.#idleMs = options.idleMs ?? 30_000;
    this.#startTimeoutMs = options.startTimeoutMs ?? 30_000;
    this.#graceMs = options.graceMs ?? 30_000;
    this.#backoffMs = options.backoffMs ?? 5_000;
    this.#maxBackoffMs = options.maxBackoffMs ?? 5 * 60_000;
    this.#exitWaitMs = options.exitWaitMs ?? 2_000;
    this.#recognitionPauseMs = options.recognitionPauseMs ?? 5 * 60_000;
    this.#memoryBytes = Math.min(indexReaderBounds.memoryBytes, options.memoryBytes ?? Infinity);
    this.#memoryPollMs = options.memoryPollMs ?? 250;
    this.#limits = options.limits;
    this.#textFileMs = Math.min(indexReaderBounds.textFileMs, options.limits?.textFileMs ?? Infinity);
    this.#recognitionFileMs = Math.min(indexReaderBounds.recognitionFileMs, options.limits?.recognitionFileMs ?? Infinity);
    this.#pageMs = Math.min(indexReaderBounds.pageMs, options.limits?.pageMs ?? Infinity);
    this.#pictureMs = Math.min(indexReaderBounds.pictureMs, options.limits?.pictureMs ?? Infinity);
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
    if (request.kind === "pdf" && request.mode === "pages") return this.#readPages(request, signal);
    const outcome = await this.#attempt(request, signal, {});
    // Past the memory bound with a whole file in hand: a fact about its bytes.
    return outcome.status === "memory" ? { status: "too-large", detail: outcome.detail } : outcome;
  }

  /**
   * A PDF's pages, in as many reader lifetimes as it takes. Each page comes
   * back as it is read. When the reader passes its memory bound partway, a
   * fresh one goes on from the next page; when a fresh reader passes it before
   * finishing a page, that page is counted as not read for its size and the
   * rest go on. The file's time runs across
   * lifetimes; pages not tried in it are returned as `unread`.
   */
  async #readPages(request: Extract<IndexReaderRequest, { mode: "pages" }>, signal?: AbortSignal): Promise<IndexReaderOutcome> {
    const startedAt = Date.now();
    // The per-file bound (or a test's lower one): pages past it are not asked for here.
    const perFile = Math.min(indexReaderBounds.maxRecognizedPages, this.#limits?.maxRecognizedPages ?? Infinity);
    let remaining = [...new Set(request.pages.filter((page) => Number.isInteger(page) && page >= 1 && page <= indexReaderBounds.maxPdfPages))].slice(0, perFile);
    const total: ReaderResult = { pageCount: 0, pages: [], needsRecognition: [], mayNeedRecognition: [], recognized: 0, withoutText: 0, skipped: 0, blank: 0, unread: [], truncated: false, languages: [] };
    const languages = new Set<string>();
    let characters = 0;
    let fresh = false;
    let progressed = false;
    const finished = () => {
      total.pages.sort((a, b) => a.page - b.page);
      total.languages = [...languages].slice(0, 4);
      total.unread = remaining;
      return total;
    };
    // Pages in a row that cost a reader (no fresh reader could hold them): past the bound, the file is hostile
    // or hopeless, and the rest are not read. Pictures PDF.js leaves out cost nothing and do not count.
    const recent: boolean[] = [];
    const costly = () => recent.slice(-costlyPagesWindow).filter(Boolean).length;
    while (remaining.length) {
      if (costly() >= maxPagesLostForSize) { total.skipped += remaining.length; remaining = []; break; }
      const left = Math.min(this.#recognitionFileMs, request.timeMs ?? Infinity) - (Date.now() - startedAt);
      if (left <= 0) break;
      const asked = new Set(remaining);
      const doneHere = new Set<number>();
      const onPage = (message: Record<string, unknown>) => {
        const page = message.page;
        if (typeof page !== "number" || !asked.has(page) || doneHere.has(page)) return;
        doneHere.add(page);
        const text = message.text;
        switch (message.outcome) {
          case "recognized":
            if (typeof text !== "string" || text.length > indexReaderBounds.maxPageCharacters) { total.withoutText++; return; }
            if (characters + text.length > indexReaderBounds.maxFileCharacters) { total.truncated = true; total.withoutText++; return; }
            characters += text.length;
            total.pages.push({ page, text, recognized: true });
            total.recognized++;
            if (typeof message.language === "string") languages.add(message.language.slice(0, 40));
            return;
          case "withoutText": total.withoutText++; return;
          case "blank": total.blank++; return;
          case "tooLarge": total.skipped++; return;
          default: return;
        }
      };
      let outcome: IndexReaderOutcome | { status: "memory"; detail: string };
      try {
        outcome = await this.#attempt({ ...request, pages: remaining }, signal, { recognitionFileMs: left, onPage });
      } catch (error) {
        // Stopped: what was read so far goes with the stop; the rest is not tried.
        remaining = remaining.filter((page) => !doneHere.has(page));
        if (error instanceof ReaderAbort) error.partial = finished();
        throw error;
      }
      remaining = remaining.filter((page) => !doneHere.has(page));
      if (doneHere.size) { progressed = true; for (let index = 0; index < doneHere.size; index++) recent.push(false); }
      if (outcome.status === "read") {
        total.pageCount = outcome.result.pageCount;
        total.truncated ||= outcome.result.truncated;
        // The pages the reader did not try (its time ran out) are those left.
        break;
      }
      if (outcome.status === "memory") {
        if (doneHere.size || !fresh) { fresh = true; continue; }
        // A fresh reader could not hold this page: not read, for its size.
        remaining.shift();
        total.skipped++;
        recent.push(true);
        progressed = true;
        continue;
      }
      // Any other end: its own row of the table above, with what was read kept and the rest waiting.
      if (progressed && (outcome.status === "ended-reader" || outcome.status === "unavailable" || outcome.status === "retry")) return { ...outcome, partial: finished() };
      return outcome;
    }
    return { status: "read", result: finished() };
  }

  lastFailure(): string | null {
    return this.#lastFailure;
  }

  recognitionFault(): string | null {
    return this.#recognitionFault?.text ?? null;
  }

  recognitionResumesAt(): number | null {
    return this.#recognitionFault !== null && Date.now() < this.#recognitionPausedUntil ? this.#recognitionPausedUntil : null;
  }

  /**
   * A failure of the reader's, recorded once in the app's log (stderr) and kept
   * for the index status. Only words the host made (failure-facts.ts): never
   * text a helper sent, which could quote a file.
   */
  #failed(detail: string): void {
    if (detail !== this.#lastFailure) console.warn(`AmpleFile's index reader: ${detail}`);
    this.#lastFailure = detail;
  }

  /** Engines that read pixels: when the one that would not start is among them, recognition works again. */
  #enginesRead(raw: unknown): void {
    const fault = this.#recognitionFault;
    if (!fault || !Array.isArray(raw)) return;
    const engines = new Set(raw.filter((item): item is RecognitionEngine => recognitionEngines.some((engine) => engine === item)));
    if (fault.engine !== null ? !engines.has(fault.engine) : !engines.size) return;
    if (this.#lastFailure === fault.text) this.#lastFailure = null;
    this.#recognitionFault = null;
    this.#recognitionFaults = 0;
    this.#recognitionPausedUntil = 0;
  }

  async #attempt(request: IndexReaderRequest, signal: AbortSignal | undefined, extra: { recognitionFileMs?: number; onPage?: (message: Record<string, unknown>) => void }): Promise<IndexReaderOutcome | { status: "memory"; detail: string }> {
    const outcome = await this.#attemptOnce(request, signal, extra);
    // A good read clears the last failure, except recognition's fault, which only a reading by its engine clears.
    if (outcome.status === "read") {
      this.#lastFailure = this.#recognitionFault?.text ?? null;
    } else if (outcome.status === "retry" || outcome.status === "ended-reader") {
      this.#failed(outcome.detail);
    }
    return outcome;
  }

  async #attemptOnce(request: IndexReaderRequest, signal: AbortSignal | undefined, extra: { recognitionFileMs?: number; onPage?: (message: Record<string, unknown>) => void }): Promise<IndexReaderOutcome | { status: "memory"; detail: string }> {
    if (signal?.aborted) throw new ReaderAbort();
    if (this.#closed) return { status: "unavailable", detail: "The index reader is closed.", resumesAt: Number.POSITIVE_INFINITY };
    // Recognition that would not start is paused for every file alike: nothing is tried, nothing counts.
    if ((request.kind === "image" || request.mode === "pages") && Date.now() < this.#recognitionPausedUntil) {
      return { status: "unavailable", detail: this.#recognitionFault?.text ?? "Text recognition is paused.", resumesAt: this.#recognitionPausedUntil };
    }
    if (Date.now() < this.#pausedUntil) return { status: "unavailable", detail: "The index reader is paused after it failed to start.", resumesAt: this.#pausedUntil };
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
      const detail = startFailureText(error);
      this.#failed(detail);
      // The reader's failure to start, not the file's: nothing counts against it.
      return { status: "unavailable", detail, resumesAt: this.#pausedUntil };
    }
    this.#failures = 0;
    // A reader that kept memory from earlier files is replaced first, so a
    // file is judged too large only for what it needs itself.
    const before = await reader.process.memoryBytes?.().catch(() => null) ?? null;
    if (before !== null && before > this.#memoryBytes / 2) {
      this.#stop(true);
      await this.#stoppedGone();
      try { reader = await this.#ensure(signal); } catch (error) {
        if (error instanceof ReaderAbort) throw error;
        return { status: "unavailable", detail: startFailureText(error), resumesAt: Date.now() + this.#backoffMs };
      }
    }
    const id = this.#nextId++;
    const recognizing = request.kind === "image" || request.mode === "pages";
    if (recognizing && !this.#recognition) return { status: "unavailable", detail: "Text recognition is turned off.", resumesAt: Number.POSITIVE_INFINITY };
    const fileMs = Math.min(this.#recognitionFileMs, extra.recognitionFileMs ?? Infinity);
    const deadlineMs = (request.kind === "image" ? this.#pictureMs : recognizing ? fileMs : this.#textFileMs) + this.#graceMs;
    const inactivityMs = (request.kind === "image" ? this.#pictureMs : recognizing ? this.#pageMs * 2 : this.#textFileMs) + this.#graceMs;
    let ended = false;
    try {
      return await new Promise<IndexReaderOutcome | { status: "memory"; detail: string }>((resolve, reject) => {
        let settled = false;
        let inactivity: NodeJS.Timeout | undefined;
        let memoryTimer: NodeJS.Timeout | undefined;
        // The last resident size read: a reader that vanishes near its bound was ended by its own watchdog for memory.
        let lastBytes = 0;
        const finish = (outcome: IndexReaderOutcome | { status: "memory"; detail: string } | Error) => {
          if (settled) return;
          settled = true;
          clearTimeout(deadline);
          clearTimeout(inactivity);
          clearTimeout(memoryTimer);
          signal?.removeEventListener("abort", onAbort);
          reader.onMessage = null;
          reader.onExit = null;
          if (outcome instanceof Error) reject(outcome); else resolve(outcome);
        };
        const endWith = (outcome: IndexReaderOutcome | { status: "memory"; detail: string }) => {
          // The reader is ended, and the next file waits for it to be gone.
          ended = true;
          this.#stop(true);
          finish(outcome);
        };
        const armInactivity = () => {
          clearTimeout(inactivity);
          inactivity = setTimeout(() => endWith({ status: "ended-reader", detail: "The index reader stopped answering." }), inactivityMs);
        };
        const deadline = setTimeout(() => endWith({ status: "ended-reader", detail: "The index reader did not finish in time." }), deadlineMs);
        armInactivity();
        // Its memory, read by the host: a reader stuck in a page's pictures cannot check its own.
        const checkMemory = () => {
          memoryTimer = setTimeout(() => {
            if (settled) return;
            void (reader.process.memoryBytes?.() ?? Promise.resolve(null)).then((bytes) => {
              if (settled) return;
              if (bytes !== null) lastBytes = bytes;
              if (bytes !== null && bytes > this.#memoryBytes) endWith({ status: "memory", detail: "The file needed more memory than the reader may use." });
              else checkMemory();
            }, () => { if (!settled) checkMemory(); });
          }, this.#memoryPollMs);
        };
        checkMemory();
        const onAbort = () => {
          // Stopped from outside: the reader is ended at once, so nothing waits on it.
          this.#stop(true);
          finish(new ReaderAbort());
        };
        signal?.addEventListener("abort", onAbort, { once: true });
        reader.onExit = () => finish(lastBytes > this.#memoryBytes * 0.75
          ? { status: "memory", detail: "The file needed more memory than the reader may use." }
          : { status: "ended-reader", detail: "The index reader stopped while reading the file." });
        reader.onMessage = (message) => {
          if (message.id !== id) return;
          if (message.type === "progress") { armInactivity(); return; }
          this.#enginesRead(message.engines);
          if (message.type === "page") { armInactivity(); extra.onPage?.(message); return; }
          if (message.type === "read") {
            const result = readResult(message.result);
            finish(result ? { status: "read", result } : { status: "retry", detail: "The index reader answered with a malformed result." });
            return;
          }
          if (message.type === "failed") {
            // The words are the host's own, chosen by the code; the reader's text is never used.
            const detail = readerFailureText(message.code, message.facts);
            const reason = message.reason;
            if (reason === "out-of-memory") { endWith({ status: "memory", detail }); return; }
            // The reader ends itself after this: the next file waits for it.
            if (reason === "no-recognition") {
              // Recognition's engine would not start: the app's fault, never a file's. Every file waits
              // untouched, recognition is paused (five minutes, doubling to an hour; the pause is not kept across launches).
              this.#recognitionFaults++;
              this.#recognitionPausedUntil = Date.now() + Math.min(60 * 60_000, this.#recognitionPauseMs * 2 ** (this.#recognitionFaults - 1));
              this.#recognitionFault = { engine: checkedFacts(message.facts).engine ?? null, text: detail };
              this.#failed(detail);
              endWith({ status: "unavailable", detail, resumesAt: this.#recognitionPausedUntil });
              return;
            }
            // The host's copy went missing: not the file's fault, made again later.
            if (reason === "no-copy") { finish({ status: "unavailable", detail, resumesAt: Date.now() + 5_000 }); return; }
            // An engine that started and failed on this file: the file's, by its own retry rules; nothing else pauses.
            if (reason === "recognition-failed") { finish({ status: "retry", detail }); return; }
            finish(reason === "unreadable" ? { status: "unreadable", detail }
              : reason === "too-large" ? { status: "too-large", detail }
              : { status: "retry", detail });
          }
        };
        reader.process.setActive?.(true);
        reader.process.send({
          type: "read", id, kind: request.kind, mode: request.kind === "pdf" ? request.mode : "picture",
          ...(request.kind === "pdf" && request.mode === "pages" ? { pages: request.pages.slice(0, indexReaderBounds.maxRecognizedPages) } : {}),
          ...(request.kind === "pdf" && request.path !== undefined ? { path: request.path } : { bytes: request.bytes }),
          paced: recognizing && this.#paced(),
          ...(this.#limits || extra.recognitionFileMs !== undefined ? { limits: { ...this.#limits, ...(extra.recognitionFileMs !== undefined ? { recognitionFileMs: Math.max(1, Math.min(fileMs, this.#limits?.recognitionFileMs ?? Infinity)) } : {}) } } : {}),
        });
      });
    } finally {
      if (ended) await this.#stoppedGone();
      this.#armIdle();
    }
  }

  #ensure(signal?: AbortSignal): Promise<RunningReader> {
    const existing = this.#reader;
    if (existing) return existing.ready.then(() => existing);
    // PDF.js's heap is bounded; pixels and the recognition model live outside it, bounded by the host's memory check.
    const process = this.#launcher(this.#entry, { serviceName: "AmpleFile Index Reader", heapMb: readerHeapMb, exposeGc: true });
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
        // The one folder whose copies it may read, before anything else.
        process.send({ type: "configure", copies: readerCopiesDir() });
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

/** The host's words for a reader that would not start: its own fixed messages, or safe facts of anything else. */
const startMessages = new Set(["The index reader did not start in time.", "The index reader stopped while starting."]);
function startFailureText(error: unknown): string {
  const text = (error as Error)?.message;
  return typeof text === "string" && startMessages.has(text) ? text : failureText("The index reader could not start.", errorFacts(error));
}

/** A reader's answer, checked: anything malformed or past the reader's own bounds is not used. */
function readResult(raw: unknown): ReaderResult | null {
  if (!raw || typeof raw !== "object") return null;
  const value = raw as Record<string, unknown>;
  const maxPages = indexReaderBounds.maxPdfPages;
  const count = (key: string, max: number, required = true) => {
    const item = value[key];
    if (item === undefined && !required) return 0;
    return typeof item === "number" && Number.isInteger(item) && item >= 0 && item <= max ? item : null;
  };
  const pageCount = typeof value.pageCount === "number" && Number.isInteger(value.pageCount) && value.pageCount >= 0 ? value.pageCount : null;
  const recognized = count("recognized", maxPages);
  const withoutText = count("withoutText", maxPages);
  const skipped = count("skipped", maxPages);
  const blank = count("blank", maxPages, false);
  if (pageCount === null || recognized === null || withoutText === null || skipped === null || blank === null) return null;
  if (!Array.isArray(value.pages) || value.pages.length > maxPages) return null;
  const pages: ReaderResult["pages"] = [];
  let characters = 0;
  for (const item of value.pages) {
    if (!item || typeof item !== "object") return null;
    const page = (item as Record<string, unknown>).page;
    const text = (item as Record<string, unknown>).text;
    if (typeof page !== "number" || !Number.isInteger(page) || page < 1 || page > maxPages || typeof text !== "string") return null;
    characters += text.length;
    if (text.length > indexReaderBounds.maxPageCharacters || characters > indexReaderBounds.maxFileCharacters) return null;
    pages.push({ page, text, ...((item as Record<string, unknown>).recognized === true ? { recognized: true as const } : {}) });
  }
  const pageList = (key: string) => {
    const item = value[key];
    if (item === undefined) return [];
    if (!Array.isArray(item) || item.length > maxPages) return null;
    return item.filter((page): page is number => typeof page === "number" && Number.isInteger(page) && page >= 1 && page <= maxPages);
  };
  const needsRecognition = pageList("needsRecognition");
  const mayNeedRecognition = pageList("mayNeedRecognition");
  const unread = pageList("unread");
  if (!needsRecognition || !mayNeedRecognition || !unread) return null;
  const languages = Array.isArray(value.languages) ? value.languages.filter((item): item is string => typeof item === "string").map((item) => item.slice(0, 40)).slice(0, 4) : [];
  return { pageCount, pages, needsRecognition, mayNeedRecognition, recognized, withoutText, skipped, blank, unread, truncated: value.truncated === true, languages };
}

/** The reader the index uses: recognition on unless `AMPLEFILE_INDEX_RECOGNITION=off`. */
export function createDefaultIndexReader(options: IndexReaderOptions = {}): IndexDocumentReader {
  return new IndexReader(options);
}
