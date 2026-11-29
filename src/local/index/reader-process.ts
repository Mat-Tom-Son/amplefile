/**
 * The index reader process (docs/index-and-recall.md): reads PDFs with PDF.js
 * and recognizes the text of pictures and scanned pages with tesseract.js,
 * out of the host.
 *
 * PDF parsing, page rendering, picture decoding, and recognition are untrusted
 * input and heavy work, so none of it runs in the app: a file that makes PDF.js
 * hang, a picture that would take gigabytes to decode, or a crash in a decoder
 * ends this process, never the host. The host (reader.ts) owns every decision
 * (when to start it, deadlines, its memory, what a failure means) and hands it
 * the bytes it read, so this process opens no file of the person's and holds
 * nothing that could keep a drive from ejecting.
 *
 * A watchdog thread of its own ends the process when its parent goes away or
 * its memory passes a backstop, even while the main thread is stuck in a
 * PDF's content (`startWatchdog`).
 *
 * It never uses the network (reader-network.ts): PDF.js reads its fonts and
 * decoders from its own package, and recognition reads only the bundled
 * language models (reader-recognition-thread.ts).
 *
 * Messages, host to reader:
 *   { type: "configure", copies }   (once, first: the only folder whose copies `path` may name)
 *   { type: "read", id, kind: "pdf" | "image", mode: "text" | "pages", pages?, bytes | path, paced, workers, limits? }
 *     `path` is the host's private copy of a PDF (reader-copies.ts), read here.
 *     kind "pdf", mode "text": every page's text layer, and the pages whose
 *       text layer is short or a stamp's worth (candidates for recognition);
 *     kind "pdf", mode "pages": recognize the pages listed (only those);
 *     kind "image": recognize the picture.
 * Reader to host:
 *   { type: "ready", heapLimit, processType }
 *   { type: "progress", id, done, total }
 *   { type: "page", id, page, outcome, text?, language?, engineRan? }   (mode "pages": each page as it is done)
 *   { type: "read", id, result, engineRan? }
 *   { type: "failed", id, reason: "unreadable" | "too-large" | "timed-out" | "no-recognition" | "recognition-failed" | "out-of-memory" | "no-copy" | "reader-error", code, facts?, engineRan? }
 *     `code` names a fixed message and `facts` holds only safe facts
 *     (failure-facts.ts): never a library's message, which can quote the file.
 *     `engineRan`: recognition's engine read pixels in this request.
 *     "no-recognition" is an engine that would not start (the app's fault);
 *     "recognition-failed" an engine that started and failed on this file.
 *     After "no-recognition" or "out-of-memory" the process ends; the host
 *     waits for that before it reads the next file.
 */

import { lstat, readFile, realpath } from "node:fs/promises";
import { createRequire } from "node:module";
import { setPriority } from "node:os";
import { basename, dirname, isAbsolute, join } from "node:path";
import { fileURLToPath } from "node:url";
import { getHeapStatistics } from "node:v8";
import { Worker } from "node:worker_threads";

import { readImageHeader } from "../image-header.js";
import { firstLookFindsText, indexReaderBounds as bounds, keptReading, looksGerman, readerCopyName, recognitionLanguages, shoutedLines } from "./reader-bounds.js";
import { errorFacts, readerFailureMessages, type FailureFacts, type ReaderFailureCode } from "./failure-facts.js";
import { blockNetwork, endThreadWatch, watchNextThread } from "./reader-network.js";
import { grayFromPdfImage, grayFromRgba, keepRows, paperAndMarks, pgm, textRows, turnGray, type DecodedPdfImage, type GrayPixels } from "./reader-pictures.js";

type Message = Record<string, unknown>;

interface ParentPort {
  postMessage(message: unknown): void;
  on(event: "message", listener: (event: { data: unknown }) => void): void;
}

const startingProcessType = (process as unknown as { type?: string }).type ?? null;
startWatchdog();
const recognitionThread = fileURLToPath(new URL(`./reader-recognition-thread.${import.meta.url.endsWith(".ts") ? "ts" : "js"}`, import.meta.url));
blockNetwork({ allowedWorkers: [recognitionThread] });

const parentPort = (process as unknown as { parentPort?: ParentPort }).parentPort;
const send = (message: Message): void => {
  if (parentPort) parentPort.postMessage(message);
  else if (process.connected) process.send?.(message);
};

// PDF.js and tesseract.js report damaged files on the console; those reports are not the app's.
for (const method of ["log", "info", "warn", "error", "debug"] as const) console[method] = () => undefined;

const require = createRequire(import.meta.url);
const canvas = require("@napi-rs/canvas") as typeof import("@napi-rs/canvas");
const pdfRoot = dirname(require.resolve("pdfjs-dist/package.json"));
type PdfJs = typeof import("pdfjs-dist/legacy/build/pdf.mjs");
let pdfjs: PdfJs | null = null;

/** One page of a read file: its text layer, or what recognition read from its picture. */
export interface ReaderPage {
  page: number;
  text: string;
  recognized?: true;
}

export interface ReaderResult {
  pageCount: number;
  pages: ReaderPage[];
  /** Mode "text": pages whose text layer is short, candidates for recognition (their text layer is in `pages` too). */
  needsRecognition: number[];
  /** Mode "text": pages with a stamp's worth of text, recognized only if a picture covers them (decided when they are recognized). */
  mayNeedRecognition: number[];
  /** Pages (or a picture) whose recognized text was kept. */
  recognized: number;
  /** Pages (or a picture) looked at that gave no text the model was confident of, within their time. */
  withoutText: number;
  /** Pages not read for their size: a picture past the bound PDF.js decodes, or a page a fresh reader could not hold in memory. */
  skipped: number;
  /** Pages too nearly blank to recognize (their text layer, if any, stands). */
  blank: number;
  /** Mode "pages": pages listed and not tried, as the file's time ran out; they wait for the next time. */
  unread: number[];
  /** Pages past the page bound, or text past the character bounds, were left out. */
  truncated: boolean;
  /** Languages that read the kept pages (`eng+spa+deu`, `deu+spa+eng`, `jpn`). */
  languages: string[];
}

