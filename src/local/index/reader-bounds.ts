/**
 * Bounds of the index reader (docs/index-and-recall.md), shared by the host
 * (reader.ts) and the reader process (reader-process.ts). No imports.
 */

export const indexReaderBounds = Object.freeze({
  /** PDF pages read for text; later pages are left out and the file is marked read in part. */
  maxPdfPages: 500,
  /** Characters kept from one page's text (a text layer or what recognition read). */
  maxPageCharacters: 256 * 1024,
  /** Characters kept from one file; past it the rest is left out. */
  maxFileCharacters: 16 * 1024 * 1024,
  /** A page whose text layer holds fewer letters and digits than this is read from its picture. */
  minTextLayerCharacters: 16,
  /** Pages recognized per file; pages past it are counted as skipped for the budget. */
  maxRecognizedPages: 100,
  /** The most pixels recognized for one page or picture: a picture is scaled down to it, a page rendered at most this large. */
  maxRecognitionPixels: 12_000_000,
  /** A page is rendered at this resolution, or less when that would pass the pixel bound. */
  renderDpi: 200,
  /** A picture file claiming more pixels than this, or a side longer than `maxImageSide`, is not decoded (`too-large`). */
  maxImagePixels: 64_000_000,
  maxImageSide: 30_000,
  /** The largest picture embedded in a PDF that PDF.js decodes; bigger ones are left out of the drawing. */
  maxPdfImagePixels: 50_000_000,
  /** Picture files larger than this are `too-large`. */
  maxImageBytes: 64 * 1024 * 1024,
  /** One page's or picture's recognition stops after this long, and the file is tried again later. */
  pageMs: 60_000,
  /** One file's recognition stops after this long, and the file is tried again later. */
  recognitionFileMs: 10 * 60_000,
  /** Reading one PDF's text layer stops after this long, and the file is tried again later. */
  textFileMs: 60_000,
  /**
   * Mean confidence (0–100) below which recognized text is not indexed: the
   * page is counted as producing no text. Measured on the spike's pages: text
   * the model can read scores 69 to 96; a page in a script it was not given
   * (Japanese read as Latin) 15 to 19.
   */
  minConfidence: 60,
});

/**
 * The languages recognition reads, in the order tried: the Latin models
 * together (English, Spanish, German), then Japanese when the Latin reading
 * scores below the confidence floor. One model file each, the
 * `4.0.0_best_int` variant (LSTM only, 8-bit).
 */
export const recognitionLanguages = Object.freeze({
  latin: ["eng", "spa", "deu"] as const,
  other: ["jpn"] as const,
});

/** Picture files read by recognition, by name; the format itself comes from the bytes. */
export const recognizedImageExtensions: ReadonlySet<string> = new Set([".png", ".jpg", ".jpeg", ".jpe", ".jfif", ".gif", ".webp", ".bmp", ".avif"]);
