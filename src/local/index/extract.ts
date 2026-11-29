/**
 * Text extraction and chunking for the index (docs/index-and-recall.md).
 *
 * Plain text and Markdown are chunked by paragraph into pieces of roughly
 * 200 to 400 words with a small overlap; Markdown chunks carry the headings
 * that enclose them. Word-processing documents, spreadsheets, and
 * presentations (DOCX, XLSX, PPTX and their macro and template variants) are
 * read from their own XML with a bounded in-process ZIP reader, so nothing
 * runs LibreOffice or loads the Documents tool's libraries into the host.
 * PDFs and pictures are read by the index reader, a process of its own
 * (reader.ts): a PDF's text layer with PDF.js, indexed at once, and the text
 * of pictures (`awaiting-recognition`) and of PDF pages with little or no text
 * layer (`recognitionPending`) by recognition, which comes after a folder's
 * other files are read and only adds (`recognizeIndexedPdfPages`).
 *
 * Every read is one bounded read of an already-open file that is closed
 * before anything else is awaited.
 */

import { createHash } from "node:crypto";
import { constants } from "node:fs";
import { open, stat } from "node:fs/promises";
import { basename, extname, join } from "node:path";
import { inflateRaw } from "node:zlib";
import { promisify } from "node:util";

const inflateRawAsync = promisify(inflateRaw);

import { looksBinary } from "../search.js";
import { indexReaderBounds, recognizedImageExtensions } from "./reader-bounds.js";
import type { IndexDocumentReader, IndexReaderOutcome, ReaderPage, ReaderResult } from "./reader.js";
import { copyForReader, removeReaderCopy, type ReaderCopy, type ReaderCopyProblem } from "./reader-copies.js";
import type { ChunkLocation, ContentRecognition, IndexedChunk, IndexedFileStatus } from "./store.js";

export const indexExtractionBounds = Object.freeze({
  /** Plain text and Markdown larger than this are recorded `too-large`. */
  maxTextBytes: 4 * 1024 * 1024,
  /** Office documents larger than this are recorded `too-large`. */
  maxDocumentBytes: 32 * 1024 * 1024,
  /**
   * PDFs larger than this are recorded `too-large`. Larger than an Office
   * document's bound: a PDF is read in the index reader, and a scan holds a
   * picture a page (a 100-page A4 scan at 600 dpi is 100 to 160 MB).
   */
  maxPdfBytes: 256 * 1024 * 1024,
  /** One ZIP member (such as `word/document.xml`) is inflated to at most this. */
  maxArchiveMemberBytes: 16 * 1024 * 1024,
  /** All the members one document reads, together, are inflated to at most this. */
  maxArchiveTotalBytes: 32 * 1024 * 1024,
  /** At most this many members of one document are read (slides, sheets). */
  maxArchiveMembers: 1_000,
  /** At most this many paragraphs, rows, or shared strings are read from one document. */
  maxXmlElements: 200_000,
  /** A document scan yields to the event loop after this long. */
  sliceMs: 8,
  /** A document whose scan needs more than this much of its own time is recorded `too-large`. */
  workBudgetMs: 5_000,
  /** A document whose reading, inflating included, takes longer than this is recorded `too-large`. */
  documentMs: 10_000,
  /**
   * Chunks kept per file for words: enough for 4 MiB of ordinary prose (about
   * 2,000 characters a chunk). Only the first `maxEmbeddedChunksPerFile` of
   * them are embedded, which bounds the slow part.
   */
  maxChunksPerFile: 2_000,
  maxEmbeddedChunksPerFile: 400,
  maxPdfPages: indexReaderBounds.maxPdfPages,
  /** Picture files larger than this are recorded `too-large`. */
  maxImageBytes: indexReaderBounds.maxImageBytes,
  targetWords: 300,
  maxWords: 400,
  overlapWords: 50,
  /** One chunk's text is cut at this many characters (a line with no spaces). */
  maxChunkCharacters: 8_000,
  /** One paragraph, slide paragraph, or shared string is read to at most this many characters. */
  maxBlockCharacters: 64 * 1024,
  /** One spreadsheet cell, and one row's cells together, are read to at most this many characters. */
  maxCellCharacters: 8_000,
});

export type IndexedContentKind = "text" | "code" | "markdown" | "docx" | "xlsx" | "pptx" | "pdf" | "image" | "chat";

/**
 * Kinds whose chunks get sentence vectors: prose. Source code, structured
 * data, and spreadsheets are searched by words only; a sentence embedding
 * adds little to them and costs most of the indexing time.
 */
export const embeddedContentKinds: readonly IndexedContentKind[] = ["text", "markdown", "docx", "pptx", "pdf", "image", "chat"];

/** Plain-text files read as prose; any other text file is indexed as `code` (words only). */
const proseTextExtensions = new Set(["", ".txt", ".text", ".rst", ".adoc", ".asciidoc", ".org", ".tex", ".rtf", ".eml", ".textile", ".wiki"]);

export type FileExtraction =
  /**
   * `recognitionPending`: a PDF's pages with little or no text layer, to be
   * recognized after the folder's other files (their text layer is indexed now).
   */
  | { status: "indexed"; kind: IndexedContentKind; sha256: string; chunks: IndexedChunk[]; truncated: boolean; recognition?: ContentRecognition; recognitionPending?: number[] }
  /** A picture: its text is recognized after the folder's other files are read. */
  | { status: "awaiting-recognition"; sha256: string; pages: number }
  /** The reader is paused (it failed to start): nothing was attempted, and nothing counts against the file. */
  /** Not tried: the reader is paused, or (`copyProblem`) a large PDF's copy could not be written. Nothing counts against the file. */
  | { status: "deferred"; sha256: string | null; resumesAt: number; copyProblem?: ReaderCopyProblem }
  | { status: Exclude<IndexedFileStatus, "indexed" | "pending" | "not-downloaded">; sha256: string | null }
  /** The file changed while it was read; it stays pending for the next pass. */
  | { status: "changed"; sha256: null }
  /**
   * The reader failed (not the file), or a document ran past its time: the
   * indexer tries again a few times before recording it unreadable.
   * `endedReader`: the reader process ended or stopped answering while it read
   * this file; given up on, the file is recorded `stopped-the-reader`.
   */
  | { status: "retry"; sha256: string | null; endedReader?: boolean };

const markdownExtensions = new Set([".md", ".markdown", ".mdown", ".mkd", ".mdx"]);
const wordExtensions = new Set([".docx", ".docm", ".dotx", ".dotm"]);
const sheetExtensions = new Set([".xlsx", ".xlsm", ".xltx", ".xltm"]);
const slideExtensions = new Set([".pptx", ".pptm", ".potx", ".potm"]);
/** Formats that are never text and are not extracted. */
const unsupportedExtensions = new Set([
  ".doc", ".xls", ".ppt", ".pages", ".numbers", ".key", ".rtfd",
  // Pictures recognition does not decode: HEIC needs a decoder the app does not
  // ship, TIFF can hold many pages and codecs, RAW files are camera formats.
  ".heic", ".heif", ".tif", ".tiff", ".ico", ".psd", ".raw", ".dng", ".svg",
  ".mp3", ".m4a", ".wav", ".aiff", ".flac", ".mp4", ".mov", ".m4v", ".avi", ".mkv",
  ".zip", ".gz", ".tgz", ".bz2", ".xz", ".7z", ".rar", ".dmg", ".iso", ".pkg",
  ".app", ".exe", ".dll", ".so", ".dylib", ".o", ".a", ".class", ".jar", ".wasm",
  ".sqlite", ".db", ".ttf", ".otf", ".woff", ".woff2",
]);