/** A failure the host is told of by code and safe facts only (failure-facts.ts): never a library's own message. */
class ReadFailure extends Error {
  constructor(readonly reason: "unreadable" | "too-large" | "timed-out" | "no-recognition" | "recognition-failed" | "out-of-memory", readonly code: ReaderFailureCode, readonly facts: FailureFacts = {}) { super(readerFailureMessages[code]); }
}

/** A recognition thread that would not start, by safe facts. */
class StartFailure extends Error {
  constructor(readonly facts: FailureFacts) { super(readerFailureMessages["recognition-start"]); }
}

/** Whether recognition's engine read pixels during this request (proof it works, for the host). */
let engineRan = false;

// ---------------------------------------------------------------------------
// The watchdog: a thread of its own, so it runs while the main thread is busy.

function startWatchdog(): void {
  const source = `
const { workerData } = require("node:worker_threads");
setInterval(() => {
  if (process.ppid !== workerData.parent || process.memoryUsage.rss() > workerData.limit) process.kill(process.pid, "SIGKILL");
}, 100);`;
  try {
    const watchdog = new Worker(source, { eval: true, workerData: { parent: process.ppid, limit: bounds.memoryBackstopBytes }, resourceLimits: { maxOldGenerationSizeMb: 16, maxYoungGenerationSizeMb: 4 } });
    watchdog.unref();
    watchdog.on("error", () => undefined);
  } catch { /* Without it, the host's own checks still end the reader. */ }
}

// ---------------------------------------------------------------------------
// Recognition

interface TesseractWorker {
  recognize(image: Buffer, options?: Record<string, unknown>, output?: Record<string, boolean>): Promise<{ data: { text: string; confidence: number } }>;
  setParameters(parameters: Record<string, string>): Promise<unknown>;
  terminate(): Promise<unknown>;
}

/**
 * How recognition separates ink from paper: over the whole picture (Otsu,
 * Tesseract's default), or around each pixel (Sauvola), for a picture in
 * uneven light, where one threshold for the whole loses the shaded side
 * (measured: a page shaded from 110 to 245 gray lost three fifths of each
 * line with the first, and read whole with the second at the same speed).
 */
type Binarization = "whole" | "local";
let binarization: Binarization = "whole";

/** Recognition threads by lane and languages; a thread stopped mid-page is replaced by a fresh one. */
const threads = new Map<string, Promise<TesseractWorker>>();

function startWorker(languages: readonly string[], local: boolean): Promise<TesseractWorker> {
  const tesseract = require("tesseract.js") as { createWorker: (languages: string[], oem: number, options: Record<string, unknown>) => Promise<TesseractWorker>; OEM: { LSTM_ONLY: number } };
  // `langPath` is only a name here: the recognition thread reads the bundled
  // model of each language and nothing else. No cache is written.
  // tesseract.js reports a failed start (a language that would not load) to
  // its error handler and leaves the worker's promise waiting for ever: the
  // handler fails the start here, and a start has a time limit.
  // Each start watches its own thread, so of two starting at once neither is blamed for the other.
  let failed!: (error: StartFailure) => void;
  const failure = new Promise<never>((_, reject) => { failed = reject; });
  const watch = watchNextThread((state) => failed(new StartFailure({ ...errorFacts(state.error), thread: "failed" })));
  let created: Promise<TesseractWorker>;
  try {
    created = tesseract.createWorker([...languages], tesseract.OEM.LSTM_ONLY, {
      workerPath: recognitionThread, langPath: "bundled", cacheMethod: "none", gzip: true, logger: () => undefined,
      errorHandler: (error: unknown) => failed(new StartFailure({ ...errorFacts(error), thread: watch.state })),
    });
  } finally {
    endThreadWatch();
  }
  let timer: NodeJS.Timeout | undefined;
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new StartFailure({ seconds: workerStartMs / 1000, thread: watch.state, ...(watch.exitCode !== undefined ? { exitCode: watch.exitCode } : {}) })), workerStartMs);
  });
  const started = Promise.race([created, failure, late]).finally(() => clearTimeout(timer));
  const worker = (local ? started.then(async (ready) => { await ready.setParameters({ thresholding_method: "2" }); return ready; }) : started)
    // Whatever kept it from starting is said only as safe facts (docs/index-and-recall.md).
    .catch((error: unknown) => { throw error instanceof StartFailure ? error : new StartFailure({ ...errorFacts(error), thread: watch.state }); });
  worker.catch(() => undefined);
  return worker;
}

/** A recognition thread has this long to load its languages. */
const workerStartMs = 30_000;

/** The Latin models English first, the same German first, or Japanese. */
type Script = "latin" | "german" | "other";

function languagesOf(script: Script): readonly string[] {
  return script === "latin" ? recognitionLanguages.latin : script === "german" ? recognitionLanguages.german : recognitionLanguages.other;
}

function thread(script: Script, lane: number): { key: string; worker: Promise<TesseractWorker> } {
  const key = `${script === "other" ? "other" : `${script}:${lane}`}:${binarization}`;
  let worker = threads.get(key);
  if (!worker) { worker = startWorker(languagesOf(script), binarization === "local"); threads.set(key, worker); }
  return { key, worker };
}

/** Ends a thread that ran past its time (wasm stops at once); the next page gets a fresh one. */
function stopThread(key: string): void {
  const worker = threads.get(key);
  threads.delete(key);
  void worker?.then((ready) => ready.terminate()).catch(() => undefined);
}

