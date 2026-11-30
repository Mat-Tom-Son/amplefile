/**
 * Text extraction and chunking for the index (docs/index-and-recall.md).
 *
 * Plain text and Markdown are chunked by paragraph into pieces of roughly
 * 200 to 400 words with a small overlap; Markdown chunks carry the headings
 * that enclose them. Word-processing documents, spreadsheets, and
 * presentations (DOCX, XLSX, PPTX and their macro and template variants) are
 * read in the disposable document reader, along with pictures and scans. A
 * PDF's text comes from the index reader, a process of its own (reader.ts),
 * handed the bytes read here.
 *
 * Every read is one bounded read of an already-open file that is closed
 * before anything else is awaited.
 */

import { createHash } from "node:crypto";
import { constants } from "node:fs";
import { open } from "node:fs/promises";
import { basename, extname, join } from "node:path";
import { readerFormat } from "./document-formats.js";
import { looksBinary } from "../binary-content.js";
import { IndexReader, type IndexPdfReader } from "./reader.js";
import { indexReaderBounds, type PdfNotReadReason } from "./reader-contract.js";
import type { ChunkLocation, IndexedChunk, IndexedFileStatus } from "./store.js";

export const indexExtractionBounds = Object.freeze({
  /** Plain text and Markdown larger than this are recorded `too-large`. */
  maxTextBytes: 4 * 1024 * 1024,
  /** Larger structured exports are hashed in slices and only their first maxTextBytes are searched. */
  maxExportBytes: 128 * 1024 * 1024,
  /** Office documents larger than this are recorded `too-large` (PDFs: `indexReaderBounds.maxPdfBytes`). */
  maxDocumentBytes: 32 * 1024 * 1024,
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

export type IndexedContentKind = "text" | "code" | "markdown" | "docx" | "xlsx" | "pptx" | "pdf" | "document" | "picture" | "chat";

/**
 * Kinds whose chunks get sentence vectors: prose. Source code, structured
 * data, and spreadsheets are searched by words only; a sentence embedding
 * adds little to them and costs most of the indexing time.
 */
export const embeddedContentKinds: readonly IndexedContentKind[] = ["text", "markdown", "docx", "pptx", "pdf", "document", "picture", "chat"];

/** Plain-text files read as prose; any other text file is indexed as `code` (words only). */
const proseTextExtensions = new Set(["", ".txt", ".text", ".rst", ".adoc", ".asciidoc", ".org", ".tex", ".rtf", ".eml", ".textile", ".wiki"]);

export type FileExtraction =
  | { status: "indexed"; kind: IndexedContentKind; sha256: string; chunks: IndexedChunk[]; truncated: boolean }
  | { status: Exclude<IndexedFileStatus, "indexed" | "pending" | "not-downloaded">; sha256: string | null }
  /** The file changed while it was read; it stays pending for the next pass. */
  | { status: "changed"; sha256: null }
  | { status: "read-failed"; sha256: string | null }
  | { status: "interrupted"; sha256: string }
  /** The PDF reader did not read the file, for a reason from its closed list. */
  | { status: "not-read"; reason: PdfNotReadReason; sha256: string }
  /** The PDF reader would not start: nothing is recorded, and the file stays pending. */
  | { status: "unavailable"; sha256: null };

const markdownExtensions = new Set([".md", ".markdown", ".mdown", ".mkd", ".mdx"]);
const wordExtensions = new Set([".docx", ".docm", ".dotx", ".dotm"]);
const sheetExtensions = new Set([".xlsx", ".xlsm", ".xltx", ".xltm"]);
const slideExtensions = new Set([".pptx", ".pptm", ".potx", ".potm"]);
/** Formats that are never text and are not extracted. */
const unsupportedExtensions = new Set([
  ".doc", ".xls", ".ppt", ".pages", ".numbers", ".key", ".rtfd",
  ".png", ".jpg", ".jpeg", ".gif", ".heic", ".heif", ".webp", ".tif", ".tiff", ".bmp", ".ico", ".psd", ".raw", ".dng",
  ".mp3", ".m4a", ".wav", ".aiff", ".flac", ".mp4", ".mov", ".m4v", ".avi", ".mkv",
  ".zip", ".gz", ".tgz", ".bz2", ".xz", ".7z", ".rar", ".dmg", ".iso", ".pkg",
  ".app", ".exe", ".dll", ".so", ".dylib", ".o", ".a", ".class", ".jar", ".wasm",
  ".sqlite", ".db", ".ttf", ".otf", ".woff", ".woff2",
]);

export function indexedContentKindForPath(path: string): IndexedContentKind | "unsupported" {
  const extension = extname(path).toLowerCase();
  if (markdownExtensions.has(extension)) return "markdown";
  if (wordExtensions.has(extension)) return "docx";
  if (sheetExtensions.has(extension)) return "xlsx";
  if (slideExtensions.has(extension)) return "pptx";
  if (extension === ".pdf") return "pdf";
  const format = readerFormat(extension);
  if (format) return (format === "picture" || format === "tiff") ? "picture" : format === "xls" || format === "xlsx" || format === "numbers" ? "xlsx" : "document";
  if (unsupportedExtensions.has(extension)) return "unsupported";
  return proseTextExtensions.has(extension) && !basename(path).startsWith(".") ? "text" : "code";
}

export function isStructuredExport(path: string): boolean {
  return /\.(?:json|jsonl|ndjson)$/i.test(path);
}

export interface ExtractOptions {
  signal?: AbortSignal;
  readPictures?: boolean;
  /** Identify the bytes before parsing. False keeps their recorded unfinished-read outcome. */
  beginExtraction?: (sha256: string) => boolean;
  /** `performance.now()` past which a document is given up on this time (a retry); extraction sets it, a test may too. */
  deadline?: number;
  /** The PDF reader; without one, PDFs are `unsupported`. */
  pdf?: IndexPdfReader | null;
  /** A PDF recorded as not read: the same bytes are not handed to the reader again. */
  recordedPdf?: { sha256: string; reason: PdfNotReadReason };
  /** A PDF whose bytes await their confirming try: when these are the bytes, they are read in a fresh reader. */
  confirmingPdf?: string;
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
  const format = readerFormat(extname(path));
  if (kind === "unsupported" || (kind === "picture" && options.readPictures === false)) return { status: "unsupported", sha256: null };
  if (kind === "pdf" && !options.pdf) return { status: "unsupported", sha256: null };
  const limit = kind === "pdf" ? indexReaderBounds.maxPdfBytes
    : kind === "text" || kind === "markdown" || kind === "code" ? indexExtractionBounds.maxTextBytes : indexExtractionBounds.maxDocumentBytes;
  // A PDF past its limit is `too-large` at once, whether or not the reader can start.
  const partialExport = expected.size > limit && isStructuredExport(path) && expected.size <= indexExtractionBounds.maxExportBytes;
  if (expected.size > limit && !partialExport) return { status: "too-large", sha256: null };
  if (kind === "pdf" && !options.pdf?.available()) return { status: "unavailable", sha256: null };
  let bytes: Buffer;
  const digest = createHash("sha256");
  let handle: Awaited<ReturnType<typeof open>> | undefined;
  try {
    handle = await open(join(connectedFolderRoot, path), constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    const before = await handle.stat();
    if (!before.isFile()) return { status: "unreadable", sha256: null };
    if (before.size !== expected.size || before.mtimeMs !== expected.mtimeMs) return { status: "changed", sha256: null };
    bytes = Buffer.alloc(Math.min(before.size, limit));
    let offset = 0;
    while (offset < bytes.length) {
      const { bytesRead } = await handle.read(bytes, offset, bytes.length - offset, offset);
      if (!bytesRead) break;
      offset += bytesRead;
    }
    if (offset !== bytes.length) return { status: "changed", sha256: null };
    digest.update(bytes);
    if (partialExport) {
      // Hit hashes and duplicate grouping describe the entire file, including its unseen tail.
      const buffer = Buffer.allocUnsafe(256 * 1024);
      while (offset < before.size) {
        aborted(options.signal);
        const { bytesRead } = await handle.read(buffer, 0, Math.min(buffer.length, before.size - offset), offset);
        if (!bytesRead) break;
        digest.update(buffer.subarray(0, bytesRead));
        offset += bytesRead;
      }
    }
    const after = await handle.stat();
    if (offset !== before.size || after.size !== before.size || after.mtimeMs !== before.mtimeMs) return { status: "changed", sha256: null };
  } catch (error) {
    if ((error as Error).name === "AbortError") throw error;
    const code = (error as NodeJS.ErrnoException).code ?? "";
    if (code === "ENOENT" || code === "ENOTDIR") return { status: "changed", sha256: null };
    return { status: "read-failed", sha256: null };
  } finally {
    await handle?.close().catch(() => undefined);
  }
  aborted(options.signal);
  const sha256 = digest.digest("hex");
  if (options.beginExtraction?.(sha256) === false) return { status: "interrupted", sha256 };
  try {
    if (format) {
      // 0.2.9 callers can disable the PDF reader while still reading Office files.
      const office = kind === "docx" || kind === "xlsx" || kind === "pptx";
      if (!options.pdf && !office) return { status: "unsupported", sha256 };
      if (options.deadline !== undefined && performance.now() >= options.deadline) return { status: "read-failed", sha256 };
      const temporary = !options.pdf ? new IndexReader() : null;
      const reader = options.pdf ?? temporary!;
      if (options.recordedPdf?.sha256 === sha256) return { status: "not-read", sha256, reason: options.recordedPdf.reason };
      const read = await reader.read(bytes, options.signal, { fresh: options.confirmingPdf === sha256, format, ocr: options.readPictures }).finally(() => temporary?.close());
      if (read.outcome === "located") return documentResult(kind, sha256, read);
      if (read.outcome === "stopped") throw Object.assign(new Error("Reading stopped."), { name: "AbortError" });
      if (read.outcome === "unavailable") return { status: "unavailable", sha256: null };
      if (read.outcome === "not-read") return { status: "not-read", sha256, reason: read.reason };
      if (format === "pdf" || format === "tiff") return documentResult(kind, sha256, chunkPages(read.pages, read.truncated));
      const converted = await chunkPlainTextPaced(read.pages.join("\n"), { markdown: true, signal: options.signal });
      for (const chunk of converted.chunks) {
        // The converter's Markdown line numbers are not positions in the original document.
        delete chunk.location.lines;
      }
      return documentResult(kind, sha256, { chunks: converted.chunks, truncated: read.truncated || converted.truncated });
    }
    switch (kind) {
      case "markdown":
      case "text":
      case "code": {
        // Console logs sometimes contain isolated NULs between otherwise printable UTF-8 records.
        // Preserve the normal binary rule for other formats and for padded or control-heavy logs.
        const sample = bytes.subarray(0, 8192);
        const log = extname(path).toLowerCase() === ".log";
        if (looksBinary(sample) && !(log && sample.includes(0))) return { status: "binary", sha256 };
        let text: string;
        try { text = new TextDecoder("utf-8", { fatal: true }).decode(bytes, { stream: partialExport }); } catch { return { status: "binary", sha256 }; }
        if (log && text.includes("\0")) {
          if (!text.includes("\n") || bytes.length < 32 || /[\x01-\x08\x0e-\x1a\x1c-\x1f]/u.test(text)) return { status: "binary", sha256 };
          let nulls = 0;
          for (let at = text.indexOf("\0"); at >= 0; at = text.indexOf("\0", at + 1)) {
            if (++nulls > Math.max(1, bytes.length / 1024)) return { status: "binary", sha256 };
          }
          text = text.replaceAll("\0", " ");
        }
        const chunked = await chunkPlainTextPaced(text, { markdown: kind === "markdown", ...(options.signal ? { signal: options.signal } : {}) });
        return { status: "indexed", kind, sha256, chunks: chunked.chunks, truncated: partialExport || chunked.truncated };
      }
      default: return { status: "unsupported", sha256 };
    }
  } catch (error) {
    if ((error as Error).name === "AbortError") throw error;
    return { status: "unreadable", sha256 };
  }
}

function documentResult(kind: IndexedContentKind, sha256: string, chunked: { chunks: IndexedChunk[]; truncated: boolean } | null): FileExtraction {
  if (!chunked) return { status: "unreadable", sha256 };
  return { status: "indexed", kind, sha256, ...chunked };
}

// ---------------------------------------------------------------------------
// Chunking

export interface Block {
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

/** Split the remainder of a word-bounded block by characters. Keep its original line locations. */
function splitByCharacters(block: Block, limit: number): Block[] {
  if (block.text.length <= limit) return [block];
  const pieces: Block[] = [];
  let start = block.start;
  for (let offset = 0; offset < block.text.length;) {
    let end = Math.min(offset + limit, block.text.length);
    if (end < block.text.length) {
      const window = block.text.slice(offset, end);
      const lineBreak = window.lastIndexOf("\n");
      const space = lineBreak >= 0 ? lineBreak : window.lastIndexOf(" ");
      if (space >= 0) end = offset + space + 1;
      else if (block.text.charCodeAt(end) >= 0xdc00 && block.text.charCodeAt(end) <= 0xdfff) end--;
    }
    const segment = block.text.slice(offset, end);
    const next = Math.min(block.end, start + (segment.match(/\n/g)?.length ?? 0));
    if (segment.trim()) pieces.push({ ...block, start, end: Math.max(start, next - Number(segment.endsWith("\n"))), text: segment.trim(), words: wordCount(segment) });
    offset = end;
    start = next;
  }
  return pieces;
}

/**
 * Packs blocks into chunks of roughly targetWords (never more than maxWords
 * unless one unit alone is longer), starting a new chunk at a heading when
 * the current one is already substantial. A short closing block is repeated
 * at the start of the next chunk as overlap.
 */
export function packBlocks(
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
  const blocks = input.flatMap(block => splitLongBlock(block, maxWords).flatMap(part => splitByCharacters(part, maxChunkCharacters)));
  const chunks = out.chunks;
  let current: Block[] = [];
  let words = 0;
  let truncated = false;
  let fresh = 0;
  let characters = 0;
  let steps = 0;
  const flush = (carry: boolean) => {
    if (!current.length) return;
    fresh = 0;
    if (chunks.length >= budget) { truncated = true; current = []; words = 0; return; }
    const first = current[0]!;
    const last = current.at(-1)!;
    const text = current.map((block) => block.text).join("\n\n").trim();
    if (text) chunks.push({ ordinal: ordinalStart + chunks.length, location: locate(first.start, last.end, first.headings), text });
    const overlap = carry && current.length > 1 && !last.heading && last.words <= overlapWords ? last : null;
    current = overlap ? [overlap] : [];
    words = overlap?.words ?? 0;
    characters = overlap?.text.length ?? 0;
  };
  const fits = (block: Block) => words + block.words <= maxWords && characters + 2 + block.text.length <= maxChunkCharacters;
  for (const block of blocks) {
    if (truncated) break;
    if ((++steps & 2047) === 0) yield;
    if (block.heading && words >= 50) flush(false);
    if (current.length && !fits(block)) {
      if (fresh) flush(true);
      // A carried paragraph is optional and must fit alongside the new text.
      if (current.length && !fits(block)) { current = []; words = 0; characters = 0; }
    }
    characters += block.text.length + (current.length ? 2 : 0);
    current.push(block);
    words += block.words;
    fresh++;
    if (words >= targetWords || characters >= maxChunkCharacters) flush(true);
  }
  // An overlap block left behind on its own adds nothing new.
  if (fresh) flush(false);
  out.truncated = truncated;
}

/** `chunkPlainText` for a file: the same chunks, giving the event loop back every few milliseconds. */
export async function chunkPlainTextPaced(text: string, options: { markdown: boolean; signal?: AbortSignal; maxChunks?: number }): Promise<{ chunks: IndexedChunk[]; truncated: boolean }> {
  const blocks: Block[] = [];
  await runPaced(textBlockSteps(text, options.markdown, blocks), options.signal);
  const out = { chunks: [] as IndexedChunk[], truncated: false };
  await runPaced(packBlockSteps(blocks, (start, end, headings) => ({
    lines: { start, end },
    ...(options.markdown && headings.length ? { headings } : {}),
  }), 0, options.maxChunks ?? indexExtractionBounds.maxChunksPerFile, out), options.signal);
  return out;
}

export function chunkPlainText(text: string, options: { markdown: boolean }): { chunks: IndexedChunk[]; truncated: boolean } {
  return packBlocks(textBlocks(text, options.markdown), (start, end, headings) => ({
    lines: { start, end },
    ...(options.markdown && headings.length ? { headings } : {}),
  }));
}

/** One Chat message: one chunk, or several numbered parts when it is long. */
export async function chunkChatMessage(text: string) {
  // At most 20 parts are kept, so no more text than they can hold is chunked.
  const bounded = text.length > 20 * indexExtractionBounds.maxChunkCharacters * 2 ? text.slice(0, 20 * indexExtractionBounds.maxChunkCharacters * 2) : text;
  const { chunks, truncated } = await chunkPlainTextPaced(bounded, { markdown: false, maxChunks: 20 });
  return { chunks: chunks.map((chunk, index) => ({ ...chunk, location: chunks.length > 1 ? { part: index + 1 } : {} })), truncated: truncated || bounded.length < text.length };
}

function chunkPages(pages: string[], cut: boolean): { chunks: IndexedChunk[]; truncated: boolean } {
  const chunks: IndexedChunk[] = [];
  let truncated = cut;
  pages.forEach((page, index) => {
    if (chunks.length >= indexExtractionBounds.maxChunksPerFile) { truncated = true; return; }
    const packed = packBlocks(textBlocks(page, false), () => ({ page: index + 1 }), chunks.length, indexExtractionBounds.maxChunksPerFile - chunks.length);
    chunks.push(...packed.chunks);
    truncated ||= packed.truncated;
  });
  return { chunks, truncated };
}

function aborted(signal?: AbortSignal): void {
  if (signal?.aborted) throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
}