export function indexedContentKindForPath(path: string): IndexedContentKind | "unsupported" | "sniff" {
  const extension = extname(path).toLowerCase();
  if (markdownExtensions.has(extension)) return "markdown";
  if (wordExtensions.has(extension)) return "docx";
  if (sheetExtensions.has(extension)) return "xlsx";
  if (slideExtensions.has(extension)) return "pptx";
  if (extension === ".pdf") return "pdf";
  if (recognizedImageExtensions.has(extension)) return "image";
  if (unsupportedExtensions.has(extension)) return "unsupported";
  return "sniff";
}

/** Open and read errors that can pass; such a file is tried again a few times before it is recorded unreadable. */
const transientReadErrors = new Set(["EPERM", "EACCES", "EIO", "EBUSY", "EAGAIN", "ETIMEDOUT", "EINTR", "ENXIO", "EDEADLK", "ESTALE", "EMFILE", "ENFILE"]);

export interface ExtractOptions {
  signal?: AbortSignal;
  /** `performance.now()` past which a document is given up on this time (a retry); extraction sets it, a test may too. */
  deadline?: number;
  /** Test seam for a PDF's page text, used instead of the reader; null means PDFs are unsupported here. */
  pdfPages?: ((bytes: Buffer, signal?: AbortSignal) => Promise<string[] | null>) | null;
  /** The index reader (PDF.js and recognition, out of process); without one, PDFs and pictures are unsupported. */
  reader?: IndexDocumentReader | null;
  /**
   * Recognize now: the step after a folder's other files are read. Without
   * it a picture is reported `awaiting-recognition` when the reader
   * recognizes text.
   */
  recognize?: boolean;
  /** Whether this folder's pictures and scans are read (its setting); the reader's own switch applies too. */
  recognition?: boolean;
  /** PDFs up to this size go to the reader by message; larger ones by a copy (a test's seam; default `maxPdfBytesByMessage`). */
  pdfBytesByMessage?: number;
}

/** Whether pictures and scans are recognized for this read: the reader can, and the folder has not turned it off. */
function recognizes(options: ExtractOptions): boolean {
  return options.reader?.recognizes() === true && options.recognition !== false;
}

/**
 * One bounded read of a file the walk listed, closed before anything else
 * waits: its bytes, or why there are none.
 */
