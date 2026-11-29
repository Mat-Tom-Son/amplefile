/**
 * The index reader process (docs/index-and-recall.md): reads PDFs with PDF.js
 * and recognizes the text of pictures and scanned pages with tesseract.js,
 * out of the host.
 *
 * PDF parsing, page rendering, picture decoding, and recognition are untrusted
 * input and heavy work, so none of it runs in the app: a file that makes PDF.js
 * hang, a picture that would take gigabytes to decode, or a crash in a decoder
 * ends this process, never the host. The host (reader.ts) owns every decision
 * (when to start it, deadlines, what a failure means) and hands it the bytes
 * it read, so this process opens no file of the person's and holds nothing
 * that could keep a drive from ejecting.
 *
 * It never uses the network (reader-network.ts): PDF.js reads its fonts and
 * decoders from its own package, and recognition reads only the bundled
 * language models (reader-recognition-thread.ts).
 *
 * Messages, host to reader:
 *   { type: "read", id, kind: "pdf" | "image", bytes, recognize, paced, workers }
 * Reader to host:
 *   { type: "ready", heapLimit }
 *   { type: "progress", id, done, total }
 *   { type: "read", id, result }
 *   { type: "failed", id, reason: "unreadable" | "too-large" | "timed-out" | "no-recognition" | "out-of-memory", detail }
 */

import { blockNetwork } from "./reader-network.js";

import { createRequire } from "node:module";
import { setPriority } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { getHeapStatistics } from "node:v8";

import { readImageHeader } from "../image-header.js";
import { indexReaderBounds as bounds, oddWordShare, recognitionLanguages } from "./reader-bounds.js";

blockNetwork();

type Message = Record<string, unknown>;

interface ParentPort {
  postMessage(message: unknown): void;
  on(event: "message", listener: (event: { data: unknown }) => void): void;
}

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
  /** Pages with no usable text layer (PDF); empty when they were recognized. */
  needsRecognition: number[];
  /** Pages (or a picture) whose recognized text was kept. */
  recognized: number;
  /** Pages (or a picture) recognized that gave no text the model was confident of. */
  withoutText: number;
  /** Pages that needed recognition and were not read: past the per-file budget. */
  skipped: number;
  /** Pages past the page bound, or text past the character bounds, were left out. */
  truncated: boolean;
  /** Languages that read the kept pages (`eng+spa+deu`, `jpn`). */
  languages: string[];
}

class ReadFailure extends Error {
  constructor(readonly reason: "unreadable" | "too-large" | "timed-out" | "no-recognition" | "out-of-memory", detail: string) { super(detail); }
}

// ---------------------------------------------------------------------------
// Recognition

interface TesseractWorker {
  recognize(image: Buffer, options?: Record<string, unknown>, output?: Record<string, boolean>): Promise<{ data: { text: string; confidence: number } }>;
  terminate(): Promise<unknown>;
}

const recognitionThread = fileURLToPath(new URL(`./reader-recognition-thread.${import.meta.url.endsWith(".ts") ? "ts" : "js"}`, import.meta.url));
const latinWorkers: Array<Promise<TesseractWorker> | null> = [];
let otherWorker: Promise<TesseractWorker> | null = null;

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

function latinWorker(lane: number): Promise<TesseractWorker> {
  return latinWorkers[lane] ??= startWorker(recognitionLanguages.latin);
}

function otherScriptWorker(): Promise<TesseractWorker> {
  return otherWorker ??= startWorker(recognitionLanguages.other);
}

type Script = "latin" | "other";

/** Letters and digits in a text: what makes it text at all. */
function telling(text: string): number {
  return text.match(/[\p{L}\p{N}]/gu)?.length ?? 0;
}

async function recognizeOnce(worker: Promise<TesseractWorker>, image: Buffer): Promise<{ text: string; confidence: number }> {
  let ready: TesseractWorker;
  try { ready = await worker; } catch (error) { throw new ReadFailure("no-recognition", `Text recognition could not start: ${message(error)}`); }
  let timer: NodeJS.Timeout | undefined;
  try {
    const { data } = await Promise.race([
      ready.recognize(image, {}, { text: true }),
      new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new ReadFailure("timed-out", "Recognizing one page took too long.")), limits.pageMs); }),
    ]).catch((error: unknown) => {
      // The pixels are this process's own picture: a failure is recognition's, not the file's.
      throw error instanceof ReadFailure ? error : new ReadFailure("no-recognition", `Text recognition failed: ${message(error)}`);
    });
    return { text: String(data.text ?? ""), confidence: Number(data.confidence) || 0 };
  } finally {
    clearTimeout(timer);
  }
}

