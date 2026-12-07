import type { WebContents } from "electron";
import { indexReaderBounds } from "../../src/local/index/reader-contract.js";
import type { BrowserFrame } from "./browser-frames.js";

/** Fetch only the selected PDF document through its own browser session. Parse in the bounded utility process. */
export async function readBrowserPdf(contents: WebContents, frame: BrowserFrame, first: number, signal?: AbortSignal) {
  if (frame.mimeType !== "application/pdf") throw new Error("This frame does not contain a PDF document.");
  if (!Number.isSafeInteger(first) || first < 1) throw new Error("Choose a PDF page starting at 1.");
  const bytes = await pdfBytes(contents, frame, signal);
  signal?.throwIfAborted();
  const { createDesktopIndexReader } = await import("./index-worker-launcher.js");
  const reader = createDesktopIndexReader();
  try {
    const result = await reader.readPdfPages(bytes, first, signal);
    signal?.throwIfAborted();
    if (result.outcome !== "read") throw new Error(`Could not read PDF text (${result.outcome === "not-read" ? result.reason : result.outcome}).`);
    if (!result.pages.length) throw new Error(`This PDF contains ${result.pageCount} pages.`);
    const end = first + result.pages.length - 1;
    return [`PDF pages ${first}–${end} of ${result.pageCount}.`, ...result.pages.map((text, index) => `Page ${first + index}\n${text || "(No selectable text)"}`),
      ...(end < result.pageCount ? [`Continue with page ${end + 1}.`] : [])].join("\n\n");
  } finally { await reader.close(); }
}

async function pdfBytes(contents: WebContents, frame: BrowserFrame, signal?: AbortSignal) {
  const resource = await contents.debugger.sendCommand("Page.getResourceContent", { frameId: frame.id, url: frame.url }, frame.session).catch(() => null);
  signal?.throwIfAborted();
  if (resource?.base64Encoded) {
    if (resource.content.length > Math.ceil(indexReaderBounds.maxPdfBytes / 3) * 4) throw new Error("The PDF exceeds the 64 MiB read limit.");
    const bytes = Buffer.from(resource.content, "base64");
    if (bytes.subarray(0, 1024).includes("%PDF-")) return bytes;
  }
  // Chromium's plugin sometimes retains only its HTML wrapper in the inspector.
  const response = await contents.session.fetch(frame.url, { cache: "force-cache", redirect: "error", ...(signal && { signal }) });
  if (!response.ok || !response.body) throw new Error("The browser could not retrieve this PDF.");
  const body = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  try {
    for (;;) {
      signal?.throwIfAborted();
      const { value, done } = await body.read();
      if (done) break;
      size += value.byteLength;
      if (size > indexReaderBounds.maxPdfBytes) throw new Error("The PDF exceeds the 64 MiB read limit.");
      chunks.push(value);
    }
  } finally { await body.cancel().catch(() => undefined); }
  return Buffer.concat(chunks, size);
}
