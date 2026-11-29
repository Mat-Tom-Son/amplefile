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
 *   { type: "read", id, kind: "pdf" | "image", mode: "text" | "pages", pages?, bytes, paced, workers, limits? }
 *     kind "pdf", mode "text": every page's text layer, and the pages whose
 *       text layer is short (candidates for recognition);
 *     kind "pdf", mode "pages": recognize the pages listed (only those);
 *     kind "image": recognize the picture.
 * Reader to host:
 *   { type: "ready", heapLimit, processType }
 *   { type: "progress", id, done, total }
 *   { type: "read", id, result }
 *   { type: "failed", id, reason: "unreadable" | "too-large" | "timed-out" | "no-recognition" | "out-of-memory", detail }
 *     After "no-recognition" or "out-of-memory" the process ends; the host
 *     waits for that before it reads the next file.
 */

import { createRequire } from "node:module";
import { setPriority } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { getHeapStatistics } from "node:v8";
import { Worker } from "node:worker_threads";

import { readImageHeader } from "../image-header.js";
import { firstLookFindsText, indexReaderBounds as bounds, keptReading, recognitionLanguages } from "./reader-bounds.js";
import { blockNetwork } from "./reader-network.js";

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
  /** Pages (or a picture) whose recognized text was kept. */
  recognized: number;
  /** Pages (or a picture) looked at that gave no text the model was confident of, within their time. */
  withoutText: number;
  /** Pages that were to be recognized and were not: the file's time ran out. */
  skipped: number;
  /** Pages too nearly blank to recognize (their text layer, if any, stands). */
  blank: number;
  /** Pages past the page bound, or text past the character bounds, were left out. */
  truncated: boolean;
  /** Languages that read the kept pages (`deu+spa+eng`, `jpn`). */
  languages: string[];
}

class ReadFailure extends Error {
  constructor(readonly reason: "unreadable" | "too-large" | "timed-out" | "no-recognition" | "out-of-memory", detail: string) { super(detail); }
}

// ---------------------------------------------------------------------------
// The watchdog: a thread of its own, so it runs while the main thread is busy.

function startWatchdog(): void {
  const source = `
const { workerData } = require("node:worker_threads");
setInterval(() => {
  if (process.ppid !== workerData.parent || process.memoryUsage.rss() > workerData.limit) process.kill(process.pid, "SIGKILL");
}, 250);`;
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
  terminate(): Promise<unknown>;
}

/** Recognition threads by lane and script; a thread stopped mid-page is replaced by a fresh one. */
const threads = new Map<string, Promise<TesseractWorker>>();

function startWorker(languages: readonly string[]): Promise<TesseractWorker> {
  const tesseract = require("tesseract.js") as { createWorker: (languages: string[], oem: number, options: Record<string, unknown>) => Promise<TesseractWorker>; OEM: { LSTM_ONLY: number } };
  // `langPath` is only a name here: the recognition thread reads the bundled
  // model of each language and nothing else. No cache is written.
  // tesseract.js reports a failed start (a language that would not load) to
  // its error handler and leaves the worker's promise waiting for ever: the
  // handler fails the start here, and a start has a time limit.
  let failed!: (error: Error) => void;
  const failure = new Promise<never>((_, reject) => { failed = reject; });
  const created = tesseract.createWorker([...languages], tesseract.OEM.LSTM_ONLY, {
    workerPath: recognitionThread, langPath: "bundled", cacheMethod: "none", gzip: true, logger: () => undefined,
    errorHandler: (error: unknown) => failed(new Error(String(error).slice(0, 300))),
  });
  let timer: NodeJS.Timeout | undefined;
  const late = new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error("Text recognition did not start in time.")), workerStartMs); });
  const worker = Promise.race([created, failure, late]).finally(() => clearTimeout(timer));
  worker.catch(() => undefined);
  return worker;
}

/** A recognition thread has this long to load its languages. */
const workerStartMs = 30_000;