/** A reading the index keeps: confident, holding text, and not another script read as this one. */
function usable(reading: { text: string; confidence: number }): boolean {
  return reading.confidence >= bounds.minConfidence && telling(reading.text) > 0 && oddWordShare(reading.text) <= bounds.maxOddWordShare;
}

/**
 * Reads one page's pixels: first in the script that read this file's last
 * page (Latin to begin with), then, when that reading is not usable (below
 * the confidence floor, or full of words that are no words), in the other.
 * Null when neither is usable: nothing of the page is indexed.
 */
async function recognizePixels(image: Buffer, lane: number, hint: { script: Script }): Promise<{ text: string; language: string } | null> {
  const order: Script[] = hint.script === "latin" ? ["latin", "other"] : ["other", "latin"];
  for (const script of order) {
    const reading = await recognizeOnce(script === "latin" ? latinWorker(lane) : otherScriptWorker(), image);
    if (!usable(reading)) continue;
    hint.script = script;
    return { text: joinCjk(reading.text).slice(0, bounds.maxPageCharacters), language: (script === "latin" ? recognitionLanguages.latin : recognitionLanguages.other).join("+") };
  }
  return null;
}

const cjk = "\\p{Script=Han}\\p{Script=Hiragana}\\p{Script=Katakana}ー、。「」・";
const cjkSpace = new RegExp(`(?<=[${cjk}]) +(?=[${cjk}])`, "gu");

/** Recognition puts a space between Japanese characters; the text itself has none, and search would not find a word split by them. */
function joinCjk(text: string): string {
  return text.replace(cjkSpace, "");
}

/** A grayscale PGM of the canvas's pixels: the one format handed to recognition, made here, so its decoder never sees a file's own bytes. */
function grayscale(context: ReturnType<ReturnType<typeof canvas.createCanvas>["getContext"]>, width: number, height: number): Buffer {
  const rgba = context.getImageData(0, 0, width, height).data;
  const header = Buffer.from(`P5\n${width} ${height}\n255\n`, "latin1");
  const out = Buffer.allocUnsafe(header.length + width * height);
  header.copy(out, 0);
  for (let source = 0, target = header.length; target < out.length; source += 4, target++) {
    out[target] = (rgba[source]! * 77 + rgba[source + 1]! * 150 + rgba[source + 2]! * 29) >> 8;
  }
  return out;
}

function checkMemory(): void {
  // The heap is bounded by the launcher; pixels and decoders live outside it.
  if (process.memoryUsage.rss() > 3 * 1024 ** 3) throw new ReadFailure("out-of-memory", "The reader used too much memory.");
}

async function pace(startedAt: number, paced: boolean): Promise<void> {
  // On battery, recognition runs at most half the time: it rests as long as it worked.
  if (!paced) return;
  const worked = Math.min(10_000, performance.now() - startedAt);
  await new Promise((resolve) => setTimeout(resolve, worked));
}

// ---------------------------------------------------------------------------
// PDF

async function loadPdfJs(): Promise<PdfJs> {
  // PDF.js takes an Electron process other than the main one for a browser
  // page, and then wants a web worker, `fetch`, and a DOM canvas. This utility
  // process is Node: its fonts, character maps, and canvases come from the
  // file system and the bundled canvas library, as in Node itself and in the
  // main process. Nothing else here reads `process.type`.
  const versions = process.versions as Record<string, string | undefined>;
  if (versions.electron && (process as unknown as { type?: string }).type !== "browser") {
    Object.defineProperty(process, "type", { value: "browser", configurable: true, enumerable: true, writable: true });
  }
  return pdfjs ??= await import("pdfjs-dist/legacy/build/pdf.mjs");
}