/** One reading of gray pixels, or "late" when it ran past `ms` (the thread is then ended). */
async function recognizeOnce(script: Script, lane: number, gray: GrayPixels, ms: number): Promise<{ text: string; confidence: number } | "late"> {
  if (ms <= 0) return "late";
  const { key, worker } = thread(script, lane);
  let ready: TesseractWorker;
  // A start that failed is the engine's, never the file's: the host pauses recognition and charges no file.
  try { ready = await worker; } catch (error) { threads.delete(key); throw new ReadFailure("no-recognition", "recognition-start", error instanceof StartFailure ? error.facts : errorFacts(error)); }
  let timer: NodeJS.Timeout | undefined;
  try {
    const answer = await Promise.race([
      ready.recognize(pgm(gray), {}, { text: true }),
      new Promise<"late">((resolve) => { timer = setTimeout(() => resolve("late"), ms); }),
    ]).catch((error: unknown) => {
      // An engine that started and then failed on these pixels: this file's failure, tried again by
      // the file's own rules; it pauses nothing else. The thread is replaced for the next page.
      stopThread(key);
      throw new ReadFailure("recognition-failed", "recognition-failed", errorFacts(error));
    });
    if (answer === "late") { stopThread(key); return "late"; }
    engineRan = true;
    return { text: String(answer.data.text ?? ""), confidence: Number(answer.data.confidence) || 0 };
  } finally {
    clearTimeout(timer);
  }
}

const words = (text: string) => text.split(/\s+/u).filter((word) => /\p{L}/u.test(word) && word.replace(/[^\p{L}\p{N}]/gu, "").length >= 3).length;

/** A confident reading's kept text, or null. */
function usable(reading: { text: string; confidence: number }): string | null {
  return reading.confidence >= bounds.minConfidence ? keptReading(reading.text) : null;
}

type Canvas = import("@napi-rs/canvas").Canvas;
type Turn = 0 | 90 | 180 | 270;

/**
 * Reads gray pixels' text, within `until` (a `performance.now()` time): first
 * in the script that read this file's last page (Latin, English first, to
 * begin with); a reading that looks German is read again German first, which
 * keeps umlauts; when nothing is usable but it looks like text turned on its
 * side or upside down, the three right-angle turns; when it has many words but
 * is not usable, Japanese. Null when nothing is usable, "late" when the time
 * ran out first.
 */
async function recognizeGray(gray: GrayPixels, lane: number, hint: { script: Script }, until: number, options: { turns: boolean }): Promise<{ text: string; language: string } | null | "late"> {
  const found = (text: string, script: Script) => ({ text: joinCjk(text).slice(0, bounds.maxPageCharacters), language: languagesOf(script).join("+") });
  // Lines in capitals in a reading in small letters are headings, or Japanese read as Latin: the page is read
  // in Japanese to tell which. With Japanese text there, those lines go and the Japanese is added.
  const withOtherScript = async (text: string, script: Script): Promise<{ text: string; language: string }> => {
    const shouted = shoutedLines(text);
    if (!shouted.length || script === "other") return found(text, script);
    const reading = await recognizeOnce("other", lane, gray, until - performance.now());
    const japanese = reading === "late" ? "" : joinCjk(reading.text).split("\n").filter((line) => (line.match(cjkCharacter) ?? []).length >= 4).join("\n");
    if ((japanese.match(cjkCharacter) ?? []).length < 10) return found(text, script);
    const latin = text.split("\n").filter((_, index) => !shouted.includes(index)).join("\n");
    return { text: `${latin}\n${japanese}`.slice(0, bounds.maxPageCharacters), language: `${languagesOf(script).join("+")}, ${languagesOf("other").join("+")}` };
  };
  const first = await recognizeOnce(hint.script, lane, gray, until - performance.now());
  if (first === "late") return "late";
  const kept = usable(first);
  if (hint.script === "latin" && looksGerman(kept ?? first.text)) {
    const again = await recognizeOnce("german", lane, gray, until - performance.now());
    const german = again === "late" ? null : usable(again);
    if (german) { hint.script = "german"; return withOtherScript(german, "german"); }
  }
  if (kept) return withOtherScript(kept, hint.script);
  const firstWords = words(first.text);
  // A page turned on its side or upside down reads as a few shaky words.
  if (options.turns && hint.script !== "other" && first.confidence >= 30 && firstWords >= 5) {
    for (const turn of [90, 270, 180] as const) {
      const reading = await recognizeOnce(hint.script, lane, turnGray(gray, turn), until - performance.now());
      if (reading === "late") return "late";
      const turned = usable(reading);
      if (turned) return found(turned, hint.script);
    }
  }
  // Another script read as this one comes back as many low-confidence words; a photograph as a few.
  if (firstWords >= 10) {
    const other: Script = hint.script === "other" ? "latin" : "other";
    const reading = await recognizeOnce(other, lane, gray, until - performance.now());
    if (reading === "late") return "late";
    const text = usable(reading);
    if (text) { hint.script = other; return found(text, other); }
  }
  return null;
}

const cjk = "\\p{Script=Han}\\p{Script=Hiragana}\\p{Script=Katakana}ー、。「」・";
const cjkCharacter = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]/gu;
const cjkSpace = new RegExp(`(?<=[${cjk}]) +(?=[${cjk}])`, "gu");

/** Recognition puts a space between Japanese characters; the text itself has none, and search would not find a word split by them. */
function joinCjk(text: string): string {
  return text.replace(cjkSpace, "");
}

/**
 * A drawing's gray pixels. Read back once and the drawing dropped: the
 * canvas library's read-back is freed by a collection, which the reader runs
 * after a turn of its event loop between pages (`settle`).
 */
function grayOf(surface: Canvas): GrayPixels {
  const rgba = surface.getContext("2d").getImageData(0, 0, surface.width, surface.height).data;
  return grayFromRgba(rgba, surface.width, surface.height);
}

/** The share of a small drawing that is ink: any darkening counts, as a thin stroke drawn small is gray, not black. */
function inkShare(gray: GrayPixels): number {
  let ink = 0;
  for (const value of gray.data) if (value < 200) ink++;
  return ink / Math.max(1, gray.data.length);
}

/** Pixels of the copy in which very large letters are looked for, when none were found in the first look's. */
const largeLetterPixels = 100_000;

