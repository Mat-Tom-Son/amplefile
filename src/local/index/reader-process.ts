/**
 * The index reader process (docs/index-and-recall.md): reads a PDF's text
 * with PDF.js, out of the host, so a PDF that makes PDF.js hang, loop, or run
 * out of memory ends this process, never the app.
 *
 * It runs as an Electron utility process in the packaged app and as a forked
 * Node child in tests and the development API (index-worker-process.ts). The
 * host (reader.ts) owns every decision: when to start it, the deadline, what
 * a failure means, and every word shown. It hands over the bytes it read, so
 * this process opens no file of the person's. Empty PDF pages are rendered in memory for local OCR.
 *
 * Messages, host to reader:
 *   { type: "read", bytes, from?, ocrPages? }   a PDF: pages from `from` on, recognizing at most `ocrPages`
 * Reader to host (page text, whole numbers, and closed lists only):
 *   { type: "ready" }                                  once PDF.js has loaded
 *   { type: "read", pageCount, pages: string[], truncated }   pages from `from` on; fewer when the recognition limit is reached
 *   { type: "not-read", reason: "damaged" | "locked" }
 */

import { createCanvas } from "@napi-rs/canvas";
import { recoverPdfPageTree } from "./pdf-page-recovery.js";
import { readDocument } from "./document-text.js";
import type { ReaderFormat } from "./document-formats.js";
import { maxOcrPixels, recognizeCanvas, readTiff, releaseEngine } from "./picture-text.js";
import { once } from "node:events";
import { createRequire } from "node:module";
import { setPriority } from "node:os";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { Worker } from "node:worker_threads";

import { indexReaderBounds as bounds } from "./reader-contract.js";

/**
 * Parent watch on a thread of its own, so it runs while PDF.js holds the main
 * thread: when the host is gone (the parent changed), the whole process ends.
 * A thread's own `process.exit` would end only the thread.
 */
const watch = new Worker(`const { workerData } = require("node:worker_threads");
setInterval(() => { if (process.ppid !== workerData.parent || process.memoryUsage.rss() > workerData.limit) process.kill(process.pid, "SIGKILL"); }, 250);`, { eval: true, workerData: { parent: process.ppid, limit: bounds.residentBytes } });
await once(watch, "online");
watch.unref();

interface ParentPort {
  postMessage(message: unknown): void;
  on(event: "message", listener: (event: { data: unknown }) => void): void;
}

const parentPort = (process as unknown as { parentPort?: ParentPort }).parentPort;
const send = (message: Record<string, unknown>): void => {
  if (parentPort) parentPort.postMessage(message);
  else if (process.connected) process.send?.(message);
};

// PDF.js reports damaged files on the console; those reports are not the app's.
for (const method of ["log", "info", "warn", "error", "debug"] as const) console[method] = () => undefined;

const require = createRequire(import.meta.url);
const pdfRoot = dirname(require.resolve("pdfjs-dist/package.json"));

/**
 * PDF.js decides at load whether it runs in Node, and takes an Electron
 * process other than the main one for a browser page (then it wants `fetch`
 * and a DOM). This utility process is Node, so it is named the main process
 * while PDF.js and its worker code load, and given its name back after. The
 * worker code is loaded here too, so PDF.js runs it in this thread.
 */
async function loadPdfJs() {
  const electronType = (process as unknown as { type?: string }).type;
  const rename = Boolean(process.versions.electron) && electronType !== undefined && electronType !== "browser";
  if (rename) Object.defineProperty(process, "type", { value: "browser", configurable: true, writable: true });
  try {
    const library = await import("pdfjs-dist/legacy/build/pdf.mjs");
    (globalThis as { pdfjsWorker?: unknown }).pdfjsWorker = await import(pathToFileURL(join(pdfRoot, "legacy", "build", "pdf.worker.mjs")).href);
    return library;
  } finally {
    if (rename) Object.defineProperty(process, "type", { value: electronType, configurable: true, writable: true });
  }
}

const pdfjs = await loadPdfJs();