async function readFileBounded(connectedFolderRoot: string, path: string, expected: { size: number; mtimeMs: number }, limit: number): Promise<Buffer | FileExtraction> {
  if (expected.size > limit) return { status: "too-large", sha256: null };
  let handle: Awaited<ReturnType<typeof open>> | undefined;
  try {
    handle = await open(join(connectedFolderRoot, path), constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    const before = await handle.stat();
    if (!before.isFile()) return { status: "unreadable", sha256: null };
    if (before.size !== expected.size || before.mtimeMs !== expected.mtimeMs) return { status: "changed", sha256: null };
    if (before.size > limit) return { status: "too-large", sha256: null };
    const bytes = Buffer.alloc(before.size);
    let offset = 0;
    while (offset < bytes.length) {
      const { bytesRead } = await handle.read(bytes, offset, bytes.length - offset, offset);
      if (!bytesRead) break;
      offset += bytesRead;
    }
    const after = await handle.stat();
    if (offset !== before.size || after.size !== before.size || after.mtimeMs !== before.mtimeMs) return { status: "changed", sha256: null };
    return bytes;
  } catch (error) {
    if ((error as Error).name === "AbortError") throw error;
    const code = (error as NodeJS.ErrnoException).code ?? "";
    // Gone since the walk: left for the next pass. A permission or disk error
    // can pass (a drive waking, access granted later): tried again a few times.
    if (code === "ENOENT" || code === "ENOTDIR") return { status: "changed", sha256: null };
    if (transientReadErrors.has(code)) return { status: "retry", sha256: null };
    return { status: "unreadable", sha256: null };
  } finally {
    await handle?.close().catch(() => undefined);
  }
}

/**
 * What recognition added to an indexed PDF's content: the chunks read, the
 * pages' counts, and the pages not tried yet (`unread`: the file's time ran
 * out, or the reader ended partway), which wait for the next time.
 */
export type PdfRecognition =
  | { status: "recognized"; chunks: IndexedChunk[]; recognition: ContentRecognition; truncated: boolean; unread: number[] }
  | { status: "changed" | "unreadable" | "too-large" }
  | { status: "retry"; endedReader?: boolean; partial?: { chunks: IndexedChunk[]; recognition: ContentRecognition; truncated: boolean; unread: number[] } }
  | { status: "deferred"; resumesAt: number; copyProblem?: ReaderCopyProblem; partial?: { chunks: IndexedChunk[]; recognition: ContentRecognition; truncated: boolean; unread: number[] } };

/** While recognition is paused (its engine would not start), when it may be tried again; null when it is not. */
function recognitionPausedUntil(options: ExtractOptions): number | null {
  return options.reader?.recognitionResumesAt?.() ?? null;
}

/**
 * Recognizes the waiting pages of an indexed PDF whose content is `sha256`.
 * Only what recognition reads comes back, numbered on from `ordinalStart`;
 * the content's own text-layer chunks are never replaced.
 */
export async function recognizeIndexedPdfPages(
  connectedFolderRoot: string, path: string, expected: { size: number; mtimeMs: number }, sha256: string, pages: readonly number[], ordinalStart: number, options: ExtractOptions & { timeMs?: number } = {},
): Promise<PdfRecognition> {
  if (!recognizes(options)) return { status: "deferred", resumesAt: Number.POSITIVE_INFINITY };
  // Paused: the file is not opened, read, or copied until recognition may be tried again.
  const paused = recognitionPausedUntil(options);
  if (paused !== null) return { status: "deferred", resumesAt: paused };
  // Its bytes, or for a large PDF a fresh copy for this turn, removed when it ends, however it ends.
  const copy = await pdfForReader(connectedFolderRoot, path, expected, options.signal, options.pdfBytesByMessage ?? maxPdfBytesByMessage);
  if (copy.status === "not-copied") return { status: "deferred", resumesAt: Number.POSITIVE_INFINITY, copyProblem: copy.problem };
  if (copy.status !== "copied") return copy.status === "retry" ? { status: "retry" } : copy.status === "too-large" ? { status: "too-large" } : copy.status === "unreadable" ? { status: "unreadable" } : { status: "changed" };
  try {
    // Other bytes than the content's: the file changed since its text was read, and is read again from the start.
    if (copy.sha256 !== sha256) return { status: "changed" };
    const added = async (result: ReaderResult) => {
      const chunked = await chunkPagesPaced(result.pages.filter((page) => page.recognized), "pdf", undefined, ordinalStart);
      return { chunks: chunked.chunks, truncated: chunked.truncated || result.truncated, recognition: { recognized: result.recognized, withoutText: result.withoutText, skipped: 0, tooLarge: result.skipped }, unread: result.unread };
    };
    let outcome: IndexReaderOutcome;
    try {
      aborted(options.signal);
      outcome = await options.reader!.read({ kind: "pdf", mode: "pages", pages, ...copy.source, ...(options.timeMs !== undefined ? { timeMs: options.timeMs } : {}) }, options.signal);
    } catch (error) {
      // Stopped: what was read is handed on with the stop.
      const partial = (error as { partial?: ReaderResult }).partial;
      if (partial && (partial.pages.length || partial.withoutText || partial.blank || partial.skipped)) Object.assign(error as object, { recognized: await added(partial) });
      throw error;
    }
    switch (outcome.status) {
      case "unreadable": return { status: "unreadable" };
      case "too-large": return { status: "too-large" };
      // This file's failure with the reader running: its own retry, with what was read kept; it ended no reader.
      case "retry": return { status: "retry", ...(outcome.partial ? { partial: await added(outcome.partial) } : {}) };
      case "ended-reader": return { status: "retry", endedReader: true, ...(outcome.partial ? { partial: await added(outcome.partial) } : {}) };
      // Paused partway: what was read is kept, the rest waits, nothing counts against the file.
      case "unavailable": return { status: "deferred", resumesAt: outcome.resumesAt, ...(outcome.partial ? { partial: await added(outcome.partial) } : {}) };
      case "read": break;
    }
    return { status: "recognized", ...await added(outcome.result) };
  } finally {
    await removeReaderCopy(copy.path);
  }
}

/** PDFs up to this size go to the reader by message, read and hashed by the host; larger ones by a copy. */
export const maxPdfBytesByMessage = 64 * 1024 * 1024;

type PdfForReader =
  | { status: "copied"; source: { bytes: Uint8Array } | { path: string }; path?: string; sha256: string }
  | Exclude<ReaderCopy, { status: "copied" }>;

/**
 * A PDF as the reader is given it: up to `maxPdfBytesByMessage`, its bytes
 * (one bounded read, hashed in slices with a turn of the event loop between
 * them), needing no disk space; larger, a private copy (reader-copies.ts),
 * whose `path` the caller removes when the read ends.
 */
async function pdfForReader(connectedFolderRoot: string, path: string, expected: { size: number; mtimeMs: number }, signal?: AbortSignal, byMessage = maxPdfBytesByMessage): Promise<PdfForReader> {
  if (expected.size > byMessage) {
    const copy = await copyForReader(join(connectedFolderRoot, path), expected, indexExtractionBounds.maxPdfBytes, signal);
    return copy.status === "copied" ? { status: "copied", source: { path: copy.path }, path: copy.path, sha256: copy.sha256 } : copy;
  }
  const bytes = await readFileBounded(connectedFolderRoot, path, expected, byMessage);
  if (!Buffer.isBuffer(bytes)) return { status: bytes.status === "retry" || bytes.status === "too-large" || bytes.status === "unreadable" ? bytes.status : "changed" };
  const hash = createHash("sha256");
  for (let offset = 0; offset < bytes.length; offset += 1024 * 1024) {
    hash.update(bytes.subarray(offset, offset + 1024 * 1024));
    await new Promise((resolve) => setImmediate(resolve));
  }
  return { status: "copied", source: { bytes }, sha256: hash.digest("hex") };
}

/**
 * Extracts one file the walk listed. `expected` is the size and modification
 * time the walk saw: a file that differs is reported `changed` and left for
 * the next pass rather than indexed under the wrong version.
 */
export async function extractIndexableFile(
  connectedFolderRoot: string,
  path: string,
  expected: { size: number; mtimeMs: number },
  options: ExtractOptions = {},
): Promise<FileExtraction> {
  const kind = indexedContentKindForPath(path);
  if (kind === "unsupported") return { status: "unsupported", sha256: null };
  if (kind === "pdf" && (options.pdfPages === null || (!options.pdfPages && !options.reader))) return { status: "unsupported", sha256: null };
  // A picture is only read for recognition; with it turned off, it is a kind the index does not read.
  if (kind === "image" && !recognizes(options)) return { status: "unsupported", sha256: null };
  // A PDF for the reader is copied, not read into the host (reader-copies.ts).
  if (kind === "pdf" && !options.pdfPages) return extractPdfThroughReader(connectedFolderRoot, path, expected, options);
  // A picture to recognize while recognition is paused is not opened or read until it may be tried again.
  if (kind === "image" && options.recognize === true) {
    const paused = recognitionPausedUntil(options);
    if (paused !== null) return { status: "deferred", sha256: null, resumesAt: paused };
  }
  const limit = kind === "text" || kind === "markdown" || kind === "sniff" ? indexExtractionBounds.maxTextBytes
    : kind === "image" ? indexExtractionBounds.maxImageBytes
    : indexExtractionBounds.maxDocumentBytes;
  const read = await readFileBounded(connectedFolderRoot, path, expected, limit);
  if (!Buffer.isBuffer(read)) return read;
  const bytes = read;
  aborted(options.signal);
  const sha256 = createHash("sha256").update(bytes).digest("hex");
  try {
    switch (kind) {
      case "markdown":
      case "sniff": {
        if (looksBinary(bytes.subarray(0, 8192))) return { status: "binary", sha256 };
        let text: string;
        try { text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: false }).decode(bytes); } catch { return { status: "binary", sha256 }; }
        const chunked = await chunkPlainTextPaced(text, { markdown: kind === "markdown", ...(options.signal ? { signal: options.signal } : {}) });
        const textKind: IndexedContentKind = kind === "markdown" ? "markdown" : proseTextExtensions.has(extname(path).toLowerCase()) && !basename(path).startsWith(".") ? "text" : "code";
        return { status: "indexed", kind: textKind, sha256, ...chunked };
      }
      // One document's whole reading, inflating included, has a wall-clock limit.
      case "docx": return documentResult("docx", sha256, await chunkWordDocument(bytes, { ...options, deadline: options.deadline ?? performance.now() + indexExtractionBounds.documentMs }));
      case "xlsx": return documentResult("xlsx", sha256, await chunkWorkbook(bytes, { ...options, deadline: options.deadline ?? performance.now() + indexExtractionBounds.documentMs }));
      case "pptx": return documentResult("pptx", sha256, await chunkPresentation(bytes, { ...options, deadline: options.deadline ?? performance.now() + indexExtractionBounds.documentMs }));
      case "pdf": {
        if (options.pdfPages) {
          const pages = await options.pdfPages(bytes, options.signal);
          if (!pages) return { status: "unreadable", sha256 };
          return documentResult("pdf", sha256, await chunkPagesPaced(pages.map((text, index) => ({ page: index + 1, text })), "pdf", options.signal));
        }
        return { status: "unsupported", sha256 };
      }
      case "image": {
        // Recognized after the folder's other files; here only its bytes are known.
        if (options.recognize !== true) return { status: "awaiting-recognition", sha256, pages: 1 };
        const outcome = await options.reader!.read({ kind: "image", bytes }, options.signal);
        return readerExtraction("image", sha256, outcome, true, options.signal);
      }
      default: return { status: "unsupported", sha256 };
    }
  } catch (error) {
    if ((error as Error).name === "AbortError") throw error;
    // Too much work for the bound is a lasting fact about these bytes, not a failure to retry.
    if (error instanceof ExtractionBudgetExceeded) return { status: "too-large", sha256 };
    if (error instanceof ExtractionDeadlineExceeded) return { status: "retry", sha256 };
    // A helper that failed for its own reasons (timeout, could not start) is tried again later.
    if (error instanceof ExtractionHelperFailure) return { status: "retry", sha256 };
    return { status: "unreadable", sha256 };
  }
}