/** Pixels of the small drawing whose ink is measured. */
const inkPixels = 200_000;

/**
 * A turn of the event loop and a full collection, between pages and
 * pictures: a page's pixels are held by buffers the collector does not weigh,
 * and are freed only by a collection after the work that read them has
 * returned. Without both, a long scan's pages pile up (measured: flat over 40
 * pages with them, 15 MB more a page without).
 */
async function settle(): Promise<void> {
  await new Promise((resolve) => setImmediate(resolve));
  (globalThis as { gc?: () => void }).gc?.();
}

/** The reader's own check, around each page: the host reads its memory four times a second as well. */
function checkMemory(): void {
  if (process.memoryUsage.rss() > bounds.memoryBytes) throw new ReadFailure("out-of-memory", "out-of-memory");
}

async function pace(startedAt: number, paced: boolean): Promise<void> {
  // On battery, recognition runs at most half the time: it rests as long as it worked.
  if (!paced) return;
  const worked = Math.min(10_000, performance.now() - startedAt);
  await new Promise((resolve) => setTimeout(resolve, worked));
}

/** Letters and digits in a text: what makes it text at all. */
function telling(text: string): number {
  return text.match(/[\p{L}\p{N}]/gu)?.length ?? 0;
}

// ---------------------------------------------------------------------------
// PDF

async function loadPdfJs(): Promise<PdfJs> {
  // PDF.js takes an Electron process other than the main one for a browser
  // page, and then wants a web worker, `fetch`, and a DOM canvas. This utility
  // process is Node: its fonts, character maps, and canvases come from the
  // file system and the bundled canvas library, as in Node itself and in the
  // main process. Set here only, after the network guard has taken Electron's
  // modules, and nothing else in this process reads `process.type`.
  const versions = process.versions as Record<string, string | undefined>;
  if (versions.electron && (process as unknown as { type?: string }).type !== "browser") {
    Object.defineProperty(process, "type", { value: "browser", configurable: true, enumerable: true, writable: true });
  }
  return pdfjs ??= await import("pdfjs-dist/legacy/build/pdf.mjs");
}

/**
 * Pages whose drawing left out a picture past `maxPdfImagePixels`. PDF.js
 * says so only as a warning (and draws nothing in its place), so the reader
 * hears its warnings and marks the page whose drawing operators are being
 * read at that moment (one page at a time, `oneAtATime`).
 */
const drawing = new Set<number>();
const leftOut = new Set<number>();
console.warn = (...args: unknown[]) => {
  if (String(args[0] ?? "").includes("Image exceeded maximum allowed size")) for (const page of drawing) leftOut.add(page);
};

let operatorTurn: Promise<unknown> = Promise.resolve();

/** Runs `work` after any earlier one has finished: the reader's lanes take turns at it. */
function oneAtATime<T>(work: () => Promise<T>): Promise<T> {
  const run = operatorTurn.then(work, work);
  operatorTurn = run.catch(() => undefined);
  return run;
}

async function openPdf(bytes: Uint8Array) {
  const library = await loadPdfJs();
  const loading = library.getDocument({
    data: bytes,
    standardFontDataUrl: `${join(pdfRoot, "standard_fonts")}/`,
    cMapUrl: `${join(pdfRoot, "cmaps")}/`,
    cMapPacked: true,
    wasmUrl: `${join(pdfRoot, "wasm")}/`,
    useSystemFonts: false,
    useWorkerFetch: false,
    enableXfa: false,
    isOffscreenCanvasSupported: false,
    maxImageSize: bounds.maxPdfImagePixels,
    stopAtErrors: false,
    // Warnings, so a picture left out for its size is heard (above); nothing else is reported.
    verbosity: 1,
  });
  try {
    return { loading, document: await loading.promise };
  } catch (error) {
    await loading.destroy().catch(() => undefined);
    throw ((error as { name?: string }).name === "PasswordException" ? new ReadFailure("unreadable", "pdf-password") : new ReadFailure("unreadable", "pdf-unreadable", errorFacts(error)));
  }
}

/**
 * How much of a page its pictures cover (0 to 1), and whether it draws one at
 * all, from its drawing operators: each picture is the unit square under the
 * transform in force where it is painted.
 */
function pictureCover(library: PdfJs, operators: { fnArray: number[]; argsArray: unknown[] }, pageArea: number): { cover: number; drawsPicture: boolean; only: { id: string; matrix: number[] } | null } {
  const ops = library.OPS as unknown as Record<string, number>;
  const pictures = new Set(["paintImageXObject", "paintInlineImageXObject", "paintImageMaskXObject", "paintImageXObjectRepeat", "paintInlineImageXObjectGroup", "paintImageMaskXObjectGroup", "paintImageMaskXObjectRepeat", "paintSolidColorImageMask"]
    .map((name) => ops[name]).filter((value): value is number => typeof value === "number"));
  type Matrix = [number, number, number, number, number, number];
  const multiply = (m: Matrix, n: readonly number[]): Matrix => [
    m[0] * n[0]! + m[2] * n[1]!, m[1] * n[0]! + m[3] * n[1]!,
    m[0] * n[2]! + m[2] * n[3]!, m[1] * n[2]! + m[3] * n[3]!,
    m[0] * n[4]! + m[2] * n[5]! + m[4], m[1] * n[4]! + m[3] * n[5]! + m[5],
  ];
  const stack: Matrix[] = [];
  let ctm: Matrix = [1, 0, 0, 1, 0, 0];
  let covered = 0;
  let drawsPicture = false;
  let count = 0;
  let only: { id: string; matrix: number[] } | null = null;
  const isMatrix = (value: unknown): value is number[] => Array.isArray(value) && value.length === 6 && value.every((item) => typeof item === "number" && Number.isFinite(item));
  operators.fnArray.forEach((operator, index) => {
    const args = operators.argsArray[index] as unknown[] | null;
    if (operator === ops.save) stack.push(ctm);
    else if (operator === ops.restore) ctm = stack.pop() ?? ctm;
    else if (operator === ops.transform && args && args.length === 6 && args.every((item) => typeof item === "number")) ctm = multiply(ctm, args as number[]);
    else if (operator === ops.paintFormXObjectBegin) { stack.push(ctm); if (args && isMatrix(args[0])) ctm = multiply(ctm, args[0]); }
    else if (operator === ops.paintFormXObjectEnd) ctm = stack.pop() ?? ctm;
    else if (pictures.has(operator)) {
      drawsPicture = true;
      count++;
      only = operator === ops.paintImageXObject && args && typeof args[0] === "string" ? { id: args[0], matrix: [...ctm] } : null;
      const xs = [ctm[4], ctm[0] + ctm[4], ctm[2] + ctm[4], ctm[0] + ctm[2] + ctm[4]];
      const ys = [ctm[5], ctm[1] + ctm[5], ctm[3] + ctm[5], ctm[1] + ctm[3] + ctm[5]];
      covered += (Math.max(...xs) - Math.min(...xs)) * (Math.max(...ys) - Math.min(...ys));
    }
  });
  return { cover: pageArea > 0 ? Math.min(1, covered / pageArea) : 0, drawsPicture, only: count === 1 ? only : null };
}