async function read(bytes: Uint8Array, ocr: boolean, from: number, ocrPages: number): Promise<Record<string, unknown>> {
  const open = (data: Uint8Array) => pdfjs.getDocument({
    // A plain view: PDF.js refuses a Node Buffer.
    data,
    // Fonts and character maps come from PDF.js's own package; nothing is fetched.
    standardFontDataUrl: `${join(pdfRoot, "standard_fonts")}/`,
    cMapUrl: `${join(pdfRoot, "cmaps")}/`,
    cMapPacked: true,
    wasmUrl: `${join(pdfRoot, "wasm")}/`,
    maxImageSize: 32_000_000,
    useSystemFonts: false,
    useWorkerFetch: false,
    enableXfa: false,
    isOffscreenCanvasSupported: false,
    stopAtErrors: false,
    verbosity: 0,
  });
  // PDF.js takes ownership of its buffer. Retain the input for page-tree recovery.
  let loading = open(Uint8Array.from(bytes));
  try {
    let recovered = false;
    let document: Awaited<typeof loading.promise>;
    try {
      document = await loading.promise;
    } catch (error) {
      return { type: "not-read", reason: (error as { name?: unknown }).name === "PasswordException" ? "locked" : "damaged" };
    }
    // A broken child reference can make PDF.js count only the prefix ending at the
    // missing page. Its cached last page then rejects, even when later siblings are intact.
    if (document.numPages && !await document.getPage(document.numPages).then(() => true, () => false)) {
      const copy = await recoverPdfPageTree(bytes);
      if (copy) {
        await loading.destroy();
        loading = open(copy);
        document = await loading.promise;
        recovered = true;
      }
    }
    const pageCount = document.numPages;
    const pages: Array<string | null> = [];
    let characters = 0;
    let truncated = recovered || pageCount > bounds.maxPdfPages;
    let recognized = 0;
    for (let number = from; number <= Math.min(pageCount, bounds.maxPdfPages); number++) {
      let text = "";
      try {
        const page = await document.getPage(number);
        try {
          for (const item of (await page.getTextContent()).items) {
            if (!("str" in item)) continue;
            text += item.hasEOL ? `${item.str}\n` : item.str;
            if (characters + text.length >= bounds.maxPdfCharacters) break;
          }
          if (ocr && !text.trim()) {
            // The batch's recognition limit: the host asks for the rest from this page.
            if (recognized++ >= ocrPages) break;
            const unit = page.getViewport({ scale: 1 });
            const scale = Math.min(2.5, Math.sqrt(maxOcrPixels / (unit.width * unit.height)));
            const viewport = page.getViewport({ scale });
            const canvas = createCanvas(Math.max(1, Math.floor(viewport.width)), Math.max(1, Math.floor(viewport.height)));
            try {
              await page.render({ canvas: canvas as unknown as HTMLCanvasElement, viewport }).promise;
              text = await recognizeCanvas(canvas);
            }
            // Skia's surface is freed only when collected; native memory never prompts a collection.
            finally { canvas.width = canvas.height = 1; }
          }
        } finally {
          page.cleanup();
        }
      } catch {
        pages.push(null);
        truncated = true;
        continue;
      }
      if (characters + text.length >= bounds.maxPdfCharacters) {
        pages.push(text.slice(0, bounds.maxPdfCharacters - characters));
        truncated = true;
        break;
      }
      characters += text.length;
      pages.push(text);
    }
    if (from === 1 && pageCount > 0 && pages.length === pageCount && pages.every((page) => page === null)) return { type: "not-read", reason: "damaged" };
    return { type: "read", pageCount, pages: pages.map((page) => page ?? ""), truncated };
  } finally {
    await loading.destroy().catch(() => undefined);
  }
}

function handle(message: unknown): void {
  const value = message as { type?: unknown; bytes?: unknown; format?: ReaderFormat; ocr?: boolean; from?: unknown; ocrPages?: unknown } | null;
  const from = value?.from ?? 1, ocrPages = value?.ocrPages ?? bounds.maxRecognizedPdfPages;
  if (value?.type !== "read" || !(value.bytes instanceof Uint8Array) || !Number.isSafeInteger(from) || (from as number) < 1
    || !Number.isSafeInteger(ocrPages) || (ocrPages as number) < 1) { process.exit(1); return; }
  // Anything thrown here is not an answer: the process ends, and the host says `reader-ended`.
  const result = value.format === "tiff" ? readTiff(value.bytes, from as number, ocrPages as number)
    : value.format && value.format !== "pdf" ? readDocument(value.bytes, value.format)
    : read(value.bytes, value.ocr !== false, from as number, ocrPages as number);
  // Each request gets its own OCR engine: WebAssembly memory only grows, so a kept one would carry every page before.
  result.finally(releaseEngine).then(send, () => process.exit(1));
}

if (parentPort) {
  parentPort.on("message", (event) => handle(event.data));
} else {
  process.on("message", handle);
  // The host's end of the channel closed: it quit or died. Never linger.
  process.on("disconnect", () => process.exit(0));
}

// Indexing is background work: below the app and the person's other work.
try { setPriority(0, 10); } catch { /* Not permitted here; run at normal priority. */ }

send({ type: "ready" });
