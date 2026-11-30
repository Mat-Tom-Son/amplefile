/**
 * What the index reader and its host agree on (docs/index-and-recall.md): the
 * reader's version, its bounds, the closed list of reasons a PDF is not read,
 * and the host's words for each. No imports: the reader process, the host,
 * and the window all read it.
 */

/**
 * Bumped whenever the reader or its libraries change. A PDF recorded as not
 * read by another version is read again once.
 */
export const indexReaderVersion = 4;

export const indexReaderBounds = Object.freeze({
  /** A PDF larger than this is not read (`too-large`). */
  maxPdfBytes: 64 * 1024 * 1024,
  /** Pages read; later pages are left out and the file is marked read in part. */
  maxPdfPages: 500,
  /** Pages recognized (OCR) in one request: a dense letter page takes about 3 s, so a batch about 25 s. */
  pdfBatchPages: 8,
  /** Pages recognized in one PDF, all batches together; later pages are left out and the file is marked read in part. */
  maxRecognizedPdfPages: 300,
  /** Characters kept from one PDF, all its pages together. */
  maxPdfCharacters: 16 * 1024 * 1024,
  /** One request's time, the reader's start included; past it the reader is ended (`timed-out`). */
  requestMs: 60_000,
  /** An idle reader ends after this long. */
  idleMs: 30_000,
  /** The reader's JavaScript heap; past it the reader ends (`reader-ended`). */
  heapMb: 512,
  /** Includes decoded images, WebAssembly and other native allocations outside the JS heap. */
  residentBytes: 1024 * 1024 * 1024,
});

/**
 * Why a PDF was not read, besides `too-large` (its own file status).
 * `damaged` and `locked` are the reader's answer about the bytes, recorded at
 * once. `timed-out` and `reader-ended` could be collateral, so they are
 * recorded only when a fresh reader fails the same bytes a second time.
 */
export const pdfNotReadReasons = ["damaged", "locked", "timed-out", "reader-ended"] as const;
export type PdfNotReadReason = typeof pdfNotReadReasons[number];

export function isPdfNotReadReason(value: unknown): value is PdfNotReadReason {
  return (pdfNotReadReasons as readonly unknown[]).includes(value);
}

/** The host's words for PDFs not read, by reason: "2 PDFs need a password". */
export function pdfNotReadText(reason: PdfNotReadReason, count: number): string {
  const pdfs = `${count} ${count === 1 ? "PDF" : "PDFs"}`;
  switch (reason) {
    case "damaged": return `${pdfs} could not be read: damaged`;
    case "locked": return `${pdfs} ${count === 1 ? "needs" : "need"} a password`;
    case "timed-out": return `${pdfs} took too long to read`;
    case "reader-ended": return `${pdfs} stopped the PDF reader`;
  }
}

/** The host's words when the reader would not start. */
export const pdfReaderUnavailableText = "PDFs are not read: the PDF reader could not start, and is tried again when AmpleFile next opens";