async function readPdf(id: unknown, bytes: Uint8Array, options: { recognize: boolean; paced: boolean; workers: number }): Promise<ReaderResult> {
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
  let document: Awaited<typeof loading.promise>;
  try {
    document = await loading.promise;
  } catch (error) {
    await loading.destroy().catch(() => undefined);
    throw new ReadFailure("unreadable", (error as { name?: string }).name === "PasswordException" ? "The PDF needs a password." : `PDF.js could not read the file: ${message(error)}`);
  }
  try {
    const textDeadline = performance.now() + limits.textFileMs;
    const pageCount = document.numPages;
    const readable = Math.min(pageCount, bounds.maxPdfPages);
    let truncated = pageCount > readable;
    let characters = 0;
    const pages: ReaderPage[] = [];
    const needsRecognition: number[] = [];
    /** The little text a page that needs recognition has (a page number, a stamp): kept when the page is not recognized. */
    const thinText = new Map<number, string>();
    const keepThin = (number: number) => {
      const text = thinText.get(number);
      if (text?.trim()) pages.push({ page: number, text });
    };
    for (let number = 1; number <= readable; number++) {
      if (performance.now() > textDeadline) throw new ReadFailure("timed-out", "Reading the PDF's text took too long.");
      checkMemory();
      const page = await document.getPage(number);
      const content = await page.getTextContent();
      let text = "";
      for (const item of content.items) {
        if (!("str" in item)) continue;
        text += item.str;
        if (item.hasEOL) text += "\n";
        if (text.length >= bounds.maxPageCharacters) { truncated = true; text = text.slice(0, bounds.maxPageCharacters); break; }
      }
      page.cleanup();
      if (telling(text) < bounds.minTextLayerCharacters) {
        needsRecognition.push(number);
        if (text.trim()) thinText.set(number, text);
        continue;
      }
      if (characters + text.length > bounds.maxFileCharacters) { truncated = true; break; }
      characters += text.length;
      pages.push({ page: number, text });
    }
    const result: ReaderResult = { pageCount, pages, needsRecognition, recognized: 0, withoutText: 0, skipped: 0, truncated, languages: [] };
    if (!options.recognize || !needsRecognition.length) {
      for (const number of needsRecognition) keepThin(number);
      pages.sort((a, b) => a.page - b.page);
      return result;
    }
    // Recognition: the first pages without text, within the per-file budget.
    const chosen = needsRecognition.slice(0, limits.maxRecognizedPages);
    result.skipped = needsRecognition.length - chosen.length;
    for (const number of needsRecognition.slice(chosen.length)) keepThin(number);
    result.needsRecognition = [];
    const recognitionDeadline = performance.now() + limits.recognitionFileMs;
    const hint = { script: "latin" as Script };
    const languages = new Set<string>();
    let next = 0;
    let done = 0;
    const lane = async (laneNumber: number) => {
      // One drawing surface per lane, kept while pages are the same size: a
      // canvas's pixels live outside the JavaScript heap, where a new one per
      // page would pile up until a collection.
      let surface: ReturnType<typeof canvas.createCanvas> | null = null;
      while (next < chosen.length) {
        const number = chosen[next++]!;
        if (performance.now() > recognitionDeadline) throw new ReadFailure("timed-out", "Recognizing the PDF's pages took too long.");
        checkMemory();
        const startedAt = performance.now();
        const page = await document.getPage(number);
        const unit = page.getViewport({ scale: 1 });
        let scale = bounds.renderDpi / 72;
        const pixels = unit.width * unit.height * scale * scale;
        if (pixels > limits.maxRecognitionPixels) scale *= Math.sqrt(limits.maxRecognitionPixels / pixels);
        const viewport = page.getViewport({ scale });
        const width = Math.floor(viewport.width);
        const height = Math.floor(viewport.height);
        let reading: { text: string; language: string } | null = null;
        if (width >= 1 && height >= 1) {
          if (!surface || surface.width !== width || surface.height !== height) surface = canvas.createCanvas(width, height);
          const context = surface.getContext("2d");
          context.setTransform(1, 0, 0, 1, 0, 0);
          context.fillStyle = "#ffffff";
          context.fillRect(0, 0, width, height);
          let image: Buffer;
          try {
            await page.render({ canvas: null, canvasContext: context as unknown as CanvasRenderingContext2D, viewport }).promise;
            image = grayscale(context, width, height);
          } finally {
            page.cleanup();
          }
          reading = await recognizePixels(image, laneNumber, hint);
        } else {
          page.cleanup();
        }
        if (reading && characters + reading.text.length <= bounds.maxFileCharacters) {
          characters += reading.text.length;
          pages.push({ page: number, text: reading.text, recognized: true });
          languages.add(reading.language);
          result.recognized++;
        } else if (reading) {
          result.truncated = true;
        } else {
          result.withoutText++;
          keepThin(number);
        }
        send({ type: "progress", id, done: ++done, total: chosen.length });
        await pace(startedAt, options.paced);
      }
    };
    const lanes = Math.max(1, Math.min(2, Math.trunc(options.workers) || 1, chosen.length));
    await Promise.all(Array.from({ length: lanes }, (_, index) => lane(index)));
    pages.sort((a, b) => a.page - b.page);
    result.languages = [...languages];
    return result;
  } finally {
    await loading.destroy().catch(() => undefined);
  }
}

// ---------------------------------------------------------------------------
// Pictures

