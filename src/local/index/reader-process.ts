/**
 * The index reader process (docs/index-and-recall.md): reads a PDF's text
 * with PDF.js, out of the host, so a PDF that makes PDF.js hang, loop, or run
 * out of memory ends this process, never the app.
 *
 * It runs as an Electron utility process in the packaged app and as a forked
 * Node child in tests and the development API (index-worker-process.ts). The
 * host (reader.ts) owns every decision: when to start it, the deadline, what
 * a failure means, and every word shown. It hands over the bytes it read, so
 * this process opens no file of the person's. Scans and mixed text/image pages are rendered in memory for local OCR.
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
import { openReaderChannel } from "./reader-channel.js";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";

import { indexReaderBounds as bounds } from "./reader-contract.js";

const serve = await openReaderChannel();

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

type PdfPage = import("pdfjs-dist/types/src/display/api.js").PDFPageProxy;

/** The determinant gives the painted area of an image's PDF unit square, including enclosing Forms.
 * Count tiled images together. Tiny decorations on a text page need no OCR pass. */
async function hasSubstantialImage(page: PdfPage): Promise<boolean> {
  const { fnArray, argsArray } = await page.getOperatorList();
  const ops = pdfjs.OPS;
  const [x0, y0, x1, y1] = page.view;
  const threshold = Math.abs((x1 - x0) * (y1 - y0)) * 0.01;
  let scale = 1, painted = 0;
  const stack: number[] = [];
  const areaScale = (m: ArrayLike<number>) => Math.abs(m[0]! * m[3]! - m[1]! * m[2]!);
  for (let i = 0; i < fnArray.length; i++) {
    const op = fnArray[i], args = argsArray[i];
    if (op === ops.save || op === ops.paintFormXObjectBegin) {
      stack.push(scale);
      if (op === ops.paintFormXObjectBegin && args?.[0]) scale *= areaScale(args[0]);
    } else if (op === ops.restore || op === ops.paintFormXObjectEnd) {
      scale = stack.pop() ?? 1;
    } else if (op === ops.transform) {
      scale *= areaScale(args);
    } else if (op === ops.paintImageXObject || op === ops.paintInlineImageXObject || op === ops.paintImageMaskXObject) {
      painted += scale;
    } else if (op === ops.paintImageXObjectRepeat || op === ops.paintImageMaskXObjectRepeat ||
        op === ops.paintImageMaskXObjectGroup || op === ops.paintInlineImageXObjectGroup) {
      // PDF.js can combine several paints into one operation. Inspect the rendered result.
      return true;
    }
    if (painted > 0 && painted >= threshold) return true;
  }
  return false;
}

function addRecognizedLines(native: string, recognized: string): string {
  if (!native.trim()) return recognized;
  const words = (line: string) => line.normalize("NFKC").toLowerCase().match(/[\p{L}\p{M}\p{N}]+/gu)?.join(" ") ?? "";
  const searchable = " " + words(native) + " ";
  const additions = recognized.split(/\r?\n/u).filter(line => {
    const normalized = words(line);
    return normalized && !searchable.includes(" " + normalized + " ");
  });
  return additions.length ? native + "\n" + additions.join("\n") : native;
}

async function read(bytes: Uint8Array, ocr: boolean, from: number, ocrPages: number, limit?: number): Promise<Record<string, unknown>> {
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
    for (let number = from; number <= Math.min(pageCount, limit ? from + limit - 1 : bounds.maxPdfPages); number++) {
      let text = "";
      try {
        const page = await document.getPage(number);
        try {
          let items: import("pdfjs-dist/types/src/display/api.js").TextContent["items"];
          try { items = (await page.getTextContent()).items; }
          catch (error) {
            if (!ocr) throw error;
            truncated = true;
            items = [];
          }
          for (const item of items) {
            if (!("str" in item)) continue;
            text += item.hasEOL ? `${item.str}\n` : item.str;
            if (characters + text.length >= bounds.maxPdfCharacters) break;
          }
          if (ocr && (!text.trim() || await hasSubstantialImage(page))) {
            // The batch's recognition limit: the host asks for the rest from this page.
            if (ocrPages === 0) {
              // The recognition budget is spent. Keep selectable text, including later digital pages.
              truncated = true;
            } else {
              if (recognized >= ocrPages) break;
              recognized++;
              const unit = page.getViewport({ scale: 1 });
              const scale = Math.min(2.5, Math.sqrt(maxOcrPixels / (unit.width * unit.height)));
              const viewport = page.getViewport({ scale });
              const canvas = createCanvas(Math.max(1, Math.floor(viewport.width)), Math.max(1, Math.floor(viewport.height)));
              try {
                await page.render({ canvas: canvas as unknown as HTMLCanvasElement, viewport }).promise;
                text = addRecognizedLines(text, await recognizeCanvas(canvas));
              }
              // Skia's surface is freed only when collected; native memory never prompts a collection.
              finally { canvas.width = canvas.height = 1; }
            }
          }
        } finally {
          page.cleanup();
        }
      } catch {
        // A failed render or an unreadable image must not discard the native text we already read.
        truncated = true;
        if (!text.trim()) { pages.push(null); continue; }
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

serve(async message => {
  const value = message as { type?: unknown; bytes?: unknown; format?: ReaderFormat; ocr?: boolean; from?: unknown; limit?: number; ocrPages?: unknown } | null;
  const from = value?.from ?? 1, ocrPages = value?.ocrPages ?? bounds.maxRecognizedPdfPages;
  if (value?.type !== "read" || !(value.bytes instanceof Uint8Array) || !Number.isSafeInteger(from) || (from as number) < 1
    || (value.limit !== undefined && (!Number.isSafeInteger(value.limit) || value.limit < 1 || value.limit > bounds.pdfBatchPages))
    || !Number.isSafeInteger(ocrPages) || (ocrPages as number) < 0 || (value.format === "tiff" && ocrPages === 0)) { throw new Error("Invalid reader request."); }
  // Anything thrown here is not an answer: the process ends, and the host says `reader-ended`.
  const result = value.format === "tiff" ? readTiff(value.bytes, from as number, ocrPages as number)
    : value.format && value.format !== "pdf" ? readDocument(value.bytes, value.format)
    : read(value.bytes, value.ocr !== false, from as number, ocrPages as number, value.limit);
  // Each request gets its own OCR engine: WebAssembly memory only grows, so a kept one would carry every page before.
  return result.finally(releaseEngine);
});