/**
 * A PDF's text layer through the reader: its bytes, or for a large PDF a
 * copy, hashed as it is copied, which is removed when the read ends.
 */
async function extractPdfThroughReader(connectedFolderRoot: string, path: string, expected: { size: number; mtimeMs: number }, options: ExtractOptions): Promise<FileExtraction> {
  const copy = await pdfForReader(connectedFolderRoot, path, expected, options.signal, options.pdfBytesByMessage ?? maxPdfBytesByMessage);
  // A large PDF's copy could not be written (the disk, not the file): not tried, and tried again later.
  if (copy.status === "not-copied") return { status: "deferred", sha256: null, resumesAt: Number.POSITIVE_INFINITY, copyProblem: copy.problem };
  if (copy.status !== "copied") return { status: copy.status, sha256: null };
  try {
    aborted(options.signal);
    // The text layer now; pages with little or none are recognized later, from what is read then.
    const outcome = await options.reader!.read({ kind: "pdf", mode: "text", ...copy.source }, options.signal);
    return await readerExtraction("pdf", copy.sha256, outcome, recognizes(options), options.signal);
  } finally {
    await removeReaderCopy(copy.path);
  }
}

function documentResult(kind: IndexedContentKind, sha256: string, chunked: { chunks: IndexedChunk[]; truncated: boolean } | null): FileExtraction {
  if (!chunked) return { status: "unreadable", sha256 };
  return { status: "indexed", kind, sha256, ...chunked };
}

/**
 * What the index makes of the reader's answer. A PDF's text layer is indexed
 * now, every page of it; its pages with little or no text layer wait for
 * recognition (the first `maxRecognizedPages`; the rest, and all of them when
 * recognition is off, are counted as not read). A picture's recognized text
 * is marked as read from an image.
 */
async function readerExtraction(kind: "pdf" | "image", sha256: string, outcome: IndexReaderOutcome, recognizing: boolean, signal?: AbortSignal): Promise<FileExtraction> {
  switch (outcome.status) {
    case "unreadable": return { status: "unreadable", sha256 };
    case "too-large": return { status: "too-large", sha256 };
    case "retry": return { status: "retry", sha256 };
    case "ended-reader": return { status: "retry", sha256, endedReader: true };
    case "unavailable": return { status: "deferred", sha256, resumesAt: outcome.resumesAt };
    case "read": break;
  }
  const result = outcome.result;
  // Scanned pages, and pages with a stamp's worth of text (read if a picture covers them), in page order.
  const candidates = [...new Set([...result.needsRecognition, ...result.mayNeedRecognition])].sort((a, b) => a - b);
  const pending = recognizing ? candidates.slice(0, indexReaderBounds.maxRecognizedPages) : [];
  const waiting = new Set(pending);
  // Not read: scanned pages past the per-file bound, or all of them when reading is off.
  const notRead = result.needsRecognition.filter((page) => !waiting.has(page)).length;
  const chunked = await chunkPagesPaced(result.pages, kind, signal);
  return {
    status: "indexed", kind, sha256, chunks: chunked.chunks, truncated: chunked.truncated || result.truncated,
    recognition: { recognized: result.recognized, withoutText: result.withoutText, skipped: result.skipped + notRead },
    ...(pending.length ? { recognitionPending: pending } : {}),
  };
}

// ---------------------------------------------------------------------------
// Chunking

interface Block {
  /** 1-based first and last unit (line, paragraph, row) the block covers. */
  start: number;
  end: number;
  text: string;
  words: number;
  headings: string[];
  heading: boolean;
}

function wordCount(text: string): number {
  const trimmed = text.trim();
  return trimmed ? trimmed.split(/\s+/u).length : 0;
}

/** Splits text into blocks at blank lines; Markdown headings are blocks of their own and set the heading path. */
function textBlocks(text: string, markdown: boolean): Block[] {
  const blocks: Block[] = [];
  for (const _ of textBlockSteps(text, markdown, blocks)) { /* Run to the end. */ }
  return blocks;
}

/**
 * The work of `textBlocks`, a step at a time: it pauses every few thousand
 * lines, so a caller can give the event loop back between steps. Lines are
 * found with indexOf rather than a split of the whole text.
 */