type Script = "latin" | "other";

function thread(script: Script, lane: number): { key: string; worker: Promise<TesseractWorker> } {
  const key = script === "latin" ? `latin:${lane}` : "other";
  let worker = threads.get(key);
  if (!worker) { worker = startWorker(script === "latin" ? recognitionLanguages.latin : recognitionLanguages.other); threads.set(key, worker); }
  return { key, worker };
}

/** Ends a thread that ran past its time (wasm stops at once); the next page gets a fresh one. */
function stopThread(key: string): void {
  const worker = threads.get(key);
  threads.delete(key);
  void worker?.then((ready) => ready.terminate()).catch(() => undefined);
}

/** One reading, or "late" when it ran past `ms` (the thread is then ended). */
async function recognizeOnce(script: Script, lane: number, image: Buffer, ms: number): Promise<{ text: string; confidence: number } | "late"> {
  if (ms <= 0) return "late";
  const { key, worker } = thread(script, lane);
  let ready: TesseractWorker;
  try { ready = await worker; } catch (error) { threads.delete(key); throw new ReadFailure("no-recognition", `Text recognition could not start: ${message(error)}`); }
  let timer: NodeJS.Timeout | undefined;
  try {
    const answer = await Promise.race([
      ready.recognize(image, {}, { text: true }),
      new Promise<"late">((resolve) => { timer = setTimeout(() => resolve("late"), ms); }),
    ]).catch((error: unknown) => {
      // The pixels are this process's own picture: a failure is recognition's, not the file's.
      throw new ReadFailure("no-recognition", `Text recognition failed: ${message(error)}`);
    });
    if (answer === "late") { stopThread(key); return "late"; }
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

/**
 * Reads one drawing's text, within `until` (a `performance.now()` time):
 * first in the script that read this file's last page (Latin to begin with);
 * when that is not usable but looks like text turned on its side or upside
 * down, the three right-angle turns; when it has many words but is not usable,
 * the other script. Null when nothing is usable, or the time ran out.
 */
async function recognizeDrawing(draw: (turn: Turn) => Promise<Canvas> | Canvas, lane: number, hint: { script: Script }, until: number, options: { turns: boolean }): Promise<{ text: string; language: string } | null> {
  const language = (script: Script) => (script === "latin" ? recognitionLanguages.latin : recognitionLanguages.other).join("+");
  const picture = await encoded(await draw(0));
  const first = await recognizeOnce(hint.script, lane, picture, until - performance.now());
  if (first === "late") return null;
  const kept = usable(first);
  if (kept) return { text: joinCjk(kept).slice(0, bounds.maxPageCharacters), language: language(hint.script) };
  const firstWords = words(first.text);
  // A page turned on its side or upside down reads as a few shaky words.
  if (options.turns && hint.script === "latin" && first.confidence >= 30 && firstWords >= 5) {
    for (const turn of [90, 270, 180] as const) {
      const reading = await recognizeOnce("latin", lane, await encoded(await draw(turn)), until - performance.now());
      if (reading === "late") return null;
      const turned = usable(reading);
      if (turned) return { text: turned.slice(0, bounds.maxPageCharacters), language: language("latin") };
    }
  }
  // Another script read as this one comes back as many low-confidence words; a photograph as a few.
  if (firstWords >= 10) {
    const other: Script = hint.script === "latin" ? "other" : "latin";
    const reading = await recognizeOnce(other, lane, picture, until - performance.now());
    if (reading === "late") return null;
    const text = usable(reading);
    if (text) { hint.script = other; return { text: joinCjk(text).slice(0, bounds.maxPageCharacters), language: language(other) }; }
  }
  return null;
}

const cjk = "\\p{Script=Han}\\p{Script=Hiragana}\\p{Script=Katakana}ー、。「」・";
const cjkSpace = new RegExp(`(?<=[${cjk}]) +(?=[${cjk}])`, "gu");

/** Recognition puts a space between Japanese characters; the text itself has none, and search would not find a word split by them. */
function joinCjk(text: string): string {
  return text.replace(cjkSpace, "");
}

/**
 * A JPEG (quality 92) the reader encodes from its own drawing, off the main
 * thread: the one kind of picture handed to recognition, so its decoder never
 * sees a file's own bytes. Measured against PNG: the same character error
 * rate on the spike's pages, encoded in 10 to 20 ms instead of 75 to 415.
 * (The canvas library's pixel read-back, getImageData, keeps its memory for
 * good, so a drawing's full pixels are never read back here.)
 */
function encoded(surface: Canvas): Promise<Buffer> {
  return surface.encode("jpeg", 92);
}

type Turn = 0 | 90 | 180 | 270;

/**
 * The share of a small drawing that is ink. Only small drawings are read back
 * (the canvas library keeps what it reads back), and a drawing is never drawn
 * into another canvas (that too keeps memory): a page is rendered again, small,
 * and a picture drawn again from its decoded image.
 */
function inkShare(small: Canvas): number {
  const rgba = small.getContext("2d").getImageData(0, 0, small.width, small.height).data;
  let ink = 0;
  // Any darkening counts: a thin stroke drawn small is gray, not black.
  for (let index = 0; index < rgba.length; index += 4) if ((rgba[index]! * 77 + rgba[index + 1]! * 150 + rgba[index + 2]! * 29) >> 8 < 200) ink++;
  return ink / Math.max(1, small.width * small.height);
}

/** Pixels of the small drawing whose ink is measured. */
const inkPixels = 200_000;

/** Pixels of the small copy of a picture whose paper is measured. */
const paperPixels = 100_000;

/**
 * A small drawing's paper and marks: the share within 16 gray levels of its
 * most common one (its paper), and the share more than 64 levels from it (its
 * ink, dark on light or light on dark).
 */
function paperAndInk(small: Canvas): { paper: number; ink: number } {
  const rgba = small.getContext("2d").getImageData(0, 0, small.width, small.height).data;
  const histogram = new Uint32Array(256);
  for (let index = 0; index < rgba.length; index += 4) histogram[(rgba[index]! * 77 + rgba[index + 1]! * 150 + rgba[index + 2]! * 29) >> 8]!++;
  let mode = 0;
  for (let value = 1; value < 256; value++) if (histogram[value]! > histogram[mode]!) mode = value;
  let near = 0;
  let far = 0;
  for (let value = 0; value < 256; value++) {
    const distance = Math.abs(value - mode);
    if (distance <= 16) near += histogram[value]!;
    else if (distance > 64) far += histogram[value]!;
  }
  const pixels = Math.max(1, small.width * small.height);
  return { paper: near / pixels, ink: far / pixels };
}

/**
 * A full collection, between pages and pictures: a page's pixels are held by
 * buffers whose size the collector does not weigh, so without it a hundred
 * pages' pixels pile up until a collection the heap alone would not ask for.
 */
function collect(): void {
  (globalThis as { gc?: () => void }).gc?.();
}

/** The reader's own check, around each page: the host reads its memory four times a second as well. */
function checkMemory(): void {
  if (process.memoryUsage.rss() > bounds.memoryBytes) throw new ReadFailure("out-of-memory", "The file needed more memory than the reader may use.");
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
    verbosity: 0,
  });
  try {
    return { loading, document: await loading.promise };
  } catch (error) {
    await loading.destroy().catch(() => undefined);
    throw new ReadFailure("unreadable", (error as { name?: string }).name === "PasswordException" ? "The PDF needs a password." : `PDF.js could not read the file: ${message(error)}`);
  }
}

