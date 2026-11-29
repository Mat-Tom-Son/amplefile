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
  /** A page whose text layer holds fewer letters and digits than this is read from its picture when it draws one (a title page, "Appendix B"), or when it draws anything at all and has no text layer. */
  minTextLayerCharacters: 16,
  /**
   * A page whose text layer holds fewer letters and digits than this (a Bates
   * number, a fax header, "Page 2 of 9") is read from its picture too when a
   * picture covers at least `minPictureCover` of it: a scan with a stamp. Its
   * text layer is kept either way.
   */
  maxStampCharacters: 200,
  minPictureCover: 0.5,
  /**
   * A rendered page with less ink than this share of its pixels is blank and
   * is not recognized; so is a picture with fewer marks than this (a sky, a
   * wall).
   */
  minInkShare: 0.0005,
  /** Pages recognized per file; pages past it are counted as not read. */
  maxRecognizedPages: 100,
  /** The most pixels recognized for one page or picture: a picture is scaled down to it, a page rendered at most this large. */
  maxRecognitionPixels: 12_000_000,
  /**
   * A picture is first looked at this small: its rows of text are counted
   * (`textRows`), and when it is not plainly a page it is read briefly this
   * small. Only then is it read in full.
   */
  firstLookPixels: 1_000_000,
  /** A first reading that takes longer than this is a picture full of detail, not a document: it gives no text. */
  firstLookMs: 3_000,
  /**
   * A picture in which no row of text is found is not recognized: most
   * photographs, skies, fabrics, drawings, and barcodes. One row is enough (a
   * caption, a label): the first look reads only the rows found, so a
   * photograph with a few chance rows costs little.
   */
  minTextRows: 1,
  /**
   * A picture with `plainTextRows` rows or more in which fewer than this
   * share of its letter-sized marks stand in rows is clutter (foliage,
   * gravel, noise) whose rows are chance: it is not recognized. Measured:
   * pictures with text and that many rows 0.06 or more (a page in low light;
   * pages and screenshots 0.3 to 0.98); dense textures 0.03 or less.
   */
  minRowShare: 0.045,
  /**
   * A picture with less than this share of its letter-sized marks in rows,
   * and less than `plainPaperShare` of it paper, is cluttered (a sign in a
   * street, a label on a box, a page on a desk): its
   * full reading keeps only its rows. Any other is read whole, so a slightly
   * tilted page or small type loses nothing.
   */
  clutteredRowShare: 0.3,
  /** A cluttered picture's full reading has this long (its text is short: a sign, a label). */
  clutteredMs: 8_000,
  /**
   * A picture with this many rows or more, at least `plainPaperShare` of it
   * its tiles' paper, is plainly a page or a screenshot: it is read in full at
   * once, without the brief first reading.
   */
  plainTextRows: 20,
  plainPaperShare: 0.85,
  /** A page is rendered at this resolution, or less when that would pass the pixel bound. */
  renderDpi: 200,
  /**
   * A picture file claiming more pixels than this, or a side longer than
   * `maxImageSide`, is not decoded (`too-large`). Decoding holds every pixel
   * at once, four bytes each: 120 megapixels (an A2 page at 600 dpi; A3 at 600
   * dpi is 70) is 480 MB, which with recognition stays inside the reader's
   * memory bound. Past it, decoding itself is what is unsafe.
   */
  maxImagePixels: 120_000_000,
  maxImageSide: 30_000,
  /**
   * The largest picture embedded in a PDF that PDF.js decodes; a bigger one is
   * left out of the drawing, and a page that then draws nothing is counted as
   * not read for its size (never blank). 72 megapixels holds an A3 page scanned
   * at 600 dpi (70); how many pictures a page may draw is bounded by the
   * reader's memory (`memoryBytes`), not by a count.
   */
  maxPdfImagePixels: 72_000_000,
  /** Picture files larger than this are `too-large`. */
  maxImageBytes: 64 * 1024 * 1024,
  /** A picture's reading gives no text past this long; it is not tried again until it changes. */
  pictureMs: 20_000,
  /** One PDF page's recognition gives no text past this long. */
  pageMs: 60_000,
  /** One file's recognition stops after this long, and the pages not read wait for the folder's next pass. */
  recognitionFileMs: 10 * 60_000,
  /** Reading one PDF's text layer stops after this long, and the file is tried again later. */
  textFileMs: 60_000,
  /**
   * The reader's resident memory (all of it, as the system counts it), read by
   * the host four times a second while it reads. Past it the reader is ended:
   * a PDF's recognition goes on from the next page in a fresh reader with one
   * thread, a page that cannot be read in a fresh reader on its own is counted
   * as not read for its size, and any other file is recorded `too-large`
   * until it changes.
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
 * The languages recognition reads: the Latin models together, English first;
 * the same with German first, for a reading that looks German (with English
 * first, umlauts came back as accents: "Gebühren" as "Gebuhren" or
 * "Gebúhren"); and Japanese. One model file each, the `4.0.0_best_int`
 * variant (LSTM only, 8-bit).
 */