/**
 * Every page's text layer; the pages whose text layer is short (candidates
 * for recognition: little or none, `needsRecognition`), and those with a
 * stamp's worth of text (`mayNeedRecognition`: read only if a picture covers
 * them, which is decided when they are recognized).
 */
async function readPdfText(bytes: Uint8Array): Promise<ReaderResult> {
  const { loading, document } = await openPdf(bytes);
  try {
    const textDeadline = performance.now() + limits.textFileMs;
    const pageCount = document.numPages;
    const readable = Math.min(pageCount, bounds.maxPdfPages);
    let truncated = pageCount > readable;
    let characters = 0;
    const pages: ReaderPage[] = [];
    const needsRecognition: number[] = [];
    const mayNeedRecognition: number[] = [];
    for (let number = 1; number <= readable; number++) {
      if (performance.now() > textDeadline) throw new ReadFailure("timed-out", "pdf-text-slow");
      checkMemory();
      const page = await document.getPage(number);
      let text = "";
      try {
        const content = await page.getTextContent();
        for (const item of content.items) {
          if (!("str" in item)) continue;
          text += item.str;
          if (item.hasEOL) text += "\n";
          if (text.length >= bounds.maxPageCharacters) { truncated = true; text = text.slice(0, bounds.maxPageCharacters); break; }
        }
      } finally {
        page.cleanup();
      }
      checkMemory();
      const letters = telling(text);
      if (letters < bounds.minTextLayerCharacters) needsRecognition.push(number);
      else if (letters < bounds.maxStampCharacters) mayNeedRecognition.push(number);
      if (!text.trim()) continue;
      if (characters + text.length > bounds.maxFileCharacters) { truncated = true; break; }
      characters += text.length;
      pages.push({ page: number, text });
    }
    return { ...emptyResult(pageCount), pages, needsRecognition, mayNeedRecognition, truncated };
  } finally {
    await loading.destroy().catch(() => undefined);
    await settle();
  }
}

/**
 * The gray pixels of a page that is one picture, from the picture PDF.js
 * decoded: at the page's rendering resolution (or the recognition bound), as
 * the page shows it (flipped, and turned by the page's rotation). Null when the
 * picture is drawn turned, or is not to be had as pixels: the page is then
 * drawn as any other.
 */
async function scanGray(page: { rotate: number; objs: { get(id: string, callback: (value: unknown) => void): unknown }; commonObjs: { get(id: string, callback: (value: unknown) => void): unknown } }, only: { id: string; matrix: number[] }, unit: { width: number; height: number }): Promise<GrayPixels | null> {
  const [a, b, c, d] = only.matrix as [number, number, number, number];
  if (Math.abs(b) > 1e-6 * Math.abs(a) || Math.abs(c) > 1e-6 * Math.abs(d)) return null;
  const store = only.id.startsWith("g_") ? page.commonObjs : page.objs;
  let timer: NodeJS.Timeout | undefined;
  const image = await Promise.race([
    new Promise<unknown>((resolve) => { try { store.get(only.id, resolve); } catch { resolve(null); } }),
    new Promise<null>((resolve) => { timer = setTimeout(() => resolve(null), 5_000); }),
  ]).finally(() => clearTimeout(timer));
  const decoded = image as Partial<DecodedPdfImage> | null;
  if (!decoded || typeof decoded.width !== "number" || typeof decoded.height !== "number" || typeof decoded.kind !== "number" || !(decoded.data instanceof Uint8Array || decoded.data instanceof Uint8ClampedArray)) return null;
  const atDpi = Math.abs(unit.width * unit.height) * (bounds.renderDpi / 72) ** 2;
  const gray = grayFromPdfImage(decoded as DecodedPdfImage, Math.min(limits.maxRecognitionPixels, atDpi), { horizontal: a < 0, vertical: d < 0 });
  if (!gray) return null;
  const rotation = ((page.rotate % 360) + 360) % 360;
  return rotation === 90 || rotation === 180 || rotation === 270 ? turnGray(gray, rotation) : gray;
}

/** What became of one page in recognition, sent to the host as it is done. */
type PageOutcome = "recognized" | "withoutText" | "blank" | "tooLarge" | "notNeeded";

/**
 * Recognizes the listed pages, one at a time per lane, and sends each page's
 * outcome to the host as soon as it is done (so a reader that ends partway
 * loses nothing read). A page too nearly blank is not recognized; nor is a
 * page with a text layer of its own unless a picture covers it. At the file's
 * deadline the pages not yet tried are returned as `unread`.
 */