function* textBlockSteps(text: string, markdown: boolean, blocks: Block[]): Generator<void> {
  const headings: string[] = [];
  let fence: string | null = null;
  let current: { start: number; lines: string[] } | null = null;
  const flush = (end: number) => {
    if (!current) return;
    const body = current.lines.join("\n");
    if (body.trim()) blocks.push({ start: current.start, end, text: body, words: wordCount(body), headings: [...headings], heading: false });
    current = null;
  };
  let at = 0;
  let number = 0;
  for (;;) {
    let end = text.indexOf("\n", at);
    const last = end < 0;
    if (last) end = text.length;
    let line = text.slice(at, end);
    if (line.endsWith("\r")) line = line.slice(0, -1);
    number++;
    at = end + 1;
    if ((number & 2047) === 0) yield;
    if (markdown) {
      const fenceMatch = /^ {0,3}(`{3,}|~{3,})/u.exec(line);
      if (fenceMatch) fence = fence === null ? fenceMatch[1]![0]! : (fenceMatch[1]![0] === fence ? null : fence);
      const heading = fence === null && !fenceMatch ? /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/u.exec(line) : null;
      if (heading) {
        flush(number - 1);
        const level = heading[1]!.length;
        headings.splice(level - 1);
        while (headings.length < level - 1) headings.push("");
        headings.push(heading[2]!.trim());
        blocks.push({ start: number, end: number, text: line.trim(), words: wordCount(heading[2]!), headings: headings.filter(Boolean), heading: true });
        if (last) break;
        continue;
      }
    }
    if (!line.trim() && fence === null) flush(number - 1);
    else {
      current ??= { start: number, lines: [] };
      current.lines.push(line);
    }
    if (last) break;
  }
  flush(number);
}

/** Runs a step generator to its end, giving the event loop back every few milliseconds. */
async function runPaced(steps: Generator<void>, signal?: AbortSignal): Promise<void> {
  let sliceStart = performance.now();
  for (const _ of steps) {
    if (performance.now() - sliceStart > indexExtractionBounds.sliceMs) {
      await new Promise((resolve) => setImmediate(resolve));
      aborted(signal);
      sliceStart = performance.now();
    }
  }
}

/** Splits a block longer than the chunk maximum: by line when it has several, else by words. */
function splitLongBlock(block: Block, maxWords: number): Block[] {
  if (block.words <= maxWords) return [block];
  const lines = block.text.split("\n");
  if (lines.length > 1) {
    const pieces: Block[] = [];
    let start = block.start;
    let pieceLines: string[] = [];
    let pieceWords = 0;
    for (let offset = 0; offset < lines.length; offset++) {
      const words = wordCount(lines[offset]!);
      if (pieceLines.length && pieceWords + words > maxWords) {
        pieces.push({ ...block, start, end: block.start + offset - 1, text: pieceLines.join("\n"), words: pieceWords });
        start = block.start + offset; pieceLines = []; pieceWords = 0;
      }
      pieceLines.push(lines[offset]!); pieceWords += words;
    }
    if (pieceLines.length) pieces.push({ ...block, start, end: block.end, text: pieceLines.join("\n"), words: pieceWords });
    // A single line longer than the maximum is split again by words.
    return pieces.flatMap((part) => part.words > maxWords && !part.text.includes("\n") ? splitLongBlock(part, maxWords) : [part]);
  }
  const words = block.text.trim().split(/\s+/u);
  const pieces: Block[] = [];
  for (let index = 0; index < words.length; index += maxWords) {
    const text = words.slice(index, index + maxWords).join(" ");
    pieces.push({ ...block, text, words: wordCount(text) });
  }
  return pieces;
}

/**
 * Packs blocks into chunks of roughly targetWords (never more than maxWords
 * unless one unit alone is longer), starting a new chunk at a heading when
 * the current one is already substantial. A short closing block is repeated
 * at the start of the next chunk as overlap.
 */
function packBlocks(
  input: Block[],
  locate: (start: number, end: number, headings: string[]) => ChunkLocation,
  ordinalStart = 0,
  budget: number = indexExtractionBounds.maxChunksPerFile,
): { chunks: IndexedChunk[]; truncated: boolean } {
  const out = { chunks: [] as IndexedChunk[], truncated: false };
  for (const _ of packBlockSteps(input, locate, ordinalStart, budget, out)) { /* Run to the end. */ }
  return out;
}

/** The work of `packBlocks`, a step at a time (see `textBlockSteps`). */
function* packBlockSteps(
  input: Block[],
  locate: (start: number, end: number, headings: string[]) => ChunkLocation,
  ordinalStart: number,
  budget: number,
  out: { chunks: IndexedChunk[]; truncated: boolean },
): Generator<void> {
  const { targetWords, maxWords, overlapWords, maxChunkCharacters } = indexExtractionBounds;
  const blocks = input.flatMap((block) => splitLongBlock(block, maxWords));
  const chunks = out.chunks;
  let current: Block[] = [];
  let words = 0;
  let truncated = false;
  let fresh = 0;
  let cut = false;
  let steps = 0;
  const flush = (carry: boolean) => {
    if (!current.length) return;
    fresh = 0;
    if (chunks.length >= budget) { truncated = true; current = []; words = 0; return; }
    const first = current[0]!;
    const last = current.at(-1)!;
    let text = current.map((block) => block.text).join("\n\n").trim();
    // A chunk cut at the character bound marks the file truncated; later chunks still follow.
    if (text.length > maxChunkCharacters) { text = text.slice(0, maxChunkCharacters); cut = true; }
    if (text) chunks.push({ ordinal: ordinalStart + chunks.length, location: locate(first.start, last.end, first.headings), text });
    const overlap = carry && current.length > 1 && !last.heading && last.words <= overlapWords ? last : null;
    current = overlap ? [overlap] : [];
    words = overlap ? overlap.words : 0;
  };
  // Characters are counted too, so blocks with few spaces never pile up into one huge chunk.
  let characters = 0;
  for (const block of blocks) {
    if (truncated) break;
    if ((++steps & 2047) === 0) yield;
    if (block.heading && words >= 50) { flush(false); characters = current.reduce((sum, item) => sum + item.text.length, 0); }
    if (current.length && (words + block.words > maxWords || characters + block.text.length > maxChunkCharacters)) { flush(true); characters = current.reduce((sum, item) => sum + item.text.length, 0); }
    current.push(block);
    words += block.words;
    characters += block.text.length;
    fresh++;
    if (words >= targetWords || characters >= maxChunkCharacters) { flush(true); characters = current.reduce((sum, item) => sum + item.text.length, 0); }
  }
  // An overlap block left behind on its own adds nothing new.
  if (fresh) flush(false);
  out.truncated = truncated || cut;
}

/** `chunkPlainText` for a file: the same chunks, giving the event loop back every few milliseconds. */
export async function chunkPlainTextPaced(text: string, options: { markdown: boolean; signal?: AbortSignal }): Promise<{ chunks: IndexedChunk[]; truncated: boolean }> {
  const blocks: Block[] = [];
  await runPaced(textBlockSteps(text, options.markdown, blocks), options.signal);
  const out = { chunks: [] as IndexedChunk[], truncated: false };
  await runPaced(packBlockSteps(blocks, (start, end, headings) => ({
    lines: { start, end },
    ...(options.markdown && headings.length ? { headings } : {}),
  }), 0, indexExtractionBounds.maxChunksPerFile, out), options.signal);
  return out;
}

export function chunkPlainText(text: string, options: { markdown: boolean }): { chunks: IndexedChunk[]; truncated: boolean } {
  return packBlocks(textBlocks(text, options.markdown), (start, end, headings) => ({
    lines: { start, end },
    ...(options.markdown && headings.length ? { headings } : {}),
  }));
}

/** One Chat message: one chunk, or several numbered parts when it is long. */
export function chunkChatMessage(text: string): IndexedChunk[] {
  // At most 20 parts are kept, so no more text than they can hold is chunked.
  const bounded = text.length > 20 * indexExtractionBounds.maxChunkCharacters * 2 ? text.slice(0, 20 * indexExtractionBounds.maxChunkCharacters * 2) : text;
  const { chunks } = packBlocks(textBlocks(bounded, false), () => ({}), 0, 20);
  return chunks.map((chunk, index) => ({ ...chunk, location: chunks.length > 1 ? { part: index + 1 } : {} }));
}

/**
 * A document's pages, chunked page by page, giving the event loop back every
 * few milliseconds. A PDF's chunks carry their page; text recognized from a
 * picture is marked as such.
 */
async function chunkPagesPaced(pages: readonly ReaderPage[], kind: "pdf" | "image", signal?: AbortSignal, ordinalStart = 0): Promise<{ chunks: IndexedChunk[]; truncated: boolean }> {
  const out = { chunks: [] as IndexedChunk[], truncated: false };
  const budget = Math.max(0, indexExtractionBounds.maxChunksPerFile - ordinalStart);
  for (const page of pages) {
    if (out.chunks.length >= budget) { out.truncated = true; break; }
    const blocks: Block[] = [];
    await runPaced(textBlockSteps(page.text, false, blocks), signal);
    const packed = { chunks: [] as IndexedChunk[], truncated: false };
    const location: ChunkLocation = { ...(kind === "pdf" ? { page: page.page } : {}), ...(page.recognized ? { recognized: true } : {}) };
    await runPaced(packBlockSteps(blocks, () => location, ordinalStart + out.chunks.length, budget - out.chunks.length, packed), signal);
    out.chunks.push(...packed.chunks);
    out.truncated ||= packed.truncated;
    await new Promise((resolve) => setImmediate(resolve));
    aborted(signal);
  }
  return out;
}

// ---------------------------------------------------------------------------
// Office documents
//
// Office XML is untrusted input, so it is read with linear scans (indexOf for
// an opening tag, then for its close; when there is no close the scan stops)
// rather than backtracking expressions, and with a work budget: the scan gives
// the event loop back every few milliseconds and gives up, recording the file
// `too-large`, after a few seconds of its own work. Members are inflated one
// at a time on the thread pool, within a per-member and a per-archive budget.

/** Paces a long synchronous scan: yields every few milliseconds and enforces a work budget. */
class WorkPacer {
  #sliceStart = performance.now();
  #work = 0;
  #count = 0;
  constructor(private readonly signal: AbortSignal | undefined, private readonly budgetMs: number, private readonly deadline?: number) {}
  async tick(): Promise<void> {
    if (++this.#count % 256 !== 0) return;
    const now = performance.now();
    if (this.deadline !== undefined && now > this.deadline) throw new ExtractionDeadlineExceeded();
    if (now - this.#sliceStart < indexExtractionBounds.sliceMs) return;
    this.#work += now - this.#sliceStart;
    if (this.#work > this.budgetMs) throw new ExtractionBudgetExceeded();
    await new Promise((resolve) => setImmediate(resolve));
    aborted(this.signal);
    this.#sliceStart = performance.now();
  }
}

class ExtractionBudgetExceeded extends Error {
  constructor() { super("The document took too long to read."); this.name = "ExtractionBudgetExceeded"; }
}

/**
 * The document's wall-clock limit passed. That can be the machine (a starved
 * event loop, sleep) rather than the bytes, so it is retried, not recorded
 * `too-large` for good; the own-work budget above is the lasting verdict.
 */
class ExtractionDeadlineExceeded extends Error {
  constructor() { super("Reading the document ran past its time limit."); this.name = "ExtractionDeadlineExceeded"; }
}

/** A helper (a test's PDF reader) failed for reasons of its own; the file is tried again on a later pass. */
export class ExtractionHelperFailure extends Error {
  constructor(message: string) { super(message); this.name = "ExtractionHelperFailure"; }
}

interface XmlElement { attributes: string; body: string }

/**
 * The `tag` elements of `xml` in order, found with indexOf: linear in the
 * length of `xml`. A self-closing element has an empty body. Scanning stops
 * at the first element that is never closed.
 */
function* xmlElements(xml: string, tag: string, from = 0, to = xml.length): Generator<XmlElement> {
  const open = `<${tag}`;
  const close = `</${tag}>`;
  let at = from;
  while (at < to) {
    const start = xml.indexOf(open, at);
    if (start < 0 || start >= to) return;
    const next = xml[start + open.length];
    if (next !== ">" && next !== "/" && next !== " " && next !== "\t" && next !== "\n" && next !== "\r") { at = start + open.length; continue; }
    const tagEnd = xml.indexOf(">", start + open.length);
    if (tagEnd < 0 || tagEnd >= to) return;
    const attributes = xml.slice(start + open.length, tagEnd);
    if (xml[tagEnd - 1] === "/") { yield { attributes, body: "" }; at = tagEnd + 1; continue; }
    const end = xml.indexOf(close, tagEnd + 1);
    if (end < 0 || end >= to) return;
    yield { attributes, body: xml.slice(tagEnd + 1, end) };
    at = end + close.length;
  }
}

/** One attribute's value, found with indexOf. */
function xmlAttribute(attributes: string, name: string): string | undefined {
  const needle = `${name}="`;
  let at = 0;
  for (;;) {
    const found = attributes.indexOf(needle, at);
    if (found < 0) return undefined;
    const before = found === 0 ? " " : attributes[found - 1]!;
    if (before === " " || before === "\t" || before === "\n" || before === "\r") {
      const end = attributes.indexOf("\"", found + needle.length);
      return end < 0 ? undefined : decodeXml(attributes.slice(found + needle.length, end));
    }
    at = found + needle.length;
  }
}

/** The text of the `textTag` runs in `xml`, with breaks for the named empty tags, in one linear pass. */
function xmlRunText(xml: string, textTag: string, breaks: Readonly<Record<string, string>>, limit: number = indexExtractionBounds.maxBlockCharacters): string {
  let text = "";
  let at = 0;
  // Bounded by characters, so text that is later repeated (a shared string
  // in many cells) can never be large.
  while (text.length < limit) {
    const lt = xml.indexOf("<", at);
    if (lt < 0) break;
    const gt = xml.indexOf(">", lt + 1);
    if (gt < 0) break;
    let nameEnd = lt + 1;
    while (nameEnd < gt && xml[nameEnd] !== " " && xml[nameEnd] !== "/" && xml[nameEnd] !== "\t" && xml[nameEnd] !== "\n") nameEnd++;
    const name = xml.slice(lt + 1, nameEnd);
    if (name === textTag && xml[gt - 1] !== "/") {
      const next = xml.indexOf("<", gt + 1);
      if (next < 0) break;
      // An entity is at most ten characters for one, so this much raw text is
      // enough for what is left of the limit; the rest is never decoded.
      const room = (limit - text.length) * 10 + 10;
      text += decodeXml(xml.slice(gt + 1, Math.min(next, gt + 1 + room)));
      at = next;
      continue;
    }
    const replacement = breaks[name];
    if (replacement !== undefined) text += replacement;
    at = gt + 1;
  }
  return text.length > limit ? text.slice(0, limit) : text;
}

type Extracted = { chunks: IndexedChunk[]; truncated: boolean };

/** Collects blocks until the file can make no more chunks, so a huge document costs bounded work. */
class BlockCollector {
  readonly blocks: Block[] = [];
  #words = 0;
  #characters = 0;
  truncated = false;
  readonly #limit = indexExtractionBounds.maxChunksPerFile * indexExtractionBounds.maxWords;
  /** No more text than the file's chunks can hold, however few spaces it has. */
  readonly #characterLimit = indexExtractionBounds.maxChunksPerFile * indexExtractionBounds.maxChunkCharacters;
  add(block: Block): boolean {
    if (this.#words >= this.#limit || this.#characters >= this.#characterLimit || this.blocks.length >= indexExtractionBounds.maxXmlElements) { this.truncated = true; return false; }
    this.blocks.push(block);
    this.#words += block.words;
    this.#characters += block.text.length;
    return true;
  }
}

async function chunkWordDocument(bytes: Buffer, options: ExtractOptions): Promise<Extracted | null> {
  const archive = listZipEntries(bytes, (name) => name === "word/document.xml");
  const entry = archive?.entries[0];
  if (!archive || !entry) return null;
  const budget = zipBudget(options);
  const data = await inflateZipEntry(bytes, entry, budget);
  // The document's one member is past its bound: the file is too large to read.
  if (!data) throw new ExtractionBudgetExceeded();
  const xml = data.toString("utf8");
  const pacer = new WorkPacer(options.signal, indexExtractionBounds.workBudgetMs, options.deadline);
  const collector = new BlockCollector();
  const headings: string[] = [];
  let number = 0;
  for (const paragraph of xmlElements(xml, "w:p")) {
    await pacer.tick();
    number++;
    const raw = xmlRunText(paragraph.body, "w:t", { "w:tab": "\t", "w:br": "\n", "w:cr": "\n" });
    if (raw.length >= indexExtractionBounds.maxBlockCharacters) collector.truncated = true;
    const text = raw.trim();
    if (!text) continue;
    const styleAt = paragraph.body.indexOf("<w:pStyle");
    const styleEnd = styleAt < 0 ? -1 : paragraph.body.indexOf(">", styleAt);
    const style = styleEnd < 0 ? "" : xmlAttribute(paragraph.body.slice(styleAt + 9, styleEnd), "w:val") ?? "";
    const level = /^heading\s?(\d)$/iu.exec(style)?.[1] ?? (/^title$/iu.test(style) ? "1" : null);
    if (level) {
      const depth = Number(level);
      headings.splice(depth - 1);
      while (headings.length < depth - 1) headings.push("");
      headings.push(text);
    }
    if (!collector.add({ start: number, end: number, text, words: wordCount(text), headings: headings.filter(Boolean), heading: Boolean(level) })) break;
  }
  const packed = packBlocks(collector.blocks, (start, end, path) => ({ paragraphs: { start, end }, ...(path.length ? { headings: path } : {}) }));
  return { chunks: packed.chunks, truncated: packed.truncated || collector.truncated || archive.truncated };
}

async function chunkPresentation(bytes: Buffer, options: ExtractOptions): Promise<Extracted | null> {
  const archive = listZipEntries(bytes, (name) => /^ppt\/slides\/slide\d+\.xml$/u.test(name));
  if (!archive) return null;
  const budget = zipBudget(options);
  const pacer = new WorkPacer(options.signal, indexExtractionBounds.workBudgetMs, options.deadline);
  let truncated = archive.truncated;
  // Only each slide's text is kept while the next slide is read.
  const slides: Array<{ number: number; blocks: Block[] }> = [];
  let words = 0;
  let characters = 0;
  const characterLimit = indexExtractionBounds.maxChunksPerFile * indexExtractionBounds.maxChunkCharacters;
  for (const entry of archive.entries) {
    if (words >= indexExtractionBounds.maxChunksPerFile * indexExtractionBounds.maxWords || characters >= characterLimit) { truncated = true; break; }
    const data = await inflateZipEntry(bytes, entry, budget);
    if (!data) { truncated = true; if (budget.remaining <= 0) break; continue; }
    const xml = data.toString("utf8");
    const blocks: Block[] = [];
    let line = 0;
    for (const paragraph of xmlElements(xml, "a:p")) {
      await pacer.tick();
      line++;
      const raw = xmlRunText(paragraph.body, "a:t", { "a:br": "\n" });
      if (raw.length >= indexExtractionBounds.maxBlockCharacters) truncated = true;
      const text = raw.trim();
      if (!text) continue;
      blocks.push({ start: line, end: line, text, words: wordCount(text), headings: [], heading: false });
      words += wordCount(text);
      characters += text.length;
      if (blocks.length >= indexExtractionBounds.maxXmlElements || characters >= characterLimit) { truncated = true; break; }
    }
    slides.push({ number: Number(/slide(\d+)\.xml$/u.exec(entry.name)![1]), blocks });
  }
  slides.sort((a, b) => a.number - b.number);
  const chunks: IndexedChunk[] = [];
  for (const slide of slides) {
    if (chunks.length >= indexExtractionBounds.maxChunksPerFile) { truncated = true; break; }
    const packed = packBlocks(slide.blocks, () => ({ slide: slide.number }), chunks.length, indexExtractionBounds.maxChunksPerFile - chunks.length);
    chunks.push(...packed.chunks);
    truncated ||= packed.truncated;
  }
  return { chunks, truncated };
}

/** Resolves a relationship target against the workbook's folder (`xl/`). */
function workbookTarget(target: string): string {
  const path = target.startsWith("/") ? target.slice(1) : `xl/${target}`;
  const parts: string[] = [];
  for (const part of path.split("/")) {
    if (part === "..") parts.pop();
    else if (part && part !== ".") parts.push(part);
  }
  return parts.join("/");
}

async function chunkWorkbook(bytes: Buffer, options: ExtractOptions): Promise<Extracted | null> {
  const isSheet = (name: string) => /^xl\/worksheets\/[^/]+\.xml$/u.test(name);
  const archive = listZipEntries(bytes, (name) => name === "xl/sharedStrings.xml" || name === "xl/workbook.xml" || name === "xl/_rels/workbook.xml.rels" || isSheet(name));
  if (!archive) return null;
  const budget = zipBudget(options);
  const pacer = new WorkPacer(options.signal, indexExtractionBounds.workBudgetMs, options.deadline);
  let truncated = archive.truncated;
  const member = async (name: string) => {
    const entry = archive.entries.find((item) => item.name === name);
    if (!entry) return "";
    const data = await inflateZipEntry(bytes, entry, budget);
    // A member past its bound (a large sheet) is skipped, and the file says it was read only in part.
    if (!data) { truncated = true; return ""; }
    return data.toString("utf8");
  };
  const shared: string[] = [];
  for (const item of xmlElements(await member("xl/sharedStrings.xml"), "si")) {
    await pacer.tick();
    // Each shared string can be repeated in any number of cells, so it is bounded like one cell.
    const text = xmlRunText(item.body, "t", {}, indexExtractionBounds.maxCellCharacters);
    if (text.length >= indexExtractionBounds.maxCellCharacters) truncated = true;
    shared.push(text);
    if (shared.length >= indexExtractionBounds.maxXmlElements) { truncated = true; break; }
  }
  // Sheet names come from the workbook, matched to sheet files through its relationships.
  const targets = new Map<string, string>();
  for (const relationship of xmlElements(await member("xl/_rels/workbook.xml.rels"), "Relationship")) {
    const id = xmlAttribute(relationship.attributes, "Id");
    const target = xmlAttribute(relationship.attributes, "Target");
    if (id && target) targets.set(id, workbookTarget(target));
  }
  const ordered: Array<{ path: string; name: string }> = [];
  for (const sheet of xmlElements(await member("xl/workbook.xml"), "sheet")) {
    const name = xmlAttribute(sheet.attributes, "name");
    const id = xmlAttribute(sheet.attributes, "r:id");
    const path = id ? targets.get(id) : undefined;
    if (name !== undefined && path) ordered.push({ path, name });
  }
  // A workbook without relationships names its sheets in the order of their files.
  if (!targets.size) {
    const files = archive.entries.filter((item) => isSheet(item.name)).map((item) => item.name).sort((a, b) => a.localeCompare(b, "en", { numeric: true }));
    let position = 0;
    for (const sheet of xmlElements(await member("xl/workbook.xml"), "sheet")) {
      const name = xmlAttribute(sheet.attributes, "name");
      const path = files[position++];
      if (name !== undefined && path) ordered.push({ path, name });
    }
  }
  // Sheets the workbook does not name follow in file order.
  for (const entry of archive.entries.filter((item) => isSheet(item.name)).sort((a, b) => a.name.localeCompare(b.name, "en", { numeric: true }))) {
    if (!ordered.some((sheet) => sheet.path === entry.name)) ordered.push({ path: entry.name, name: `Sheet ${/([^/]+)\.xml$/u.exec(entry.name)![1]}` });
  }
  const chunks: IndexedChunk[] = [];
  for (const sheet of ordered) {
    if (chunks.length >= indexExtractionBounds.maxChunksPerFile) { truncated = true; break; }
    const xml = await member(sheet.path);
    const collector = new BlockCollector();
    for (const row of xmlElements(xml, "row")) {
      await pacer.tick();
      const rowNumber = Number(xmlAttribute(row.attributes, "r") ?? collector.blocks.length + 1);
      const cells: string[] = [];
      let rowCharacters = 0;
      for (const cell of xmlElements(row.body, "c")) {
        if (rowCharacters >= indexExtractionBounds.maxCellCharacters) { truncated = true; break; }
        const type = xmlAttribute(cell.attributes, "t");
        const valueStart = cell.body.indexOf("<v>");
        const valueEnd = valueStart < 0 ? -1 : cell.body.indexOf("</v>", valueStart);
        const value = valueEnd < 0 ? undefined : cell.body.slice(valueStart + 3, valueEnd);
        let text = "";
        if (type === "s" && value !== undefined) text = shared[Number(value)] ?? "";
        else if (type === "inlineStr") text = xmlRunText(cell.body, "t", {}, indexExtractionBounds.maxCellCharacters);
        else if (value !== undefined) text = decodeXml(value.length > indexExtractionBounds.maxCellCharacters ? value.slice(0, indexExtractionBounds.maxCellCharacters) : value);
        text = text.trim();
        const room = indexExtractionBounds.maxCellCharacters - rowCharacters;
        if (text.length >= indexExtractionBounds.maxCellCharacters || text.length > room) { truncated = true; text = text.slice(0, room); }
        if (text) { cells.push(text); rowCharacters += text.length + 3; }
      }
      if (!cells.length) continue;
      const text = cells.join(" | ");
      if (!collector.add({ start: rowNumber, end: rowNumber, text, words: wordCount(text), headings: [], heading: false })) break;
    }
    truncated ||= collector.truncated;
    const packed = packBlocks(collector.blocks, (start, end) => ({ sheet: sheet.name, rows: { start, end } }), chunks.length, indexExtractionBounds.maxChunksPerFile - chunks.length);
    chunks.push(...packed.chunks);
    truncated ||= packed.truncated;
  }
  return { chunks, truncated };
}

function decodeXml(value: string): string {
  if (!value.includes("&")) return value;
  return value.replace(/&(#x[0-9a-f]{1,8}|#\d{1,9}|amp|lt|gt|quot|apos);/giu, (whole, entity: string) => {
    const lower = entity.toLowerCase();
    if (lower === "amp") return "&";
    if (lower === "lt") return "<";
    if (lower === "gt") return ">";
    if (lower === "quot") return "\"";
    if (lower === "apos") return "'";
    const code = lower.startsWith("#x") ? Number.parseInt(lower.slice(2), 16) : Number.parseInt(lower.slice(1), 10);
    return Number.isFinite(code) && code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : whole;
  });
}

export interface ZipEntry {
  name: string;
  method: 0 | 8;
  dataStart: number;
  compressedSize: number;
}

/**
 * The wanted members of an in-memory ZIP archive, from its central
 * directory. Encrypted members, other compression methods, and stored
 * members past the member bound are left out (and the archive marked
 * truncated); so are wanted members past the count bound. Wanted members
 * whose bytes overlap (one local header, or one deflate stream, behind
 * several entries) make the archive unreadable: that is how one small file
 * claims many large members. Returns null for a damaged archive.
 */
export function listZipEntries(bytes: Buffer, wanted: (name: string) => boolean): { entries: ZipEntry[]; truncated: boolean } | null {
  if (bytes.length < 22) return null;
  const minimumEnd = Math.max(0, bytes.length - 0xffff - 22);
  let end = -1;
  for (let offset = bytes.length - 22; offset >= minimumEnd; offset--) {
    if (bytes.readUInt32LE(offset) === 0x06054b50) { end = offset; break; }
  }
  if (end < 0) return null;
  const count = bytes.readUInt16LE(end + 10);
  let offset = bytes.readUInt32LE(end + 16);
  if (offset === 0xffffffff) return null;
  const entries: ZipEntry[] = [];
  /** Each wanted member's bytes from its local header to the end of its data. */
  const ranges: Array<[number, number]> = [];
  let truncated = false;
  for (let index = 0; index < count; index++) {
    if (offset + 46 > bytes.length || bytes.readUInt32LE(offset) !== 0x02014b50) return null;
    const flags = bytes.readUInt16LE(offset + 8);
    const method = bytes.readUInt16LE(offset + 10);
    const compressedSize = bytes.readUInt32LE(offset + 20);
    const nameLength = bytes.readUInt16LE(offset + 28);
    const extraLength = bytes.readUInt16LE(offset + 30);
    const commentLength = bytes.readUInt16LE(offset + 32);
    const localOffset = bytes.readUInt32LE(offset + 42);
    const name = bytes.subarray(offset + 46, offset + 46 + nameLength).toString("utf8");
    offset += 46 + nameLength + extraLength + commentLength;
    if (!wanted(name)) continue;
    if (flags & 1 || (method !== 0 && method !== 8)) { truncated = true; continue; }
    if (method === 0 && compressedSize > indexExtractionBounds.maxArchiveMemberBytes) { truncated = true; continue; }
    if (entries.length >= indexExtractionBounds.maxArchiveMembers) { truncated = true; continue; }
    if (localOffset + 30 > bytes.length || bytes.readUInt32LE(localOffset) !== 0x04034b50) return null;
    const dataStart = localOffset + 30 + bytes.readUInt16LE(localOffset + 26) + bytes.readUInt16LE(localOffset + 28);
    if (dataStart + compressedSize > bytes.length) return null;
    entries.push({ name, method: method as 0 | 8, dataStart, compressedSize });
    ranges.push([localOffset, dataStart + compressedSize]);
  }
  // Members whose bytes overlap (a shared header, or headers whose extra
  // field points at one stream) are how a small file claims many large
  // members: such an archive is unreadable.
  ranges.sort((a, b) => a[0] - b[0]);
  for (let index = 1; index < ranges.length; index++) if (ranges[index]![0] < ranges[index - 1]![1]) return null;
  return { entries, truncated };
}

/**
 * One member's bytes, inflated on the thread pool to at most the member
 * bound and what is left of the archive's total budget, which it spends.
 * Null when it would exceed either or does not inflate.
 */
export interface ZipBudget {
  remaining: number;
  /** `performance.now()` past which reading the document stops (`too-large`). */
  deadline?: number;
  signal?: AbortSignal;
}

export function zipBudget(options: { signal?: AbortSignal; deadline?: number } = {}): ZipBudget {
  return { remaining: indexExtractionBounds.maxArchiveTotalBytes, ...(options.deadline !== undefined ? { deadline: options.deadline } : {}), ...(options.signal ? { signal: options.signal } : {}) };
}

export async function inflateZipEntry(bytes: Buffer, entry: ZipEntry, budget: ZipBudget): Promise<Buffer | null> {
  aborted(budget.signal);
  if (budget.deadline !== undefined && performance.now() > budget.deadline) throw new ExtractionDeadlineExceeded();
  const data = bytes.subarray(entry.dataStart, entry.dataStart + entry.compressedSize);
  const limit = Math.min(indexExtractionBounds.maxArchiveMemberBytes, budget.remaining);
  if (limit <= 0) return null;
  let out: Buffer;
  if (entry.method === 0) {
    if (data.length > limit) { budget.remaining -= limit; return null; }
    out = data;
  } else {
    // A member that inflates past its bound did that much work before it was
    // stopped: the budget is charged for it, so a run of such members ends.
    try { out = await inflateRawAsync(data, { maxOutputLength: limit }); } catch { budget.remaining -= limit; return null; }
  }
  aborted(budget.signal);
  budget.remaining -= out.length;
  return out;
}

/**
 * Every wanted member at once, within the same bounds as extraction (a total
 * inflated budget, a member count, no shared local headers). Extraction
 * itself reads one member at a time; this is for callers that want a map.
 */
export async function readZipMembers(bytes: Buffer, wanted: (name: string) => boolean): Promise<Map<string, Buffer> | null> {
  const archive = listZipEntries(bytes, wanted);
  if (!archive) return null;
  const budget = zipBudget();
  const members = new Map<string, Buffer>();
  for (const entry of archive.entries) {
    const data = await inflateZipEntry(bytes, entry, budget);
    if (data) members.set(entry.name, data);
  }
  return members;
}

function aborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
}