export const recognitionLanguages = Object.freeze({
  latin: ["eng", "spa", "deu"] as const,
  german: ["deu", "spa", "eng"] as const,
  other: ["jpn"] as const,
});

/**
 * Common German words that are not also words of French, Spanish, Portuguese,
 * or English ("des", "die", "den", "es", "am", "im", "sie", "das", and "bis"
 * are, and are left out).
 */
const germanWords = new Set(["der", "und", "ist", "nicht", "mit", "auf", "dem", "ein", "eine", "einen", "einer", "zu", "von", "fur", "für", "uber", "über", "ueber", "sich", "wird", "werden", "wurde", "bei", "nach", "wegen", "auch", "oder", "sind", "wir", "zum", "zur", "vom", "aus", "dass", "daß", "noch", "ich", "nur", "kein", "keine", "bitte", "gegen", "unter", "zwischen"]);

/** Letter groups of German words: where an umlaut misread as an accent sits beside them, the word is German. */
const germanLetters = /sch|tz|ck|pf|chen|lich|keit|heit|ung|zahl|geb|uhr|ühr|äh|öh|üh|stra|platz|gebuhr/iu;

/**
 * Whether a reading looks German, and so is read again German first (which
 * keeps umlauts): one word in twelve or more is a common German word, or a
 * German letter (ä, ö, ü, ß) was read, or a word with German letter groups
 * carries an acute accent where an umlaut was ("Stromzáhler", "Múllgebúhr").
 */
export function looksGerman(text: string): boolean {
  if (/[äöüßÄÖÜ]/u.test(text)) return true;
  const all = text.toLowerCase().split(/[^\p{L}]+/u).filter(Boolean);
  if (all.some((word) => /[áóú]/u.test(word) && germanLetters.test(word))) return true;
  if (all.length < 5) return false;
  return all.filter((word) => germanWords.has(word)).length / all.length >= 1 / 12;
}

/** A copy the host makes of a PDF for the reader (reader-copies.ts): a UUID and `.pdf`, and nothing else. */
export const readerCopyName = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.pdf$/u;

/** Picture files read by recognition, by name; the format itself comes from the bytes. */
export const recognizedImageExtensions: ReadonlySet<string> = new Set([".png", ".jpg", ".jpeg", ".jpe", ".jfif", ".gif", ".webp", ".bmp", ".avif"]);

const words = (text: string) => text.split(/\s+/u).map((word) => word.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "")).filter((word) => word.length >= 3 && /\p{L}/u.test(word));

/**
 * The look of another script read as Latin, inside one word: a digit between
 * small letters ("Co6paHue", "y6opKy") or after a capital ("C6opbi"), "bI"
 * (Cyrillic ы, "BbIX"), a capital, one small letter, and a
 * capital ("XnnbLoB", "MoHT"), a word ending in a capital after a small letter,
 * or a run of capitals inside small letters ("MopToBbIÄ"). Ordinary words do
 * not: "iPhone", "McDonald", "getElementById", "KMnO4", "M8X40", "10kg".
 */
export function wrongScriptWord(word: string): boolean {
  if (/\p{Ll}\d+\p{Ll}/u.test(word)) return true;
  // A capital, a numeral, and a small letter ("C6opbi"); a small b before a capital I ("BbIX", Cyrillic ы).
  if (/\p{Lu}\d\p{Ll}/u.test(word) || /bI/u.test(word)) return true;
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

/**
 * Lines (their indexes) set in capitals within a reading mostly in small
 * letters: a heading ("CONFIDENTIAL INFORMATION"), or another script read as
 * Latin ("BERERRNERICERHEZ RET LOHICEXDI", "EREDO=DDN-RE=ZA TAX TEED"). Which
 * one is told by reading the page in that script (reader-process.ts).
 */
export function shoutedLines(text: string): number[] {
  const letters = text.match(/\p{L}/gu) ?? [];
  if (!letters.length || letters.filter((letter) => letter !== letter.toUpperCase()).length / letters.length < 0.6) return [];
  const found: number[] = [];
  text.split("\n").forEach((line, index) => {
    const lineLetters = line.match(/\p{L}/gu) ?? [];
    if (lineLetters.length >= 6 && lineLetters.filter((letter) => letter === letter.toUpperCase() && letter !== letter.toLowerCase()).length / lineLetters.length >= 0.7) found.push(index);
  });
  return found;
}

/**
 * Whether a first look found something worth reading in full: confident
 * words, or many words read with some confidence (another script, or a page
 * turned). Many words at a confidence below 30 are clutter read as letters.
 */
export function firstLookFindsText(reading: { text: string; confidence: number }): boolean {
  const count = words(reading.text).length;
  return (reading.confidence >= 60 && count >= 3) || (reading.confidence >= 30 && count >= 15);
}