async function recognizePdfPages(id: unknown, bytes: Uint8Array, listed: readonly number[], options: { paced: boolean; workers: number }): Promise<ReaderResult> {
  const { loading, document } = await openPdf(bytes);
  const library = await loadPdfJs();
  try {
    const pageCount = document.numPages;
    const chosen = listed.filter((number) => number >= 1 && number <= Math.min(pageCount, bounds.maxPdfPages)).slice(0, limits.maxRecognizedPages);
    const result: ReaderResult = emptyResult(pageCount);
    const deadline = performance.now() + limits.recognitionFileMs;
    const hint = { script: "latin" as Script };
    const languages = new Set<string>();
    let characters = 0;
    let next = 0;
    /** Pages whose reading the file's time cut short. */
    const cut: number[] = [];
    const done = (number: number, outcome: PageOutcome, reading?: { text: string; language: string }) => {
      if (outcome === "recognized") result.recognized++;
      else if (outcome === "withoutText") result.withoutText++;
      else if (outcome === "blank") result.blank++;
      else if (outcome === "tooLarge") result.skipped++;
      send({ type: "page", id, page: number, outcome, ...(reading ? { text: reading.text, language: reading.language } : {}), ...(engineRan ? { engineRan: true } : {}) });
    };
    const lane = async (laneNumber: number) => {
      while (next < chosen.length) {
        if (performance.now() > deadline) return;
        const number = chosen[next++]!;
        checkMemory();
        const startedAt = performance.now();
        const page = await document.getPage(number);
        try {
          let letters = 0;
          try {
            const content = await page.getTextContent();
            letters = telling(content.items.map((item) => ("str" in item ? item.str : "")).join(""));
          } catch { letters = 0; }
          const unit = page.getViewport({ scale: 1 });
          // One page's drawing operators at a time, so a picture left out is heard as this page's, not a neighbour's.
          const operators = await oneAtATime(async () => {
            drawing.add(number);
            try { return await page.getOperatorList().catch(() => null); } finally { drawing.delete(number); }
          });
          const { cover, drawsPicture, only } = operators ? pictureCover(library, operators, Math.abs(unit.width * unit.height)) : { cover: 0, drawsPicture: false, only: null };
          checkMemory();
          // A page that is one picture (a scan): its decoded pixels, scaled down here, rather than
          // a drawing of them (PDF.js scales a large picture slowly, through canvases of its size).
          const scan = only && cover >= 0.9 ? await scanGray(page, only, unit) : null;
          const render = async (pixels: number) => {
            let scale = bounds.renderDpi / 72;
            const area = unit.width * unit.height * scale * scale;
            if (area > pixels) scale *= Math.sqrt(pixels / area);
            const viewport = page.getViewport({ scale });
            const surface = canvas.createCanvas(Math.max(1, Math.floor(viewport.width)), Math.max(1, Math.floor(viewport.height)));
            const context = surface.getContext("2d");
            context.fillStyle = "#ffffff";
            context.fillRect(0, 0, surface.width, surface.height);
            checkMemory();
            await page.render({ canvas: null, canvasContext: context as unknown as CanvasRenderingContext2D, viewport }).promise;
            checkMemory();
            return grayOf(surface);
          };
          const drawable = unit.width * unit.height > 0 && Number.isFinite(unit.width * unit.height);
          const recognize = async () => {
            const pageEnds = performance.now() + limits.pageMs;
            const reading = await recognizeGray(scan ?? await render(limits.maxRecognitionPixels), laneNumber, hint, Math.min(deadline, pageEnds), { turns: true });
            // Cut off by the file's time, not its own: not tried, so it waits for the next time.
            if (reading === "late" && deadline < pageEnds) { cut.push(number); return; }
            if (reading && reading !== "late" && characters + reading.text.length <= bounds.maxFileCharacters) {
              characters += reading.text.length;
              result.pages.push({ page: number, text: reading.text, recognized: true });
              languages.add(reading.language);
              done(number, "recognized", reading);
            } else {
              if (reading && reading !== "late") result.truncated = true;
              done(number, "withoutText");
            }
          };
          if (letters >= bounds.minTextLayerCharacters) {
            // A page with text of its own (a stamp, a header) over a scan: read when a picture covers it.
            if (cover >= bounds.minPictureCover) await recognize();
            else done(number, leftOut.has(number) ? "tooLarge" : "notNeeded");
          } else if (letters > 0 && !drawsPicture) {
            // A short text layer and no picture: a title page, "Appendix B". Its text layer stands.
            done(number, leftOut.has(number) ? "tooLarge" : "blank");
          } else {
            // Its ink first, from a small rendering: a blank page costs no full rendering and no recognition.
            const ink = scan ? inkShare(scan) : drawable ? inkShare(await render(inkPixels)) : 0;
            // Nothing drawn: blank, or a picture past the bound PDF.js decodes (not read for its size).
            if (ink < bounds.minInkShare) done(number, leftOut.has(number) ? "tooLarge" : "blank");
            else await recognize();
          }
        } finally {
          leftOut.delete(number);
          page.cleanup();
        }
        await settle();
        await pace(startedAt, options.paced);
      }
    };
    const lanes = Math.max(1, Math.min(2, Math.trunc(options.workers) || 1, chosen.length));
    await Promise.all(Array.from({ length: lanes }, (_, index) => lane(index)));
    // Pages the deadline left: they wait for the next time.
    result.unread = [...cut, ...chosen.slice(next)].sort((a, b) => a - b);
    result.pages.sort((a, b) => a.page - b.page);
    result.languages = [...languages];
    return result;
  } finally {
    await loading.destroy().catch(() => undefined);
    await settle();
  }
}

// ---------------------------------------------------------------------------
// Pictures

/**
 * A picture: its rows of text counted on a one-megapixel copy (a few
 * milliseconds); with too few, it holds no text this reader could read (most
 * photographs). Plainly a page or a screenshot, it is read in full at once;
 * otherwise the small copy is read briefly first, and only when that finds
 * text is it read in full. A picture that gives no text in its time gives
 * none for good (until it changes).
 */