/** PDF.js's drawing operators that paint a picture. */
function pictureOperators(library: PdfJs): Set<number> {
  const ops = library.OPS as unknown as Record<string, number>;
  return new Set(["paintImageXObject", "paintInlineImageXObject", "paintImageMaskXObject", "paintImageXObjectRepeat", "paintInlineImageXObjectGroup", "paintImageMaskXObjectGroup", "paintImageMaskXObjectRepeat", "paintSolidColorImageMask"]
    .map((name) => ops[name]).filter((value): value is number => typeof value === "number"));
}

/** Every page's text layer, and the pages whose text layer is short. */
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
    for (let number = 1; number <= readable; number++) {
      if (performance.now() > textDeadline) throw new ReadFailure("timed-out", "Reading the PDF's text took too long.");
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
      if (telling(text) < bounds.minTextLayerCharacters) needsRecognition.push(number);
      if (!text.trim()) continue;
      if (characters + text.length > bounds.maxFileCharacters) { truncated = true; break; }
      characters += text.length;
      pages.push({ page: number, text });
    }
    return { pageCount, pages, needsRecognition, recognized: 0, withoutText: 0, skipped: 0, blank: 0, truncated, languages: [] };
  } finally {
    await loading.destroy().catch(() => undefined);
    collect();
  }
}