async function readImage(id: unknown, bytes: Uint8Array, options: { paced: boolean }): Promise<ReaderResult> {
  // The format and the pixel count come from the header, before anything decodes.
  const header = readImageHeader(bytes);
  if (!header) throw new ReadFailure("unreadable", "Not a picture this reader decodes.");
  if (header.width > bounds.maxImageSide || header.height > bounds.maxImageSide || header.width * header.height > bounds.maxImagePixels) {
    throw new ReadFailure("too-large", "The picture has more pixels than the reader decodes.");
  }
  const startedAt = performance.now();
  const image = new canvas.Image();
  let timer: NodeJS.Timeout | undefined;
  try {
    await Promise.race([
      new Promise<void>((resolve, reject) => {
        image.onload = () => resolve();
        image.onerror = () => reject(new ReadFailure("unreadable", "The picture could not be decoded."));
        image.src = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
      }),
      new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new ReadFailure("timed-out", "Decoding the picture took too long.")), limits.pageMs); }),
    ]);
  } finally {
    clearTimeout(timer);
  }
  // Upright by its orientation, which swaps width and height but not their product.
  const width = image.width;
  const height = image.height;
  if (!(width > 0 && height > 0) || width * height > bounds.maxImagePixels) throw new ReadFailure("unreadable", "The picture decoded to an unexpected size.");
  const scale = Math.min(1, Math.sqrt(limits.maxRecognitionPixels / (width * height)));
  const targetWidth = Math.max(1, Math.floor(width * scale));
  const targetHeight = Math.max(1, Math.floor(height * scale));
  const surface = canvas.createCanvas(targetWidth, targetHeight);
  const context = surface.getContext("2d");
  // A transparent picture's marks are read against white, like paper.
  context.fillStyle = "#ffffff";
  context.fillRect(0, 0, targetWidth, targetHeight);
  context.imageSmoothingEnabled = true;
  context.imageSmoothingQuality = "high";
  context.drawImage(image, 0, 0, targetWidth, targetHeight);
  const pixels = grayscale(context, targetWidth, targetHeight);
  checkMemory();
  const reading = await recognizePixels(pixels, 0, { script: "latin" });
  send({ type: "progress", id, done: 1, total: 1 });
  await pace(startedAt, options.paced);
  return {
    pageCount: 1,
    pages: reading ? [{ page: 1, text: reading.text, recognized: true }] : [],
    needsRecognition: [],
    recognized: reading ? 1 : 0,
    withoutText: reading ? 0 : 1,
    skipped: 0,
    truncated: false,
    languages: reading ? [reading.language] : [],
  };
}

// ---------------------------------------------------------------------------

let busy: Promise<void> = Promise.resolve();

/** The adjustable bounds of the request in hand: the defaults, or lower ones the host asks for (a test). */
type Limits = Record<"maxRecognizedPages" | "maxRecognitionPixels" | "pageMs" | "recognitionFileMs" | "textFileMs", number>;
let limits: Limits = { ...bounds };

function requestLimits(raw: unknown): Limits {
  const asked = raw && typeof raw === "object" ? raw as Record<string, unknown> : {};
  const lower = (key: keyof Limits) => {
    const value = Number(asked[key]);
    return Number.isFinite(value) && value > 0 ? Math.min(bounds[key], value) : bounds[key];
  };
  return { maxRecognizedPages: lower("maxRecognizedPages"), maxRecognitionPixels: lower("maxRecognitionPixels"), pageMs: lower("pageMs"), recognitionFileMs: lower("recognitionFileMs"), textFileMs: lower("textFileMs") };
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
    const options = { recognize: value.recognize === true, paced: value.paced === true, workers: Number(value.workers) || 1 };
    try {
      const result = value.kind === "image" ? await readImage(id, bytes, options) : await readPdf(id, bytes, options);
      send({ type: "read", id, result });
    } catch (error) {
      const failure = error instanceof ReadFailure ? error : null;
      send({ type: "failed", id, reason: failure?.reason ?? "unreadable", detail: message(error) });
      // A page that ran past its time may still be recognizing: this process
      // is not trusted to go on. The host starts a fresh one for the next file.
      if (failure?.reason === "timed-out" || failure?.reason === "out-of-memory" || failure?.reason === "no-recognition") setTimeout(() => process.exit(0), 50);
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

// A changed parent means the host is gone (a utility process whose app went away).
const parent = process.ppid;
setInterval(() => { if (process.ppid !== parent) process.exit(0); }, 2_000).unref();

// Reading is background work: the lowest priority, below the app and the person's other work.
try { setPriority(0, 19); } catch { /* Not permitted here; run at normal priority. */ }

send({ type: "ready", heapLimit: getHeapStatistics().heap_size_limit });