async function readImage(id: unknown, bytes: Uint8Array, options: { paced: boolean }): Promise<ReaderResult> {
  // The format and the pixel count come from the header, before anything decodes.
  const header = readImageHeader(bytes);
  if (!header) throw new ReadFailure("unreadable", "picture-unknown");
  if (header.width > bounds.maxImageSide || header.height > bounds.maxImageSide || header.width * header.height > bounds.maxImagePixels) {
    throw new ReadFailure("too-large", "picture-too-many-pixels");
  }
  const startedAt = performance.now();
  const until = startedAt + limits.pictureMs;
  const nothing: ReaderResult = { ...emptyResult(1), withoutText: 1 };
  const image = new canvas.Image();
  let timer: NodeJS.Timeout | undefined;
  try {
    const decoded = await Promise.race([
      new Promise<boolean>((resolve, reject) => {
        image.onload = () => resolve(true);
        image.onerror = () => reject(new ReadFailure("unreadable", "picture-undecodable"));
        image.src = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
      }),
      new Promise<boolean>((resolve) => { timer = setTimeout(() => resolve(false), limits.pictureMs); }),
    ]);
    if (!decoded) return nothing;
  } finally {
    clearTimeout(timer);
  }
  checkMemory();
  // Upright by its orientation, which swaps width and height but not their product.
  const width = image.width;
  const height = image.height;
  if (!(width > 0 && height > 0) || width * height > bounds.maxImagePixels) throw new ReadFailure("unreadable", "picture-bad-size");
  const draw = (pixels: number): GrayPixels => {
    const scale = Math.min(1, Math.sqrt(pixels / (width * height)));
    const surface = canvas.createCanvas(Math.max(1, Math.floor(width * scale)), Math.max(1, Math.floor(height * scale)));
    const context = surface.getContext("2d");
    // A transparent picture's marks are read against white, like paper.
    context.fillStyle = "#ffffff";
    context.fillRect(0, 0, surface.width, surface.height);
    context.imageSmoothingEnabled = true;
    context.imageSmoothingQuality = "high";
    context.drawImage(image, 0, 0, surface.width, surface.height);
    return grayOf(surface);
  };
  const finish = async (reading: { text: string; language: string } | null): Promise<ReaderResult> => {
    await settle();
    await pace(startedAt, options.paced);
    send({ type: "progress", id, done: 1, total: 1 });
    return reading
      ? { ...nothing, pages: [{ page: 1, text: reading.text, recognized: true }], recognized: 1, withoutText: 0, languages: [reading.language] }
      : nothing;
  };
  const look = draw(bounds.firstLookPixels);
  const { paper, marks, uneven } = paperAndMarks(look);
  // No marks on its paper (a sky, a wall), or no rows of text: nothing to read.
  if (marks < bounds.minInkShare) return finish(null);
  // Rows across, or down (a page on its side): the way with more first, and the others when that finds nothing.
  const across = { ...textRows(look), turn: 0 as Turn };
  const down = { ...textRows(turnGray(look, 90)), turn: 90 as Turn };
  // A page on its side is read turned one way or the other: the same rows, either way up.
  const up = down.rows >= bounds.minTextRows ? { ...textRows(turnGray(look, 270)), turn: 270 as Turn } : { ...down, rows: 0 };
  // Many rows among far more letter-sized clutter (foliage, gravel, noise) are chance, not text.
  // Letters too large for the one-megapixel copy (a headline across a page) are looked for in a smaller one.
  const large = across.rows || down.rows ? null : { ...textRows(draw(largeLetterPixels)), turn: 0 as Turn };
  const ways = (large ? [large] : down.rows > 2 * across.rows ? [down, up, across] : [across, down, up])
    .filter((way) => way.rows >= bounds.minTextRows && !(way.rows >= bounds.plainTextRows && way.share < bounds.minRowShare));
  if (!ways.length) return finish(null);
  let chosen = ways[0]!;
  const whole = width * height <= bounds.firstLookPixels * 1.5;
  const plain = chosen.rows >= bounds.plainTextRows && paper >= bounds.plainPaperShare;
  if (!plain) {
    // The first look: only those rows, briefly, so clutter around them costs little.
    // Nothing like text there either way, and the picture gives none.
    let found = false;
    for (const way of ways) {
      const glance = await recognizeOnce("latin", 0, way.letters, Math.min(bounds.firstLookMs, until - performance.now()));
      if (glance !== "late" && firstLookFindsText(glance)) { chosen = way; found = true; break; }
    }
    if (!found) return finish(null);
  }
  checkMemory();
  let full = whole ? look : draw(limits.maxRecognitionPixels);
  if (chosen.turn) full = turnGray(full, chosen.turn);
  // Cluttered (most of its letter-sized marks outside rows, on no plain paper): its full reading keeps only
  // the rows the small copy showed, as the first look did. A page, a slide, or a screenshot is read whole.
  const cluttered = !plain && chosen.share < bounds.clutteredRowShare && paper < bounds.plainPaperShare;
  const unmasked = full;
  if (cluttered) full = keepRows(full, chosen.boxes, full.width / chosen.letters.width, chosen.paper);
  checkMemory();
  // In uneven light, ink is told from paper around each pixel rather than over the whole picture.
  binarization = uneven ? "local" : "whole";
  try {
    // A cluttered picture's text is short (a sign, a label): its full reading has less time.
    const ends = cluttered ? Math.min(until, performance.now() + bounds.clutteredMs) : until;
    let reading = await recognizeGray(full, 0, { script: "latin" }, ends, { turns: true });
    // Read as fragments (fewer than three words a row found, or none) with its rows alone or with ink told
    // around each pixel: read it again whole, with one threshold, in the same time, and keep the reading
    // with more words (a slide over a picture, an open book on a desk).
    if ((cluttered || uneven) && (reading === null || (reading !== "late" && readingWords(reading.text) < 3 * chosen.rows)) && performance.now() < ends) {
      binarization = "whole";
      const again = await recognizeGray(unmasked, 0, { script: "latin" }, ends, { turns: false });
      if (again && again !== "late" && (!reading || readingWords(again.text) > readingWords(reading.text))) reading = again;
    }
    return finish(reading === "late" ? null : reading);
  } finally {
    binarization = "whole";
  }
}

