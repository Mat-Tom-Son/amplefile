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
  /** A page whose text layer holds fewer letters and digits than this may be read from its picture too. */
  minTextLayerCharacters: 16,
  /**
   * A rendered page with less ink than this share of its pixels is blank and
   * is not recognized. (A page with a short text layer, such as a title page
   * or "Appendix B", is recognized only when it also draws a picture.)
   */
  minInkShare: 0.0005,
  /** Pages recognized per file; pages past it are counted as skipped for the budget. */
  maxRecognizedPages: 100,
  /** The most pixels recognized for one page or picture: a picture is scaled down to it, a page rendered at most this large. */
  maxRecognitionPixels: 12_000_000,
  /**
   * A picture is first looked at this small (a fast reading of a scaled-down
   * copy): only when that finds text is it read in full. Most photographs
   * cost the first look alone.
   */
  firstLookPixels: 1_000_000,
  /** A first look that takes longer than this is a picture full of detail, not a document: it gives no text. */
  firstLookMs: 3_000,
  /**
   * A picture less than this share of which is near its most common gray
   * level (its paper) is a photograph, not a document: recognition is not
   * tried. Measured on a 0.1-megapixel copy: documents, receipts, and
   * screenshots 0.64 (a phone photo of a page) to 1.0, median 0.91;
   * photographs median 0.39 to 0.42.
   */
  minPaperShare: 0.5,
  /**
   * A picture at least this share of which is its paper, with at least
   * `plainInkShare` of marks far from it, is read in full at once, without a
   * first look: a page or a screenshot (measured on 200 synthetic ones: paper
   * 0.91, marks 5.7 to 6.5%). A picture with fewer marks than `minInkShare` (a sky, a wall)
   * holds no text and is not recognized.
   */
  plainPaperShare: 0.8,
  plainInkShare: 0.005,
  /** A page is rendered at this resolution, or less when that would pass the pixel bound. */
  renderDpi: 200,
  /** A picture file claiming more pixels than this, or a side longer than `maxImageSide`, is not decoded (`too-large`). */
  maxImagePixels: 64_000_000,
  maxImageSide: 30_000,
  /**
   * The largest picture embedded in a PDF that PDF.js decodes; bigger ones are
   * left out of the drawing (a page drawing nothing else is counted as
   * skipped). 36 megapixels holds an A4 or letter page scanned at 600 dpi, a
   * scanner's usual top setting; how many pictures a page may draw is bounded
   * by the reader's memory (`memoryBytes`), not by a count.
   */
  maxPdfImagePixels: 36_000_000,
  /** Picture files larger than this are `too-large`. */
  maxImageBytes: 64 * 1024 * 1024,
  /** A picture's full reading gives no text past this long; it is not tried again until it changes. */
  pictureMs: 20_000,
  /** One PDF page's recognition gives no text past this long. */
  pageMs: 60_000,
  /** One file's recognition stops after this long: the pages read are kept, the rest counted as skipped. */
  recognitionFileMs: 10 * 60_000,
  /** Reading one PDF's text layer stops after this long, and the file is tried again later. */
  textFileMs: 60_000,
  /**
   * The reader's whole memory (resident size), checked by the host four times a
   * second while it reads: past it the reader is ended and the file recorded
   * `too-large` until it changes. Measured, a ten-page 300-dpi scan peaks
   * at 0.8 to 0.9 GB with two recognition threads; PDFs whose pictures or
   * streams would expand to gigabytes are stopped here.
   */
  memoryBytes: 1_536 * 1024 * 1024,
  /** The reader ends itself past this, should the host not have (a host that stopped answering). */
  memoryBackstopBytes: 2_048 * 1024 * 1024,
  /** Mean confidence (0–100) below which recognized text is not indexed: the page gives no text. */
  minConfidence: 70,
  /**
   * A reading whose words of three or more characters look, in more than this
   * share, like another script read as Latin (`wrongScriptWord`) is not kept.
   */
  maxWrongScriptShare: 0.25,
  /** A line in which this share of words or more look so is dropped from a reading that is kept. */
  wrongScriptLineShare: 0.3,
  /** A kept reading holds at least this many words of three or more letters: a stroke read as "yd" is not text. */
  minWords: 2,
});

/**
 * The languages recognition reads, in the order tried: the Latin models
 * together, German first (with English or Spanish first, umlauts came back
 * as accents: "Gebühren" as "Gebuhren" or "Gebúhren"), then Japanese. One
 * model file each, the `4.0.0_best_int` variant (LSTM only, 8-bit).
 */
export const recognitionLanguages = Object.freeze({
  latin: ["deu", "spa", "eng"] as const,
  other: ["jpn"] as const,
});

/** Picture files read by recognition, by name; the format itself comes from the bytes. */
export const recognizedImageExtensions: ReadonlySet<string> = new Set([".png", ".jpg", ".jpeg", ".jpe", ".jfif", ".gif", ".webp", ".bmp", ".avif"]);

const words = (text: string) => text.split(/\s+/u).map((word) => word.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "")).filter((word) => word.length >= 3 && /\p{L}/u.test(word));

/**
 * The look of another script read as Latin, inside one word: a digit between
 * small letters ("Co6paHue", "y6opKy"), a capital, one small letter, and a
 * capital ("XnnbLoB", "MoHT"), a word ending in a capital after a small letter,
 * or a run of capitals inside small letters ("MopToBbIÄ"). Ordinary words do
 * not: "iPhone", "McDonald", "getElementById", "KMnO4", "M8X40", "10kg".
 */
export function wrongScriptWord(word: string): boolean {
  if (/\p{Ll}\d+\p{Ll}/u.test(word)) return true;
  if (/\p{Lu}\p{Ll}\p{Lu}/u.test(word.slice(1))) return true;
  if (word.length >= 4 && /\p{Ll}\p{Lu}$/u.test(word)) return true;
  if (/\p{Ll}\p{Lu}{2,}\p{Ll}/u.test(word)) return true;
  return false;
}

/** The share of a text's words of three or more characters that look like another script read as Latin. */
export function wrongScriptShare(text: string): number {
  const all = words(text);
  return all.length ? all.filter(wrongScriptWord).length / all.length : 0;
}

/**
 * What of a confident reading is kept: lines that look like another script
 * read as Latin are dropped (a page in English and Russian keeps its
 * English), and the rest must hold `minWords` words and not look so as a
 * whole. Null when nothing is kept.
 */
export function keptReading(text: string): string | null {
  const lines = text.split("\n").filter((line) => {
    const all = words(line);
    return all.length < 2 || all.filter(wrongScriptWord).length / all.length < indexReaderBounds.wrongScriptLineShare;
  });
  const kept = lines.join("\n");
  if (words(kept).length < indexReaderBounds.minWords) return null;
  if (wrongScriptShare(kept) > indexReaderBounds.maxWrongScriptShare) return null;
  return kept;
}

/** Whether a first look found something worth reading in full: confident words, or many words (another script). */
export function firstLookFindsText(reading: { text: string; confidence: number }): boolean {
  const count = words(reading.text).length;
  return (reading.confidence >= 60 && count >= 3) || count >= 15;
}