/**
 * Recognizes the listed pages and returns only what it read from them. A
 * page too nearly blank is not recognized. At the file's deadline the pages
 * read are returned and the rest counted as skipped.
 */
async function recognizePdfPages(id: unknown, bytes: Uint8Array, listed: readonly number[], options: { paced: boolean; workers: number }): Promise<ReaderResult> {
  const { loading, document } = await openPdf(bytes);
  const library = await loadPdfJs();
  try {
    const pageCount = document.numPages;
    const chosen = listed.filter((number) => number >= 1 && number <= Math.min(pageCount, bounds.maxPdfPages)).slice(0, limits.maxRecognizedPages);
    const result: ReaderResult = { pageCount, pages: [], needsRecognition: [], recognized: 0, withoutText: 0, skipped: 0, blank: 0, truncated: false, languages: [] };
    const deadline = performance.now() + limits.recognitionFileMs;
    const hint = { script: "latin" as Script };
    const languages = new Set<string>();
    let characters = 0;
    let next = 0;
    let done = 0;
    const lane = async (laneNumber: number) => {
      while (next < chosen.length) {
        if (performance.now() > deadline) return;
        const number = chosen[next++]!;
        checkMemory();
        const startedAt = performance.now();
        const page = await document.getPage(number);
        try {
          // A page with a short text layer of its own (a title, "Appendix B") is
          // recognized only when it also draws a picture; its text layer stands.
          let thinText = false;
          let drawsPicture = false;
          const picturesDrawn = async () => {
            const operators = await page.getOperatorList().catch(() => null);
            const pictures = pictureOperators(library);
            return Boolean(operators?.fnArray.some((operator) => pictures.has(operator)));
          };
          try {
            const content = await page.getTextContent();
            thinText = content.items.some((item) => "str" in item && telling(item.str) > 0);
          } catch { thinText = false; }
          if (thinText) drawsPicture = await picturesDrawn();
          checkMemory();
          if (thinText && !drawsPicture) {
            result.blank++;
          } else {
            const unit = page.getViewport({ scale: 1 });
            const render = async (pixels: number, turn: Turn) => {
              let scale = bounds.renderDpi / 72;
              const area = unit.width * unit.height * scale * scale;
              if (area > pixels) scale *= Math.sqrt(pixels / area);
              const viewport = page.getViewport({ scale, rotation: (unit.rotation + turn) % 360 });
              const surface = canvas.createCanvas(Math.max(1, Math.floor(viewport.width)), Math.max(1, Math.floor(viewport.height)));
              const context = surface.getContext("2d");
              context.fillStyle = "#ffffff";
              context.fillRect(0, 0, surface.width, surface.height);
              checkMemory();
              await page.render({ canvas: null, canvasContext: context as unknown as CanvasRenderingContext2D, viewport }).promise;
              checkMemory();
              return surface;
            };
            const drawable = unit.width * unit.height > 0 && Number.isFinite(unit.width * unit.height);
            // Its ink first, from a small rendering: a blank page costs no full rendering and no recognition.
            const ink = drawable ? inkShare(await render(inkPixels, 0)) : 0;
            if (ink < bounds.minInkShare) {
              // Nothing drawn: blank, or a picture past the bound PDF.js decodes (not read, and said so).
              if (!thinText) drawsPicture = await picturesDrawn();
              if (drawsPicture) result.skipped++;
              else result.blank++;
            } else {
              const reading = await recognizeDrawing((turn) => render(limits.maxRecognitionPixels, turn), laneNumber, hint, Math.min(deadline, performance.now() + limits.pageMs), { turns: true });
              if (reading && characters + reading.text.length <= bounds.maxFileCharacters) {
                characters += reading.text.length;
                result.pages.push({ page: number, text: reading.text, recognized: true });
                languages.add(reading.language);
                result.recognized++;
              } else if (reading) {
                result.truncated = true;
              } else if (performance.now() > deadline) {
                result.skipped++;
              } else {
                result.withoutText++;
              }
            }
          }
        } finally {
          page.cleanup();
          collect();
        }
        send({ type: "progress", id, done: ++done, total: chosen.length });
        await pace(startedAt, options.paced);
      }
    };
    const lanes = Math.max(1, Math.min(2, Math.trunc(options.workers) || 1, chosen.length));
    await Promise.all(Array.from({ length: lanes }, (_, index) => lane(index)));
    // Pages the deadline left unread.
    result.skipped += chosen.length - next;
    result.pages.sort((a, b) => a.page - b.page);
    result.languages = [...languages];
    return result;
  } finally {
    await loading.destroy().catch(() => undefined);
  }
}