/** Words of three or more letters in a reading. */
function readingWords(text: string): number {
  return words(text);
}

function emptyResult(pageCount: number): ReaderResult {
  return { pageCount, pages: [], needsRecognition: [], mayNeedRecognition: [], recognized: 0, withoutText: 0, skipped: 0, blank: 0, unread: [], truncated: false, languages: [] };
}

// ---------------------------------------------------------------------------

let busy: Promise<void> = Promise.resolve();

/** The adjustable bounds of the request in hand: the defaults, or lower ones the host asks for (a test). */
type Limits = Record<"maxRecognizedPages" | "maxRecognitionPixels" | "pageMs" | "pictureMs" | "recognitionFileMs" | "textFileMs", number>;
let limits: Limits = { ...bounds };

function requestLimits(raw: unknown): Limits {
  const asked = raw && typeof raw === "object" ? raw as Record<string, unknown> : {};
  const lower = (key: keyof Limits) => {
    const value = Number(asked[key]);
    return Number.isFinite(value) && value > 0 ? Math.min(bounds[key], value) : bounds[key];
  };
  return {
    maxRecognizedPages: lower("maxRecognizedPages"), maxRecognitionPixels: lower("maxRecognitionPixels"), pageMs: lower("pageMs"),
    pictureMs: lower("pictureMs"), recognitionFileMs: lower("recognitionFileMs"), textFileMs: lower("textFileMs"),
  };
}

/**
 * The one folder whose copies this reader may read, given by the host once,
 * right after it starts (`configure`); without it, no path is read.
 */
let copiesFolder: string | null = null;
/** That folder as resolved the first time a copy is read from it: a link put in its place later does not redirect reads. */
let copiesResolved: string | null = null;

/**
 * The bytes of a copy the host made: a file named `<uuid>.pdf` directly in the
 * copies folder, a regular file and not a link, whose resolved path is inside
 * the resolved folder. Null (with why) for anything else, or a copy that is gone.
 */
async function readCopy(path: string): Promise<{ bytes: Uint8Array } | { missing: true } | { refused: true }> {
  if (!copiesFolder) return { refused: true };
  if (dirname(path) !== copiesFolder || !readerCopyName.test(basename(path))) return { refused: true };
  try {
    const info = await lstat(path);
    if (!info.isFile() || info.isSymbolicLink() || info.nlink > 1) return { refused: true };
    copiesResolved ??= await realpath(copiesFolder);
    const resolvedFile = await realpath(path);
    if (dirname(resolvedFile) !== copiesResolved) return { refused: true };
    return { bytes: await readFile(resolvedFile) };
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === "ENOENT" ? { missing: true } : { refused: true };
  }
}

function handle(raw: unknown): void {
  if (!raw || typeof raw !== "object") return;
  const value = raw as Message;
  // Once, before any read: the folder of the host's copies.
  if (value.type === "configure") {
    if (copiesFolder === null && typeof value.copies === "string" && isAbsolute(value.copies)) {
      copiesFolder = value.copies;
    }
    return;
  }
  if (value.type !== "read") return;
  busy = busy.then(async () => {
    const id = value.id;
    limits = requestLimits(value.limits);
    // A plain view: PDF.js refuses a Buffer.
    // The bytes, or the path of the host's private copy (never a file in a Connected Folder), read here.
    let given: Uint8Array | null = value.bytes instanceof Uint8Array ? value.bytes : null;
    if (!given && typeof value.path === "string") {
      const copy = await readCopy(value.path);
      // A copy that is gone is not the file's fault: the host makes another later.
      if ("missing" in copy) { send({ type: "failed", id, reason: "no-copy", code: "copy-gone" }); return; }
      // A path this reader may not read is the host's mistake, not the file's: answered as a missing copy.
      if ("refused" in copy) { send({ type: "failed", id, reason: "no-copy", code: "copy-refused" }); return; }
      given = copy.bytes;
    }
    const bytes = given ? new Uint8Array(given.buffer, given.byteOffset, given.byteLength) : null;
    if (!bytes) { send({ type: "failed", id, reason: "unreadable", code: "no-bytes" }); return; }
    const options = { paced: value.paced === true, workers: Number(value.workers) || 1 };
    const listed = Array.isArray(value.pages) ? value.pages.filter((page): page is number => Number.isInteger(page)).slice(0, bounds.maxRecognizedPages) : [];
    engineRan = false;
    try {
      const result = value.kind === "image" ? await readImage(id, bytes, options)
        : value.mode === "pages" ? await recognizePdfPages(id, bytes, listed, options)
        : await readPdfText(bytes);
      send({ type: "read", id, result, ...(engineRan ? { engineRan: true } : {}) });
    } catch (error) {
      const failure = error instanceof ReadFailure ? error : null;
      // By code and safe facts only: a library's own message can quote the file. An error the reader did not
      // expect is its own, not the file's: reported by its class, and tried again later.
      send({ type: "failed", id, reason: failure?.reason ?? "reader-error", code: failure?.code ?? "reader-error", facts: failure?.facts ?? errorFacts(error), ...(engineRan ? { engineRan: true } : {}) });
      // Recognition that would not start, or memory past the bound: this
      // process is not trusted to go on. The host waits for it to end.
      if (failure?.reason === "out-of-memory" || failure?.reason === "no-recognition") setTimeout(() => process.exit(0), 50);
    }
  });
}

if (parentPort) {
  parentPort.on("message", (event) => handle(event.data));
} else {
  process.on("message", handle);
  // The host's end of the channel closed: it quit or died. Never linger.
  process.on("disconnect", () => process.exit(0));
}

// Reading is background work: the lowest priority, below the app and the person's other work.
try { setPriority(0, 19); } catch { /* Not permitted here; run at normal priority. */ }

send({ type: "ready", heapLimit: getHeapStatistics().heap_size_limit, processType: startingProcessType });
