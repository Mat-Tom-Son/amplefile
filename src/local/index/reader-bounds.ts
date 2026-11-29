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
   * page is counted as producing no text. Measured: pages read in their own
   * script scored 87 to 96 (a page scanned at 75 dpi, read with 66% of its
   * words, 71); pages in a script no bundled model has scored 63 (Russian), 67
   * (Greek), and 28 (Arabic) read as Latin; Japanese read as Latin 15 to 19; a
   * photograph with no text 29.
   */
  minConfidence: 70,
  /**
   * A reading in which more than this share of words look like no word (a
   * digit inside letters, a capital after a small letter: "Co6paHue") is
   * another script read as this one, however confident: Russian read as Latin
   * had 65% such words, the pages read in their own script at most 5.4%.
   */
  maxOddWordShare: 0.2,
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

/** The share of words of three or more characters that look like no word: a digit inside letters, or a capital after a small letter. */
export function oddWordShare(text: string): number {
  const words = text.split(/\s+/u).map((word) => word.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "")).filter((word) => word.length >= 3 && /\p{L}/u.test(word));
  if (!words.length) return 0;
  // "1gal", "2nd", "10kg" are ordinary; "Co6paHue" and "XnnbLoB" are another script read as Latin.
  const odd = words.filter((word) => (/\p{L}\d|\d\p{L}/u.test(word) && !/^\d+\p{L}{1,3}$/u.test(word)) || /\p{Ll}\p{Lu}/u.test(word));
  return odd.length / words.length;
}