// ---------------------------------------------------------------------------
// Pictures

/**
 * A picture: a first look at a small copy, and only when that finds text a
 * full reading, both within the picture's time. A picture that gives no text
 * in its time gives none for good (until it changes): most photographs.
 */
async function readImage(id: unknown, bytes: Uint8Array, options: { paced: boolean }): Promise<ReaderResult> {
  // The format and the pixel count come from the header, before anything decodes.
  const header = readImageHeader(bytes);
  if (!header) throw new ReadFailure("unreadable", "Not a picture this reader decodes.");
  if (header.width > bounds.maxImageSide || header.height > bounds.maxImageSide || header.width * header.height > bounds.maxImagePixels) {
    throw new ReadFailure("too-large", "The picture has more pixels than the reader decodes.");
  }
  const startedAt = performance.now();
  const until = startedAt + limits.pictureMs;
  const nothing: ReaderResult = { pageCount: 1, pages: [], needsRecognition: [], recognized: 0, withoutText: 1, skipped: 0, blank: 0, truncated: false, languages: [] };
  const image = new canvas.Image();
  let timer: NodeJS.Timeout | undefined;
  try {
    const decoded = await Promise.race([
      new Promise<boolean>((resolve, reject) => {
        image.onload = () => resolve(true);
        image.onerror = () => reject(new ReadFailure("unreadable", "The picture could not be decoded."));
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
  if (!(width > 0 && height > 0) || width * height > bounds.maxImagePixels) throw new ReadFailure("unreadable", "The picture decoded to an unexpected size.");
  const draw = (pixels: number, turn: Turn = 0) => {
    const scale = Math.min(1, Math.sqrt(pixels / (width * height)));
    const targetWidth = Math.max(1, Math.floor(width * scale));
    const targetHeight = Math.max(1, Math.floor(height * scale));
    const quarter = turn === 90 || turn === 270;
    const surface = canvas.createCanvas(quarter ? targetHeight : targetWidth, quarter ? targetWidth : targetHeight);
    const context = surface.getContext("2d");
    // A transparent picture's marks are read against white, like paper.
    context.fillStyle = "#ffffff";
    context.fillRect(0, 0, surface.width, surface.height);
    context.imageSmoothingEnabled = true;
    context.imageSmoothingQuality = "high";
    context.translate(surface.width / 2, surface.height / 2);
    context.rotate((turn * Math.PI) / 180);
    context.drawImage(image, -targetWidth / 2, -targetHeight / 2, targetWidth, targetHeight);
    return surface;
  };
  // Paper first: a page, a receipt, or a screenshot is mostly one background
  // tone; a photograph seldom is. Without it, recognition is not tried at all.
  // Paper with no marks on it (a plain wall, a sky) holds no text either.
  const { paper, ink } = paperAndInk(draw(paperPixels));
  if (paper < bounds.minPaperShare || ink < bounds.minInkShare) { await pace(startedAt, options.paced); return { ...nothing }; }
  // Plainly a page or a screenshot is read in full at once; a picture in between is looked at first.
  const plain = paper >= bounds.plainPaperShare && ink >= bounds.plainInkShare;
  const small = width * height <= bounds.firstLookPixels * 1.5 || plain;
  const finish = (reading: { text: string; language: string } | null): ReaderResult => {
    collect();
    send({ type: "progress", id, done: 1, total: 1 });
    return reading
      ? { ...nothing, pages: [{ page: 1, text: reading.text, recognized: true }], recognized: 1, withoutText: 0, languages: [reading.language] }
      : nothing;
  };
  let reading: { text: string; language: string } | null;
  if (small) {
    reading = await recognizeDrawing((turn) => draw(limits.maxRecognitionPixels, turn), 0, { script: "latin" }, until, { turns: true });
  } else {
    // The first look: a small copy, briefly. Nothing like text there, and the picture gives none.
    const look = draw(bounds.firstLookPixels);
    const glance = await recognizeOnce("latin", 0, await encoded(look), Math.min(bounds.firstLookMs, until - performance.now()));
    if (glance === "late" || !firstLookFindsText(glance)) { await pace(startedAt, options.paced); return finish(null); }
    checkMemory();
    reading = await recognizeDrawing((turn) => draw(limits.maxRecognitionPixels, turn), 0, { script: "latin" }, until, { turns: true });
  }
  checkMemory();
  await pace(startedAt, options.paced);
  return finish(reading);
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

function handle(raw: unknown): void {
  if (!raw || typeof raw !== "object") return;
  const value = raw as Message;
  if (value.type !== "read") return;
  busy = busy.then(async () => {
    const id = value.id;
    limits = requestLimits(value.limits);
    // A plain view: PDF.js refuses a Buffer.
    const bytes = value.bytes instanceof Uint8Array ? new Uint8Array(value.bytes.buffer, value.bytes.byteOffset, value.bytes.byteLength) : null;
    if (!bytes) { send({ type: "failed", id, reason: "unreadable", detail: "No bytes were given." }); return; }
    const options = { paced: value.paced === true, workers: Number(value.workers) || 1 };
    const listed = Array.isArray(value.pages) ? value.pages.filter((page): page is number => Number.isInteger(page)).slice(0, bounds.maxRecognizedPages) : [];
    try {
      const result = value.kind === "image" ? await readImage(id, bytes, options)
        : value.mode === "pages" ? await recognizePdfPages(id, bytes, listed, options)
        : await readPdfText(bytes);
      send({ type: "read", id, result });
    } catch (error) {
      const failure = error instanceof ReadFailure ? error : null;
      send({ type: "failed", id, reason: failure?.reason ?? "unreadable", detail: message(error) });
      // Recognition that would not start, or memory past the bound: this
      // process is not trusted to go on. The host waits for it to end.
      if (failure?.reason === "out-of-memory" || failure?.reason === "no-recognition") setTimeout(() => process.exit(0), 50);
    }
  });
}

function message(error: unknown): string {
  return (error instanceof Error ? error.message : String(error)).slice(0, 300);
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
