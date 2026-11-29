import assert from "node:assert/strict";
import { fork } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { chmod, mkdir, mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { createRequire, registerHooks } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";

import { createCanvas } from "@napi-rs/canvas";

import { coverageLine, describeLocation } from "../src/local/agent/recall-tool.js";
import { recognitionSentence } from "../src/local/index/embedder-words.js";
import { noEmbedder } from "../src/local/index/embedder.js";
import { extractIndexableFile, recognizeIndexedPdfPages } from "../src/local/index/extract.js";
import { errorFacts, failureText, readerFailureText } from "../src/local/index/failure-facts.js";
import { ConnectedFolderIndexService, syncConnectedFolderIndex, type IndexedConnectedFolder } from "../src/local/index/indexer.js";
import { indexReaderBounds, keptReading, looksGerman, shoutedLines, wrongScriptShare } from "../src/local/index/reader-bounds.js";
import { IndexReader, indexReaderEntry, type IndexDocumentReader, type IndexReaderOutcome, type IndexReaderRequest } from "../src/local/index/reader.js";
import { ConnectedFolderIndexStore } from "../src/local/index/store.js";
import { configureAmpleFileStateRoot } from "../src/local/state-paths.js";

// The window's index words come from a component module that imports its stylesheet.
registerHooks({
  resolve: (specifier, context, next) => /\.css(?:\?|$)/u.test(specifier) ? { url: "test:reader-css", shortCircuit: true } : next(specifier, context),
  load: (url, context, next) => url === "test:reader-css" ? { format: "module", source: "export default '';", shortCircuit: true } : next(url, context),
});
const { indexStatusText, recallLocationText } = await import("../web-local/src/components/file-manager/ConnectedFolderIndex.js");

// The index reader (src/local/index/reader.ts, reader-process.ts): PDF text
// with PDF.js and text recognition with tesseract.js, out of the host. Every
// picture and PDF here is drawn by the test, so what is in it is known exactly.

const fakeReader = fileURLToPath(new URL("./fixtures/index-reader/fake-reader.mjs", import.meta.url));
const quiet = { shownMs: 600_000, changedMs: 600_000, turnMs: 600_000, retryMs: 600_000 };

async function sandbox(t: { after: (fn: () => Promise<void>) => void }): Promise<{ root: string; base: string; folder: IndexedConnectedFolder }> {
  const base = await mkdtemp(join(tmpdir(), "amplefile-reader-test-"));
  t.after(() => rm(base, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 }));
  const root = join(base, "folder");
  await mkdir(root, { recursive: true });
  configureAmpleFileStateRoot(join(base, "state"));
  return { root, base, folder: { id: "space-00000000000000a1", connectedFolderRoot: root } };
}

/** Black text on white, large and plain, as a page scanned at about 150 dpi. */
function textPicture(lines: readonly string[], options: { width?: number; size?: number } = {}): { png: Buffer; jpeg: Buffer; width: number; height: number } {
  const size = options.size ?? 36;
  const width = options.width ?? 1400;
  const height = Math.round(size * 2 + lines.length * size * 1.6);
  const canvas = createCanvas(width, height);
  const context = canvas.getContext("2d");
  context.fillStyle = "#ffffff";
  context.fillRect(0, 0, width, height);
  context.fillStyle = "#111111";
  context.font = `${size}px sans-serif`;
  lines.forEach((line, index) => context.fillText(line, size, size * 1.6 * (index + 1)));
  return { png: canvas.toBuffer("image/png"), jpeg: canvas.toBuffer("image/jpeg", 90), width, height };
}

interface PdfPage {
  /** A text layer: one line per string, in Helvetica. */
  text?: readonly string[];
  /** A picture filling the page, as a scanner makes. */
  picture?: { jpeg: Buffer; width: number; height: number };
  /** Points; Letter by default. */
  size?: [number, number];
}

/** A PDF of these pages; `repeat` lists the same page that many times (one page object, many references). */
function pdfDocument(pages: readonly PdfPage[], options: { repeat?: number } = {}): Buffer {
  const objects: Array<string | { dict: string; data: Buffer }> = [];
  const add = (value: string | { dict: string; data: Buffer }) => { objects.push(value); return objects.length; };
  const catalog = add(""); const pagesObject = add(""); const font = add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
  const kids: number[] = [];
  for (const page of pages) {
    const [width, height] = page.size ?? [612, 792];
    let resources = `/Font << /F1 ${font} 0 R >>`;
    let content = "";
    if (page.picture) {
      const image = add({ dict: `<< /Type /XObject /Subtype /Image /Width ${page.picture.width} /Height ${page.picture.height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${page.picture.jpeg.length} >>`, data: page.picture.jpeg });
      resources += ` /XObject << /Im1 ${image} 0 R >>`;
      const drawnHeight = Math.min(height, width * page.picture.height / page.picture.width);
      content += `q ${width} 0 0 ${drawnHeight} 0 ${height - drawnHeight} cm /Im1 Do Q `;
    }
    if (page.text) content += `BT /F1 14 Tf 18 TL 54 ${height - 72} Td ${page.text.map((line) => `(${line.replace(/[()\\]/g, "\\$&")}) '`).join(" ")} ET`;
    const stream = add({ dict: `<< /Length ${Buffer.byteLength(content, "latin1")} >>`, data: Buffer.from(content, "latin1") });
    kids.push(add(`<< /Type /Page /Parent ${pagesObject} 0 R /MediaBox [0 0 ${width} ${height}] /Resources << ${resources} >> /Contents ${stream} 0 R >>`));
  }
  const listed = options.repeat ? Array.from({ length: options.repeat }, () => kids[0]!) : kids;
  objects[catalog - 1] = `<< /Type /Catalog /Pages ${pagesObject} 0 R >>`;
  objects[pagesObject - 1] = `<< /Type /Pages /Kids [${listed.map((kid) => `${kid} 0 R`).join(" ")}] /Count ${listed.length} >>`;
  const parts: Buffer[] = [Buffer.from("%PDF-1.4\n", "latin1")];
  let length = parts[0]!.length;
  const offsets: number[] = [];
  objects.forEach((object, index) => {
    offsets.push(length);
    const bytes = typeof object === "string"
      ? Buffer.from(`${index + 1} 0 obj\n${object}\nendobj\n`, "latin1")
      : Buffer.concat([Buffer.from(`${index + 1} 0 obj\n${object.dict}\nstream\n`, "latin1"), object.data, Buffer.from("\nendstream\nendobj\n", "latin1")]);
    parts.push(bytes);
    length += bytes.length;
  });
  parts.push(Buffer.from(`xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((offset) => `${String(offset).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<< /Size ${objects.length + 1} /Root ${catalog} 0 R >>\nstartxref\n${length}\n%%EOF\n`, "latin1"));
  return Buffer.concat(parts);
}

/** A grayscale PNG of `width` × `height` white pixels: tiny on disk, large once decoded. */
function whitePng(width: number, height: number, options: { claimOnly?: boolean } = {}): Buffer {
  const chunk = (type: string, data: Buffer) => {
    const out = Buffer.alloc(12 + data.length);
    out.writeUInt32BE(data.length, 0);
    out.write(type, 4, "latin1");
    data.copy(out, 8);
    out.writeUInt32BE(crc32(Buffer.concat([Buffer.from(type, "latin1"), data])), 8 + data.length);
    return out;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0); header.writeUInt32BE(height, 4); header[8] = 8; header[9] = 0;
  // The pixel data: a filter byte and a row of white per row. A claim alone has one row.
  const rows = options.claimOnly ? 1 : height;
  const raw = Buffer.alloc(rows * (width + 1), 0xff);
  for (let row = 0; row < rows; row++) raw[row * (width + 1)] = 0;
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", header), chunk("IDAT", deflateSync(raw, { level: 9 })), chunk("IEND", Buffer.alloc(0))]);
}

function crc32(bytes: Buffer): number {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit++) crc = crc & 1 ? (crc >>> 1) ^ 0xedb88320 : crc >>> 1;
  }
  return (crc ^ 0xffffffff) >>> 0;
}

async function extract(root: string, path: string, options: Parameters<typeof extractIndexableFile>[3]) {
  const info = await stat(join(root, path));
  return extractIndexableFile(root, path, { size: info.size, mtimeMs: info.mtimeMs }, options);
}


/** A page of many thin strokes and no text layer: PDF.js draws it for a long time with the main thread busy. */
function slowPage(paths: number): Buffer {
  let content = "0.2 w ";
  for (let index = 0; index < paths; index++) content += `${(index * 7) % 600} ${(index * 13) % 780} m ${(index * 11) % 600} ${(index * 17) % 780} l S `;
  const stream = Buffer.from(content, "latin1");
  return pdfFromObjects([
    "<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Contents 4 0 R >>",
    { dict: `<< /Length ${stream.length} >>`, data: stream },
  ]);
}

function pdfFromObjects(objects: Array<string | { dict: string; data: Buffer }>): Buffer {
  const parts: Buffer[] = [Buffer.from("%PDF-1.4\n", "latin1")];
  let length = parts[0]!.length;
  const offsets: number[] = [];
  objects.forEach((object, index) => {
    offsets.push(length);
    const bytes = typeof object === "string" ? Buffer.from(`${index + 1} 0 obj\n${object}\nendobj\n`, "latin1")
      : Buffer.concat([Buffer.from(`${index + 1} 0 obj\n${object.dict}\nstream\n`, "latin1"), object.data, Buffer.from("\nendstream\nendobj\n", "latin1")]);
    parts.push(bytes);
    length += bytes.length;
  });
  parts.push(Buffer.from(`xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((offset) => `${String(offset).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${length}\n%%EOF\n`, "latin1"));
  return Buffer.concat(parts);
}

/** One page drawing `count` gray pictures of `side` × `side` pixels (each under PDF.js's per-picture bound), one random row repeated. */
function manyPictures(count: number, side: number): Buffer {
  const row = Buffer.alloc(side);
  for (let index = 0; index < side; index++) row[index] = (index * 2654435761) >>> 24;
  const raw = Buffer.alloc(side * side);
  for (let y = 0; y < side; y++) row.copy(raw, y * side);
  const data = deflateSync(raw, { level: 9 });
  const objects: Array<string | { dict: string; data: Buffer }> = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", ""];
  const names: string[] = [];
  let content = "";
  for (let index = 0; index < count; index++) {
    objects.push({ dict: `<< /Length ${data.length} /Filter /FlateDecode /Type /XObject /Subtype /Image /Width ${side} /Height ${side} /ColorSpace /DeviceGray /BitsPerComponent 8 >>`, data });
    names.push(`/I${index} ${objects.length} 0 R`);
    content += `q ${600 - index} 0 0 ${780 - index} ${index % 7} ${index % 5} cm /I${index} Do Q\n`;
  }
  objects.push({ dict: `<< /Length ${content.length} >>`, data: Buffer.from(content, "latin1") });
  objects[2] = `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << ${names.join(" ")} >> >> /Contents ${objects.length} 0 R >>`;
  return pdfFromObjects(objects);
}

const alive = (pid: number | string) => { try { process.kill(Number(pid), 0); return true; } catch { return false; } };

test("pictures and scanned, mixed, and text PDFs are read through the real reader, found by their words, and marked as read from an image", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ recognition: true });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  await writeFile(join(root, "notes.md"), "# Board\n\nThe quarterly budget memo goes to the board on Monday.\n");
  await writeFile(join(root, "minutes.pdf"), pdfDocument([{ text: ["Minutes of the lantern festival committee meeting.", "The committee chose the riverside park again this year."] }]));
  const scan = textPicture(["Orchard irrigation schedule", "Water the pear trees every Thursday morning."]);
  await writeFile(join(root, "scanned.pdf"), pdfDocument([{ picture: { jpeg: scan.jpeg, width: scan.width, height: scan.height } }]));
  const permit = textPicture(["Harbor dredging permit", "Approved for the north channel in April."]);
  await writeFile(join(root, "mixed.pdf"), pdfDocument([
    { text: ["Warehouse inventory summary for the spring quarter.", "Shelving counts were checked twice by the night shift."] },
    { picture: { jpeg: permit.jpeg, width: permit.width, height: permit.height } },
  ]));
  await writeFile(join(root, "photo.jpg"), textPicture(["Glacier expedition itinerary", "Day three crosses the moraine at dawn."]).jpeg);
  await writeFile(join(root, "screenshot.png"), textPicture(["Aquarium thermostat replacement", "Order the titanium heater before Friday."], { size: 28 }).png);
  await writeFile(join(root, "blank.png"), whitePng(800, 600));

  const started = performance.now();
  await index.sync(folder);
  const elapsed = performance.now() - started;
  const store = ConnectedFolderIndexStore.open(root)!;
  try {
    for (const path of ["notes.md", "minutes.pdf", "scanned.pdf", "mixed.pdf", "photo.jpg", "screenshot.png", "blank.png"]) {
      assert.equal(store.getFile(path)?.status, "indexed", path);
    }
  } finally { store.close(); }
  t.diagnostic(`indexed 7 files, 5 of them through recognition, in ${Math.round(elapsed)} ms`);

  const expectations: Array<[string, string, Record<string, unknown>]> = [
    ["lantern festival", "minutes.pdf", { page: 1 }],
    ["orchard irrigation", "scanned.pdf", { page: 1, recognized: true }],
    ["harbor dredging permit", "mixed.pdf", { page: 2, recognized: true }],
    ["warehouse inventory", "mixed.pdf", { page: 1 }],
    ["glacier expedition", "photo.jpg", { recognized: true }],
    ["titanium heater", "screenshot.png", { recognized: true }],
  ];
  for (const [query, path, location] of expectations) {
    const result = await index.recall(folder, query, { refresh: "background" });
    const hit = result.hits[0];
    assert.equal(hit?.source === "file" ? hit.path : null, path, query);
    assert.deepEqual(hit?.location, location, query);
  }
  const coverage = index.status(folder);
  assert.deepEqual(coverage.recognition, { files: 4, pages: 4, withoutText: 1, skipped: 0, waitingFiles: 0, waitingPages: 0, retryLater: 0 });
  assert.equal(coverage.files?.pending, 0);
  assert.equal(coverage.wordsComplete, true);
  assert.equal(coverage.readPicturesAndScans, true);
  // The words every surface uses for a hit read from an image.
  assert.equal(describeLocation({ page: 2, recognized: true }), "page 2, read from an image");
  assert.equal(recallLocationText({ location: { page: 2, recognized: true } }), "Page 2 · read from an image");
  assert.equal(recallLocationText({ location: { recognized: true } }), "Read from an image");
  assert.match(recognitionSentence(coverage.recognition)!, /4 files read from images \(4 pages; such text can be misread/);
});

test("a PDF's text layer is searchable at once; recognition only adds, and a short page with no picture is never recognized", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ recognition: true });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet, recognitionSliceMs: 1 });
  t.after(() => index.close());
  const chart = textPicture(["Figure 3: tidal range by month"], { width: 900 });
  await writeFile(join(root, "report.pdf"), pdfDocument([
    { text: ["Seven chapters on the harbour's history and its moorings."] },
    { text: ["Appendix B"] },
    { text: [] },
    { text: ["Figure 3"], picture: { jpeg: chart.jpeg, width: chart.width, height: chart.height } },
  ]));
  for (const name of ["a.png", "b.png"]) await writeFile(join(root, name), textPicture([`Photo ${name} of the quay`]).png);
  // The first pass reads text layers before any recognition: the slice of 1 ms lets recognition read at most one file.
  await index.sync(folder);
  let store = ConnectedFolderIndexStore.open(root)!;
  assert.equal(store.getFile("report.pdf")?.status, "indexed", "indexed by its text layer at once");
  const queue = store.recognitionQueue();
  store.close();
  // The PDF with pages to recognize came first, before the pictures.
  assert.ok(queue.every((item) => item.kind === "image"), JSON.stringify(queue.map((item) => item.file.path)));
  const appendix = await index.recall(folder, "Appendix", { refresh: "background" });
  assert.deepEqual(appendix.hits[0]?.location, { page: 2 }, "the short page keeps its own text layer, not a reading");
  await index.sync(folder);
  await index.sync(folder);
  const figure = await index.recall(folder, "tidal range by month", { refresh: "background" });
  assert.deepEqual(figure.hits[0]?.location, { page: 4, recognized: true }, "the page with a picture is recognized, and its text layer kept");
  store = ConnectedFolderIndexStore.open(root)!;
  try {
    const content = store.getFile("report.pdf")!.sha256!;
    assert.deepEqual(store.pendingPages(content), []);
  } finally { store.close(); }
  const coverage = index.status(folder);
  // Pages 2 and 3 were never recognized: one short with no picture, one blank.
  assert.equal(coverage.recognition?.withoutText, 0);
  assert.equal(coverage.recognition?.files, 3);
});

test("recognition waits until the folder's other files are read, and takes a slice of time per pass", async (t) => {
  const { root, folder } = await sandbox(t);
  const calls: Array<{ kind: string; textIndexed: boolean }> = [];
  const slow: IndexDocumentReader = {
    recognizes: () => true,
    async read(request: IndexReaderRequest): Promise<IndexReaderOutcome> {
      const store = ConnectedFolderIndexStore.open(root, { create: false });
      const textIndexed = store?.getFile("z-last-by-name.md")?.status === "indexed";
      store?.close();
      calls.push({ kind: request.kind, textIndexed });
      await new Promise((resolve) => setTimeout(resolve, 40));
      return { status: "read", result: { pageCount: 1, pages: [{ page: 1, text: `Picture text ${Buffer.from(request.bytes).toString("utf8")}`, recognized: true }], needsRecognition: [], mayNeedRecognition: [], recognized: 1, withoutText: 0, skipped: 0, blank: 0, unread: [], truncated: false, languages: ["eng+spa+deu"] } };
    },
    close: async () => undefined,
  };
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader: slow, resolve: async () => folder, delays: quiet, recognitionSliceMs: 10 });
  t.after(() => index.close());
  for (const name of ["a.png", "b.png", "c.png"]) await writeFile(join(root, name), `picture ${name}`);
  await writeFile(join(root, "z-last-by-name.md"), "plain notes\n");
  await index.sync(folder);
  // Pictures are only hashed while the rest is read; recognition comes after, and the text was already in.
  assert.ok(calls.length >= 1);
  assert.ok(calls.every((call) => call.kind === "image" && call.textIndexed), JSON.stringify(calls));
  // The slice ran out after the first picture: the rest wait for the folder's next pass, which is already asked for.
  assert.equal(calls.length, 1);
  const status = index.status(folder);
  assert.equal(status.recognition?.waitingFiles, 2);
  assert.equal(status.wordsComplete, false, "files waiting for recognition are not read yet");
  assert.equal(status.scheduled, true);
  assert.equal(indexStatusText({ ...status, running: true })?.summary, "Looking for text in pictures and scans… 1 of 3, 1 with text");
});

test("budgets hold: pages past the per-file budget are skipped and counted, and pixels are bounded", async (t) => {
  const { root } = await sandbox(t);
  const reader = new IndexReader({ recognition: true, limits: { maxRecognizedPages: 2, maxRecognitionPixels: 1_000_000 } });
  t.after(() => reader.close());
  const page = textPicture(["Ledger page"], { width: 600, size: 30 });
  await writeFile(join(root, "many.pdf"), pdfDocument(Array.from({ length: 5 }, () => ({ picture: { jpeg: page.jpeg, width: page.width, height: page.height } }))));
  const many = await extract(root, "many.pdf", { reader });
  assert.equal(many.status, "indexed");
  if (many.status !== "indexed") return;
  // Five pages need recognition; the per-file budget waits for the first two, and the rest are counted as not read.
  assert.deepEqual(many.recognitionPending, [1, 2, 3, 4, 5]);
  const info = await stat(join(root, "many.pdf"));
  const pages = await recognizeIndexedPdfPages(root, "many.pdf", { size: info.size, mtimeMs: info.mtimeMs }, many.sha256, many.recognitionPending!, 0, { reader });
  assert.equal(pages.status, "recognized");
  assert.deepEqual(pages.status === "recognized" ? pages.recognition : null, { recognized: 2, withoutText: 0, skipped: 0, tooLarge: 0 });
  assert.deepEqual(pages.status === "recognized" ? pages.unread : null, []);
  // At the file's time limit the pages read are kept and the rest wait for the next time: not a retry, and not counted as not read.
  const hurried = new IndexReader({ recognition: true, limits: { recognitionFileMs: 700 } });
  t.after(() => hurried.close());
  const timed = await recognizeIndexedPdfPages(root, "many.pdf", { size: info.size, mtimeMs: info.mtimeMs }, many.sha256, [1, 2, 3, 4, 5], 0, { reader: hurried });
  assert.equal(timed.status, "recognized");
  if (timed.status === "recognized") {
    assert.equal(timed.recognition.skipped, 0);
    assert.equal(timed.recognition.recognized + timed.recognition.withoutText + timed.unread.length, 5);
  }

  // A picture claiming 40,000 × 40,000 pixels is refused from its header, never decoded.
  await writeFile(join(root, "claims.png"), whitePng(40_000, 40_000, { claimOnly: true }));
  let started = performance.now();
  assert.equal((await extract(root, "claims.png", { reader, recognize: true })).status, "too-large");
  assert.ok(performance.now() - started < 10_000);

  // A decompression bomb within the decode bound (49 megapixels in a few
  // kilobytes) is decoded in the reader, looked at small, and gives no text.
  const bomb = whitePng(7_000, 7_000);
  assert.ok(bomb.length < 1024 * 1024);
  await writeFile(join(root, "bomb.png"), bomb);
  const hostBefore = process.memoryUsage().rss;
  started = performance.now();
  const decoded = await extract(root, "bomb.png", { reader, recognize: true });
  assert.equal(decoded.status, "indexed");
  assert.deepEqual(decoded.status === "indexed" ? decoded.recognition : null, { recognized: 0, withoutText: 1, skipped: 0 });
  // A picture of an A3 page scanned at 600 dpi (70 megapixels) is scaled down and read, not refused.
  assert.ok(70_000_000 < indexReaderBounds.maxImagePixels);
  assert.ok(process.memoryUsage().rss - hostBefore < 150 * 1024 ** 2, "the host never decodes the picture");
  t.diagnostic(`a 49-megapixel bomb took ${Math.round(performance.now() - started)} ms in the reader`);

  // A PDF listing thousands of pages is read to the page bound, quickly.
  await writeFile(join(root, "thousands.pdf"), pdfDocument([{ text: ["One line on a page listed many times over."] }], { repeat: 3_000 }));
  started = performance.now();
  const long = await extract(root, "thousands.pdf", { reader });
  assert.equal(long.status, "indexed");
  assert.equal(long.status === "indexed" ? long.truncated : null, true);
  assert.equal(long.status === "indexed" ? Math.max(...long.chunks.map((chunk) => chunk.location.page ?? 0)) : null, indexReaderBounds.maxPdfPages);
  t.diagnostic(`3,000 listed pages read to ${indexReaderBounds.maxPdfPages} in ${Math.round(performance.now() - started)} ms`);

  // A page of 200 by 200 inches is rendered within the pixel budget.
  const poster = textPicture(["Poster"], { width: 400, size: 40 });
  await writeFile(join(root, "poster.pdf"), pdfDocument([{ picture: { jpeg: poster.jpeg, width: poster.width, height: poster.height }, size: [14_400, 14_400] }]));
  const posterInfo = await stat(join(root, "poster.pdf"));
  const posterText = await extract(root, "poster.pdf", { reader });
  started = performance.now();
  const posterPages = await recognizeIndexedPdfPages(root, "poster.pdf", { size: posterInfo.size, mtimeMs: posterInfo.mtimeMs }, posterText.status === "indexed" ? posterText.sha256 : "", [1], 0, { reader });
  assert.equal(posterPages.status, "recognized");
  assert.ok(performance.now() - started < 60_000);
});

test("the reader's memory is bounded from outside it: a page of many pictures that a fresh reader cannot hold is not read, for its size", async (t) => {
  void (await sandbox(t));
  // A tighter bound than the app's, so the test needs few pixels: 24 pictures of 9 megapixels.
  const reader = new IndexReader({ recognition: true, memoryBytes: 900 * 1024 ** 2 });
  t.after(() => reader.close());
  const bytes = manyPictures(24, 3_000);
  assert.ok(bytes.length < 4 * 1024 * 1024);
  const started = performance.now();
  const outcome = await reader.read({ kind: "pdf", mode: "pages", pages: [1], bytes });
  // Tried once more in a fresh reader with one thread, then counted as not read for its size: never blank, never a retry.
  assert.equal(outcome.status, "read");
  if (outcome.status === "read") {
    assert.equal(outcome.result.skipped, 1);
    assert.equal(outcome.result.blank, 0);
    assert.deepEqual(outcome.result.unread, []);
  }
  assert.ok(performance.now() - started < 60_000);
  t.diagnostic(`stopped after ${Math.round(performance.now() - started)} ms`);
  // The reader was ended for it; the next file gets a new one and is read.
  const next = await reader.read({ kind: "image", bytes: textPicture(["After the bomb"]).png });
  assert.equal(next.status, "read");
});

test("hostile and damaged files cost a bounded amount and never the host", async (t) => {
  const { root } = await sandbox(t);
  const reader = new IndexReader({ recognition: true });
  t.after(() => reader.close());
  const good = pdfDocument([{ text: ["A perfectly ordinary paragraph about tide tables and moorings."] }]);
  await writeFile(join(root, "truncated.pdf"), good.subarray(0, Math.floor(good.length / 2)));
  await writeFile(join(root, "garbage.pdf"), Buffer.concat([Buffer.from("%PDF-1.7\n"), Buffer.alloc(64 * 1024, 0x41)]));
  await writeFile(join(root, "not-a-picture.png"), Buffer.from("this is not a picture at all"));
  await writeFile(join(root, "cut-picture.jpg"), textPicture(["Cut short"]).jpeg.subarray(0, 600));
  for (const path of ["truncated.pdf", "garbage.pdf", "not-a-picture.png", "cut-picture.jpg"]) {
    const started = performance.now();
    const outcome = await extract(root, path, { reader, recognize: true });
    // A file the reader cannot make sense of is unreadable or yields what it could; it is never retried as the reader's fault.
    assert.ok(["unreadable", "indexed"].includes(outcome.status), `${path}: ${outcome.status}`);
    assert.ok(performance.now() - started < 30_000, path);
  }
  // A GIF whose small screen hides a huge frame is refused from its header.
  const gif = Buffer.concat([Buffer.from("GIF89a"), Buffer.from([10, 0, 10, 0, 0, 0, 0]), Buffer.from([0x2c, 0, 0, 0, 0, 0x20, 0x4e, 0x20, 0x4e, 0]), Buffer.from([8, 0, 0x3b])]);
  await writeFile(join(root, "frame.gif"), gif);
  assert.equal((await extract(root, "frame.gif", { reader, recognize: true })).status, "too-large");
  // The reader is still there for the next file.
  await writeFile(join(root, "good.pdf"), good);
  const read = await extract(root, "good.pdf", { reader });
  assert.equal(read.status, "indexed");
});

test("a page that keeps PDF.js busy is ended by the host, and a reader whose host is killed ends itself", async (t) => {
  const { root, base } = await sandbox(t);
  const busy = slowPage(400_000);
  await writeFile(join(root, "busy.pdf"), busy);
  // The real reader, its main thread drawing the page: the host's inactivity limit ends it.
  const reader = new IndexReader({ recognition: true, graceMs: 500, limits: { pageMs: 1_000, recognitionFileMs: 2_000 } });
  t.after(() => reader.close());
  const started = performance.now();
  const outcome = await reader.read({ kind: "pdf", mode: "pages", pages: [1], bytes: busy });
  assert.ok(outcome.status === "ended-reader" || outcome.status === "read", outcome.status);
  assert.ok(performance.now() - started < 20_000, `${Math.round(performance.now() - started)} ms`);
  // A host killed while its reader is stuck: the reader's watchdog thread sees its parent go and ends it.
  const host = join(base, "host.mts");
  const source = (path: string) => JSON.stringify(fileURLToPath(new URL(path, import.meta.url)));
  await writeFile(host, `
const { IndexReader } = await import(${source("../src/local/index/reader.ts")});
const reader = new IndexReader({ recognition: true });
const bytes = (await import("node:fs")).readFileSync(${JSON.stringify(join(root, "busy.pdf"))});
void reader.read({ kind: "pdf", mode: "pages", pages: [1], bytes });
setTimeout(() => process.send("reading"), 3000);
`);
  const child = fork(host, [], { execArgv: ["--import", "tsx"], stdio: ["ignore", "ignore", "inherit", "ipc"] });
  await new Promise((resolve) => child.once("message", resolve));
  const { execFileSync } = await import("node:child_process");
  const readers = execFileSync("/bin/ps", ["-A", "-o", "pid=,ppid=,command="]).toString().split("\n")
    .map((line) => /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(line)).filter((match) => match && Number(match[2]) === child.pid && match[3]!.includes("reader-process")).map((match) => Number(match![1]));
  assert.equal(readers.length, 1, "the host started one reader");
  child.kill("SIGKILL");
  const deadline = Date.now() + 5_000;
  while (alive(readers[0]!) && Date.now() < deadline) await new Promise((resolve) => setTimeout(resolve, 100));
  assert.equal(alive(readers[0]!), false, "the reader ended itself after its host was killed");
});

test("the reader starts on demand, ends when idle, is ended for a hang or a stop, and starts again", async (t) => {
  const { base } = await sandbox(t);
  const pids = join(base, "pids");
  process.env.AMPLEFILE_TEST_FAKE_READER_PIDS = pids;
  t.after(() => { delete process.env.AMPLEFILE_TEST_FAKE_READER_PIDS; });
  const reader = new IndexReader({ entry: fakeReader, recognition: true, idleMs: 200, graceMs: 200, exitWaitMs: 300, memoryBytes: 300 * 1024 ** 2, memoryPollMs: 100, limits: { textFileMs: 300, pageMs: 300 } });
  t.after(() => reader.close());
  const started = () => existsSync(pids) ? readFileSync(pids, "utf8").trim().split("\n").filter(Boolean) : [];
  const bytes = (text: string) => Buffer.from(text);
  assert.equal(started().length, 0, "nothing starts before the first read");
  const first = await reader.read({ kind: "pdf", mode: "text", bytes: bytes("hello") });
  assert.equal(first.status, "read");
  assert.equal(started().length, 1);
  // Idle: it ends by itself.
  await new Promise((resolve) => setTimeout(resolve, 700));
  assert.equal(alive(started()[0]!), false, "the idle reader ended");
  // A crash ends only the reader; the file in hand is reported, and the next read starts a new one.
  assert.deepEqual(await reader.read({ kind: "pdf", mode: "text", bytes: bytes("CRASH") }), { status: "ended-reader", detail: "The index reader stopped while reading the file." });
  assert.equal((await reader.read({ kind: "pdf", mode: "text", bytes: bytes("again") })).status, "read");
  // A hang past the reader's limits ends it.
  const hangStarted = performance.now();
  const hang = await reader.read({ kind: "pdf", mode: "text", bytes: bytes("HANG") });
  assert.equal(hang.status, "ended-reader");
  assert.ok(performance.now() - hangStarted < 3_000);
  // Memory past the bound: ended, and the file reported too large (a fact about it), not the reader's fault.
  assert.deepEqual(await reader.read({ kind: "image", bytes: bytes("GROW") }), { status: "too-large", detail: "The file needed more memory than the reader may use." });
  // Progress keeps a slow read alive past its inactivity limit; its own answers count.
  assert.equal((await reader.read({ kind: "image", bytes: bytes("SLOW") })).status, "read");
  assert.deepEqual(await reader.read({ kind: "image", bytes: bytes("TOOBIG") }), { status: "too-large", detail: "The picture has more pixels than the reader decodes." });
  // Only the host's words for the code and the facts that are safe: never the reader's text, a path, or a made-up fact.
  assert.deepEqual(await reader.read({ kind: "pdf", mode: "text", bytes: bytes("BROKEN") }), { status: "unreadable", detail: "PDF.js could not read the file (error: InvalidPDFException)." });
  assert.deepEqual(await reader.read({ kind: "pdf", mode: "text", bytes: bytes("TIMEOUT") }), { status: "retry", detail: "Reading the PDF's text took too long." });
  // A reader that says it cannot go on ends itself: the host waits for that, so the next file is not charged with it.
  const before = started().length;
  // Recognition that will not start is the app's fault: no file is charged, recognition pauses, and the reason is kept.
  const norecog = await reader.read({ kind: "image", bytes: bytes("NORECOG") });
  const fault = "Text recognition could not start (module: tesseract.js-core/tesseract-core-relaxedsimd; thread: failed).";
  assert.equal(norecog.status, "unavailable");
  assert.equal(norecog.status === "unavailable" ? norecog.detail : null, fault);
  assert.equal(reader.recognitionFault(), fault);
  assert.equal(reader.lastFailure(), fault);
  assert.ok((reader.recognitionResumesAt() ?? 0) > Date.now(), "recognition is paused until a set time");
  assert.equal((await reader.read({ kind: "image", bytes: bytes("fine") })).status, "unavailable", "recognition waits while paused");
  assert.equal((await reader.read({ kind: "pdf", mode: "text", bytes: bytes("after") })).status, "read", "the next file gets a new reader, not the dying one");
  assert.equal(reader.lastFailure(), fault, "a PDF's text read well does not hide recognition's fault");
  assert.equal(reader.recognitionFault(), fault);
  assert.equal(started().length, before + 1);
  // A stop from outside ends the reader at once.
  const controller = new AbortController();
  const stopped = reader.read({ kind: "pdf", mode: "text", bytes: bytes("HANG") }, controller.signal);
  await new Promise((resolve) => setTimeout(resolve, 100));
  const running = started().at(-1)!;
  const stopAt = performance.now();
  controller.abort();
  await assert.rejects(stopped, { name: "AbortError" });
  assert.ok(performance.now() - stopAt < 200);
  await new Promise((resolve) => setTimeout(resolve, 500));
  assert.equal(alive(running), false, "the stopped reader is gone");
  // Closing ends it too.
  assert.equal((await reader.read({ kind: "pdf", mode: "text", bytes: bytes("last") })).status, "read");
  const last = started().at(-1)!;
  await reader.close();
  await new Promise((resolve) => setTimeout(resolve, 300));
  assert.equal(alive(last), false);
  for (const pid of started()) assert.equal(alive(pid), false, `reader ${pid} outlived the test`);
});

test("a reader that will not start costs files nothing: they wait for it, untouched", async (t) => {
  const { root, base, folder } = await sandbox(t);
  const broken = join(base, "exits.mjs");
  await writeFile(broken, "process.exit(3);\n");
  const reader = new IndexReader({ entry: broken, recognition: true, backoffMs: 60_000 });
  t.after(() => reader.close());
  const first = await reader.read({ kind: "pdf", mode: "text", bytes: Buffer.from("x") });
  assert.equal(first.status, "unavailable");
  await writeFile(join(root, "plain.pdf"), "any");
  await writeFile(join(root, "notes.md"), "notes about the quay\n");
  for (let pass = 0; pass < 4; pass++) {
    assert.equal(await syncConnectedFolderIndex(folder, { signal: new AbortController().signal, shouldStop: () => false, resolve: async () => folder, embedder: noEmbedder, reader, extract: {} }), "done");
  }
  const store = ConnectedFolderIndexStore.open(root)!;
  try {
    const row = store.getFile("plain.pdf")!;
    assert.equal(row.status, "pending");
    assert.equal(row.attempts, 0, "no attempt was counted against it");
    assert.equal(row.reason, null);
    assert.equal(store.getFile("notes.md")?.status, "indexed");
  } finally { store.close(); }
});

test("a file whose reading ends the reader costs restarts of the reader, never the app, and is given up on after three passes", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300 });
  t.after(() => reader.close());
  await writeFile(join(root, "killer.pdf"), "CRASH this reader");
  await writeFile(join(root, "scan.pdf"), "SCAN CRASHPAGES ledger");
  await writeFile(join(root, "notes.md"), "ordinary notes about moorings\n");
  await writeFile(join(root, "fine.png"), "a picture the reader reads");
  const pass = async () => {
    const outcome = await syncConnectedFolderIndex(folder, { signal: new AbortController().signal, shouldStop: () => false, resolve: async () => folder, embedder: noEmbedder, reader, extract: {} });
    assert.equal(outcome, "done");
    // The next try is spaced by time; the test moves the clock on by making it due now.
    const store = ConnectedFolderIndexStore.open(root)!;
    const rows = ["killer.pdf", "scan.pdf"].map((path) => store.getFile(path)!);
    store.transaction(() => {
      for (const row of rows) if (row.retryAfter && !row.reason) store.markRecognitionAttempt(row.path, { attempts: row.attempts ?? 0, retryAfter: Date.now() - 1, reason: null, slowRetries: row.slowRetries ?? 0, inProgress: false, crashes: 0, attemptLaunch: row.attemptLaunch ?? 0 });
      const killer = rows[0]!;
      if (killer.retryAfter && killer.status === "pending") store.putFile({ ...killer, retryAfter: Date.now() - 1 });
    });
    store.close();
    return rows;
  };
  const [first, firstScan] = await pass();
  assert.equal(first!.status, "pending");
  assert.equal(first!.attempts, 1);
  assert.ok(first!.retryAfter! > Date.now() - 1_000, "tried again later, not at once");
  // The scanned PDF stays indexed by its text layer while its pages fail.
  assert.equal(firstScan!.status, "indexed");
  assert.equal(firstScan!.attempts, 1);
  assert.equal((await pass())[0]!.attempts, 2);
  const [given, givenScan] = await pass();
  assert.equal(given!.status, "unreadable");
  assert.equal(given!.reason, "stopped-the-reader");
  assert.ok(given!.retryAfter! > Date.now() + 5 * 60 * 60_000, "tried again on the slow schedule: nothing is final while the bytes are the same");
  assert.equal(givenScan!.status, "indexed");
  assert.equal(givenScan!.reason, "stopped-the-reader");
  // Everything else was read, the picture through the restarted reader.
  const store = ConnectedFolderIndexStore.open(root)!;
  assert.equal(store.getFile("notes.md")?.status, "indexed");
  assert.equal(store.getFile("fine.png")?.status, "indexed");
  store.close();
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  const coverage = index.status(folder);
  assert.equal(coverage.stoppedTheReader, 2);
  assert.equal(coverage.recognition?.retryLater, 1);
  assert.match(indexStatusText(coverage)!.reasons.join("\n"), /2 skipped because reading them stopped the index reader/);
  const line = coverageLine("folder", {
    query: "q", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 },
    coverage: { complete: false, folders: { complete: 0, wordsOnly: 1, partial: 0, notIndexed: 0, failed: 0 }, files: coverage.files!, stoppedTheReader: 1, ranking: "lexical", staleHits: 0, running: false },
  });
  assert.match(line, /1 skipped because reading it stopped the index reader/);
});

test("a picture back from a slow retry has one try, not three", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300 });
  t.after(() => reader.close());
  await writeFile(join(root, "killer.png"), "CRASH every time");
  const run = () => syncConnectedFolderIndex(folder, { signal: new AbortController().signal, shouldStop: () => false, resolve: async () => folder, embedder: noEmbedder, reader, extract: {} });
  const due = () => { const store = ConnectedFolderIndexStore.open(root)!; const row = store.getFile("killer.png")!; store.transaction(() => store.putFile({ ...row, retryAfter: Date.now() - 1 })); store.close(); return row; };
  for (let pass = 0; pass < 3; pass++) { await run(); due(); }
  let store = ConnectedFolderIndexStore.open(root)!;
  assert.equal(store.getFile("killer.png")!.reason, "stopped-the-reader");
  store.close();
  // The slow retry is due: one more failure gives it up again at once.
  await run();
  store = ConnectedFolderIndexStore.open(root)!;
  const row = store.getFile("killer.png")!;
  store.close();
  assert.equal(row.status, "unreadable");
  assert.equal(row.reason, "stopped-the-reader");
  assert.equal(row.slowRetries, 2);
});

test("a page in a script no bundled model reads gives no text rather than wrong words, and ordinary names and codes are kept", async (t) => {
  // Russian read as Latin comes back confident and full of words that are no words.
  assert.ok(wrongScriptShare("Co6paHue XnnbLoB COCTOUTCA B YETBEPT BEYEPOM. O6cyanm peMoHT nudpTa n y6opKy ABOpa.") > indexReaderBounds.maxWrongScriptShare);
  for (const kept of [
    "Order 2 gal of paint, 10kg of plaster, and the 3rd ladder.",
    "iPhone, iPad, MacBook, PayPal, JavaScript, McDonald, DuckDuckGo, getElementById",
    "Dissolve NaCl and MgSO4 in H2O; add CaCO3 and C6H12O6.",
    "SKU M8X40 USB3C TN2420 HDMI2M, IBAN GB29 NWBK 6016 1331 9268 19, LS1 4AP",
    "const readPdfPages = async (filePath) => getTextContent(filePath);",
  ]) assert.equal(keptReading(kept), kept, kept);
  assert.equal(keptReading("yd"), null, "a stroke read as two letters is not text");
  // A page in English and Russian keeps its English lines.
  assert.equal(keptReading("The harbour office opens at nine.\nCo6paHue XnnbLoB COCTOUTCA B YETBEPT BEYEPOM.\nVisitors sign in at the gate."), "The harbour office opens at nine.\nVisitors sign in at the gate.");
  const reader = new IndexReader({ recognition: true });
  t.after(() => reader.close());
  const russian = textPicture(["Собрание жильцов состоится в четверг вечером.", "Обсудим ремонт лифта и уборку двора."]);
  const outcome = await reader.read({ kind: "image", bytes: russian.png });
  assert.equal(outcome.status, "read");
  if (outcome.status !== "read") return;
  assert.deepEqual({ pages: outcome.result.pages, withoutText: outcome.result.withoutText }, { pages: [], withoutText: 1 });
  // German keeps its umlauts (the German model is read first).
  const german = await reader.read({ kind: "image", bytes: textPicture(["Überprüfung der Gebühren für Liegeplätze", "Die Fähre fährt um fünf Uhr ab."]).png });
  assert.match(german.status === "read" ? german.result.pages[0]?.text ?? "" : "", /Gebühren/);
});

test("recognition never reaches the network: the reader's threads refuse it and read only the bundled languages", async (t) => {
  // In a child of its own, which ends itself: a tesseract.js worker whose
  // languages fail to load is never ended by tesseract.js.
  const directory = await mkdtemp(join(tmpdir(), "amplefile-reader-net-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const probe = join(directory, "probe.mts");
  const source = (path: string) => JSON.stringify(fileURLToPath(new URL(path, import.meta.url)));
  await writeFile(probe, `
import { createRequire } from "node:module";
const require = createRequire(${source("../package.json")});
const results = {};
// tesseract.js's own default is a CDN. Given a URL, its only way there is the
// fetch the recognition thread refuses; a language that is not bundled is not
// looked for anywhere else.
const tesseract = require("tesseract.js");
const start = (languages, langPath) => new Promise((resolve) => {
  tesseract.createWorker(languages, 1, { workerPath: ${source("../src/local/index/reader-recognition-thread.ts")}, langPath, cacheMethod: "none", gzip: true, logger: () => undefined, errorHandler: (error) => resolve(String(error)) })
    .then(() => resolve("started"));
});
results.cdn = await start(["eng"], "https://cdn.jsdelivr.net/npm/@tesseract.js-data/eng/4.0.0_best_int");
results.notBundled = await start(["fra"], "bundled");
// The reader process: every way JavaScript reaches the network, or starts a program or a thread, throws there.
const { blockNetwork } = await import(${source("../src/local/index/reader-network.ts")});
blockNetwork({ allowedWorkers: [] });
const http = await import("node:http"); const https = await import("node:https"); const http2 = await import("node:http2"); const net = await import("node:net");
const dgram = await import("node:dgram"); const dns = await import("node:dns"); const dnsPromises = await import("node:dns/promises");
const childProcess = await import("node:child_process"); const { Worker } = await import("node:worker_threads");
const tries = {
  fetch: () => fetch("https://example.com"), http: () => http.request("http://127.0.0.1:9"), https: () => https.get("https://example.com"),
  http2: () => http2.connect("http://127.0.0.1:9"), net: () => net.connect(9, "127.0.0.1"), socket: () => new net.Socket().connect(9, "127.0.0.1"),
  dgram: () => dgram.createSocket("udp4"), dnsResolve: () => dns.resolve4("example.com", () => undefined), dnsPromises: () => dnsPromises.lookup("example.com"),
  WebSocket: () => new WebSocket("ws://127.0.0.1:9"), childProcess: () => childProcess.execFileSync("/usr/bin/true"),
  workerThread: () => new Worker("fetch('http://127.0.0.1:9')", { eval: true }),
};
results.refused = [];
for (const [name, attempt] of Object.entries(tries)) { try { await attempt(); } catch (error) { if (/never uses the network|starts no other program/.test(error.message)) results.refused.push(name); } }
process.send(results, () => process.exit(0));
`);
  const results = await new Promise<{ cdn: string; notBundled: string; refused: string[] }>((resolve, reject) => {
    const child = fork(probe, [], { execArgv: ["--import", "tsx"], stdio: ["ignore", "ignore", "inherit", "ipc"] });
    const timer = setTimeout(() => { child.kill("SIGKILL"); reject(new Error("The probe did not answer.")); }, 60_000);
    child.once("message", (message) => { clearTimeout(timer); resolve(message as { cdn: string; notBundled: string; refused: string[] }); });
    child.once("error", reject);
  });
  assert.match(results.cdn, /never uses the network/);
  assert.match(results.notBundled, /not bundled/);
  assert.deepEqual(results.refused, ["fetch", "http", "https", "http2", "net", "socket", "dgram", "dnsResolve", "dnsPromises", "WebSocket", "childProcess", "workerThread"]);
  // And the real reader recognizes with all of that refused.
  assert.ok(indexReaderEntry().endsWith("reader-process.ts"));
  const reader = new IndexReader({ recognition: true });
  t.after(() => reader.close());
  const picture = textPicture(["Offline recognition works"]);
  const outcome = await reader.read({ kind: "image", bytes: picture.png });
  assert.equal(outcome.status, "read");
  assert.match(outcome.status === "read" ? outcome.result.pages[0]!.text : "", /Offline recognition works/);
});

test("the bundled language models are the pinned files, one per language", async () => {
  const require = createRequire(import.meta.url);
  const { indexReaderLanguages } = require("../scripts/index-reader-files.cjs") as { indexReaderLanguages: Array<{ language: string; path: string; bytes: number; sha256: string }> };
  const { createHash } = await import("node:crypto");
  assert.deepEqual(indexReaderLanguages.map((entry) => entry.language), ["eng", "spa", "deu", "jpn"]);
  for (const entry of indexReaderLanguages) {
    const bytes = await readFile(require.resolve(entry.path));
    assert.equal(bytes.length, entry.bytes, entry.language);
    assert.equal(createHash("sha256").update(bytes).digest("hex"), entry.sha256, entry.language);
  }
});

test("reading pictures and scans can be turned off for a folder, at once, and back on", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  await writeFile(join(root, "scan.pdf"), "SCAN ledger of the north quay");
  await writeFile(join(root, "photo.png"), "a photo of the gate");
  await index.setReadPicturesAndScans(folder, false);
  await index.sync(folder);
  let status = index.status(folder);
  assert.equal(status.readPicturesAndScans, false);
  assert.equal(status.files?.unsupported, 1, "the picture is a kind not read");
  assert.equal(status.files?.indexed, 1, "the PDF is indexed by its text layer");
  assert.deepEqual(status.recognition, { files: 0, pages: 0, withoutText: 0, skipped: 1, waitingFiles: 0, waitingPages: 0, retryLater: 0, turnedOff: true });
  assert.match(indexStatusText(status)!.reasons.join("\n"), /1 scanned page not read \(reading pictures and scans is off\)/);
  assert.equal(recognitionSentence(undefined), null);
  // Back on: the picture is read again and the scanned page recognized.
  await index.setReadPicturesAndScans(folder, true);
  await index.sync(folder);
  status = index.status(folder);
  assert.equal(status.files?.indexed, 2);
  assert.equal(status.recognition?.files, 2);
  const hit = await index.recall(folder, "ledger north quay", { refresh: "background" });
  assert.deepEqual(hit.hits[0]?.location, { page: 1, recognized: true });
});

test("with recognition turned off on this computer, pictures are not read and scanned pages are counted as not read", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ recognition: false });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  const scan = textPicture(["Nothing reads this"], { width: 600 });
  await writeFile(join(root, "scan.pdf"), pdfDocument([{ text: ["A text page that is read."] }, { picture: { jpeg: scan.jpeg, width: scan.width, height: scan.height } }]));
  await writeFile(join(root, "photo.png"), scan.png);
  await index.sync(folder);
  const status = index.status(folder);
  assert.equal(status.files?.unsupported, 1);
  assert.equal(status.files?.indexed, 1);
  assert.deepEqual(status.recognition, { files: 0, pages: 0, withoutText: 0, skipped: 1, waitingFiles: 0, waitingPages: 0, retryLater: 0, turnedOff: true });
});

test("a long scan is read page by page across readers: past the memory bound it goes on from the next page, and a page no fresh reader can hold is not read, for its size", async (t) => {
  void (await sandbox(t));
  const reader = new IndexReader({ entry: fakeReader, recognition: true, graceMs: 200, exitWaitMs: 300, memoryBytes: 300 * 1024 ** 2, memoryPollMs: 50 });
  t.after(() => reader.close());
  // Each reader creeps past the bound after two pages: three readers read all six, none is lost.
  const creeping = await reader.read({ kind: "pdf", mode: "pages", pages: [1, 2, 3, 4, 5, 6], bytes: Buffer.from("MANY6 GROWAFTER2") });
  assert.equal(creeping.status, "read");
  if (creeping.status === "read") {
    assert.deepEqual(creeping.result.pages.map((page) => page.page), [1, 2, 3, 4, 5, 6]);
    assert.equal(creeping.result.recognized, 6);
    assert.equal(creeping.result.skipped, 0);
    assert.deepEqual(creeping.result.unread, []);
  }
  // Page 3 needs more than any reader may have: tried again in a fresh reader, then not read for its size; the rest are read.
  const heavy = await reader.read({ kind: "pdf", mode: "pages", pages: [1, 2, 3, 4, 5], bytes: Buffer.from("MANY5 GROWAT3") });
  assert.equal(heavy.status, "read");
  if (heavy.status === "read") {
    assert.deepEqual(heavy.result.pages.map((page) => page.page), [1, 2, 4, 5]);
    assert.equal(heavy.result.skipped, 1);
    assert.equal(heavy.result.blank, 0);
  }
  // A whole file past the bound (a picture) is still too large: a fact about its bytes.
  assert.deepEqual(await reader.read({ kind: "image", bytes: Buffer.from("GROW") }), { status: "too-large", detail: "The file needed more memory than the reader may use." });
});

test("pages a file's time did not reach wait for the next pass, and what a reader read before it ended is kept", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300, limits: { recognitionFileMs: 400 } });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  await writeFile(join(root, "long.pdf"), "MANY8 SLOWPAGE");
  await index.sync(folder);
  let recognition = index.status(folder).recognition!;
  assert.ok(recognition.pages >= 1 && recognition.pages < 8, JSON.stringify(recognition));
  assert.equal(recognition.waitingPages, 8 - recognition.pages, "the rest wait; none is counted as not read");
  assert.equal(recognition.skipped, 0);
  for (let pass = 0; pass < 12 && index.status(folder).recognition!.waitingPages > 0; pass++) await index.sync(folder);
  recognition = index.status(folder).recognition!;
  assert.deepEqual({ pages: recognition.pages, waitingPages: recognition.waitingPages, skipped: recognition.skipped }, { pages: 8, waitingPages: 0, skipped: 0 });
  const last = await index.recall(folder, "page 8 north quay ledger", { refresh: "background" });
  assert.ok(last.hits.some((hit) => hit.location?.page === 8 && hit.location.recognized === true));

  // A reader that ends after two pages: those two are kept, and the rest wait.
  await writeFile(join(root, "ends.pdf"), "MANY6 CRASHAFTER2");
  await index.sync(folder);
  const store = ConnectedFolderIndexStore.open(root)!;
  try {
    const row = store.getFile("ends.pdf")!;
    assert.equal(row.status, "indexed");
    assert.deepEqual(store.pendingPages(row.sha256!), [3, 4, 5, 6]);
    assert.equal(row.attempts, 1, "the reader's ending counts against the file once");
  } finally { store.close(); }
});

/** A page as a scanner makes it: letter-sized at 150 dpi, `ink` on `paper`. */
function scannedPage(lines: readonly string[], options: { ink?: string; paper?: string; size?: number } = {}): { png: Buffer; jpeg: Buffer; width: number; height: number } {
  const width = 1275;
  const height = 1650;
  const size = options.size ?? 34;
  const canvas = createCanvas(width, height);
  const context = canvas.getContext("2d");
  context.fillStyle = options.paper ?? "#ffffff";
  context.fillRect(0, 0, width, height);
  context.fillStyle = options.ink ?? "#111111";
  context.font = `${size}px sans-serif`;
  lines.forEach((line, index) => context.fillText(line, 90, 160 + index * size * 1.6));
  return { png: canvas.toBuffer("image/png"), jpeg: canvas.toBuffer("image/jpeg", 90), width, height };
}

/** A one-page PDF drawing a gray picture of `side` × `side` pixels, all white, in a few kilobytes. */
function hugePicturePdf(side: number): Buffer {
  const data = deflateSync(Buffer.alloc(side * side, 0xff), { level: 9 });
  const content = Buffer.from("q 612 0 0 792 0 0 cm /I0 Do Q\n", "latin1");
  return pdfFromObjects([
    "<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /I0 4 0 R >> >> /Contents 5 0 R >>",
    { dict: `<< /Length ${data.length} /Filter /FlateDecode /Type /XObject /Subtype /Image /Width ${side} /Height ${side} /ColorSpace /DeviceGray /BitsPerComponent 8 >>`, data },
    { dict: `<< /Length ${content.length} >>`, data: content },
  ]);
}

test("a page whose picture is past the bound PDF.js decodes is not read for its size, never blank; a stamped scan is read and keeps its stamp", async (t) => {
  void (await sandbox(t));
  const reader = new IndexReader({ recognition: true });
  t.after(() => reader.close());
  const side = Math.ceil(Math.sqrt(indexReaderBounds.maxPdfImagePixels)) + 100;
  const huge = await reader.read({ kind: "pdf", mode: "pages", pages: [1], bytes: hugePicturePdf(side) });
  assert.equal(huge.status, "read");
  if (huge.status === "read") assert.deepEqual({ skipped: huge.result.skipped, blank: huge.result.blank, recognized: huge.result.recognized }, { skipped: 1, blank: 0, recognized: 0 });
  // A full-page scan with a Bates number in its text layer: a candidate, and recognized because the picture covers the page.
  const scan = scannedPage(["Harbour lease agreement for berth twelve", "The tenant keeps the slipway clear at all times."]);
  const stamped = pdfDocument([{ text: ["Exhibit 12 Bates AMP-000123 Confidential"], picture: { jpeg: scan.jpeg, width: scan.width, height: scan.height } }]);
  const text = await reader.read({ kind: "pdf", mode: "text", bytes: stamped });
  assert.equal(text.status, "read");
  if (text.status !== "read") return;
  assert.deepEqual(text.result.needsRecognition, []);
  assert.deepEqual(text.result.mayNeedRecognition, [1]);
  const read = await reader.read({ kind: "pdf", mode: "pages", pages: [1], bytes: stamped });
  assert.equal(read.status, "read");
  if (read.status === "read") assert.match(read.result.pages[0]?.text ?? "", /slipway clear/);
  // A page with as much text of its own and no picture is left alone.
  const plain = pdfDocument([{ text: ["Exhibit 12 Bates AMP-000123 Confidential"] }]);
  const alone = await reader.read({ kind: "pdf", mode: "pages", pages: [1], bytes: plain });
  assert.equal(alone.status, "read");
  if (alone.status === "read") assert.deepEqual({ recognized: alone.result.recognized, withoutText: alone.result.withoutText, pages: alone.result.pages.length }, { recognized: 0, withoutText: 0, pages: 0 });
});

test("pictures: faint print, a page in uneven light, and a page on its side are read; a sky gives nothing at once; German keeps its umlauts", async (t) => {
  void (await sandbox(t));
  const reader = new IndexReader({ recognition: true });
  t.after(() => reader.close());
  const lines = ["The harbour committee met on Tuesday to review", "the dredging schedule for the coming season."];
  const read = async (bytes: Buffer) => {
    const outcome = await reader.read({ kind: "image", bytes });
    return outcome.status === "read" ? outcome.result.pages[0]?.text ?? "" : `(${outcome.status})`;
  };
  // Gray 180 on 208: a faded receipt or pencil.
  assert.match(await read(scannedPage(lines, { ink: "rgb(180,180,180)", paper: "rgb(208,208,208)" }).png), /dredging schedule/);
  // A shadow across the page: one side of it in deep shade.
  const shaded = createCanvas(1275, 1650);
  const context = shaded.getContext("2d");
  const light = context.createLinearGradient(0, 0, 1275, 0);
  light.addColorStop(0, "rgb(110,110,110)");
  light.addColorStop(1, "rgb(245,245,245)");
  context.fillStyle = light;
  context.fillRect(0, 0, 1275, 1650);
  context.fillStyle = "#000000";
  context.font = "34px sans-serif";
  lines.forEach((line, index) => context.fillText(line, 90, 160 + index * 54));
  assert.match(await read(shaded.toBuffer("image/jpeg", 90)), /dredging schedule/);
  // On its side.
  const side = createCanvas(1650, 1275);
  const turned = side.getContext("2d");
  turned.fillStyle = "#ffffff";
  turned.fillRect(0, 0, 1650, 1275);
  turned.translate(1650, 0);
  turned.rotate(Math.PI / 2);
  turned.fillStyle = "#111111";
  turned.font = "34px sans-serif";
  lines.forEach((line, index) => turned.fillText(line, 90, 160 + index * 54));
  assert.match(await read(side.toBuffer("image/png")), /dredging schedule/);
  // A sky: nothing to read, decided without recognition.
  const sky = createCanvas(4000, 3000);
  const skyContext = sky.getContext("2d");
  const blue = skyContext.createLinearGradient(0, 0, 0, 3000);
  blue.addColorStop(0, "rgb(70,120,200)");
  blue.addColorStop(1, "rgb(190,210,240)");
  skyContext.fillStyle = blue;
  skyContext.fillRect(0, 0, 4000, 3000);
  const started = performance.now();
  assert.equal(await read(sky.toBuffer("image/jpeg", 85)), "");
  assert.ok(performance.now() - started < 3_000, `${Math.round(performance.now() - started)} ms`);
  // German: umlauts kept, read German first once the reading looks German.
  const german = await read(scannedPage(["Die Gebühren für Liegeplätze steigen über den Winter.", "Der Hafenausschuss prüft die Gebühren für Boote."]).png);
  assert.match(german, /Gebühren für Liegeplätze/);
});

test("the row finder: rows of letters in a page, chance rows among noise, and none in a gradient; quarter turns keep every pixel", async () => {
  const { grayFromRgba, textRows, turnGray, paperAndMarks } = await import("../src/local/index/reader-pictures.js");
  const toGray = (canvas: import("@napi-rs/canvas").Canvas) => grayFromRgba(canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height).data, canvas.width, canvas.height);
  const page = createCanvas(900, 600);
  const context = page.getContext("2d");
  context.fillStyle = "#ffffff";
  context.fillRect(0, 0, 900, 600);
  context.fillStyle = "#000000";
  context.font = "22px sans-serif";
  for (let row = 0; row < 12; row++) context.fillText("The tenant keeps the slipway clear at all times.", 30, 40 + row * 40);
  assert.ok(textRows(toGray(page)).rows >= 10);
  assert.ok(textRows(toGray(page)).share > 0.5);
  const noise = createCanvas(900, 600);
  const noisy = noise.getContext("2d").createImageData(900, 600);
  let seed = 7;
  for (let index = 0; index < noisy.data.length; index += 4) { seed = (seed * 1103515245 + 12345) & 0x7fffffff; const value = seed % 256; noisy.data[index] = value; noisy.data[index + 1] = value; noisy.data[index + 2] = value; noisy.data[index + 3] = 255; }
  noise.getContext("2d").putImageData(noisy, 0, 0);
  // Noise makes chance rows, but few of its letter-sized marks stand in them.
  assert.ok(textRows(toGray(noise)).share < indexReaderBounds.minRowShare, String(textRows(toGray(noise)).share));
  const gradient = createCanvas(900, 600);
  const fill = gradient.getContext("2d").createLinearGradient(0, 0, 900, 600);
  fill.addColorStop(0, "#202060");
  fill.addColorStop(1, "#c0d0f0");
  gradient.getContext("2d").fillStyle = fill;
  gradient.getContext("2d").fillRect(0, 0, 900, 600);
  assert.equal(textRows(toGray(gradient)).rows, 0);
  assert.ok(paperAndMarks(toGray(gradient)).marks < indexReaderBounds.minInkShare);
  const small = { width: 3, height: 2, data: Uint8Array.from([1, 2, 3, 4, 5, 6]) };
  assert.deepEqual(turnGray(small, 90), { width: 2, height: 3, data: Uint8Array.from([4, 1, 5, 2, 6, 3]) });
  assert.deepEqual(turnGray(turnGray(small, 90), 270), small);
  assert.deepEqual(turnGray(small, 180).data, Uint8Array.from([6, 5, 4, 3, 2, 1]));
});

test("the setting follows the Connected Folder by its id, and this computer's setting overrides every folder's", async (t) => {
  const { root, base, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  await writeFile(join(root, "scan.pdf"), "SCAN ledger of the north quay");
  await index.setReadPicturesAndScans(folder, false);
  // Moved: the same Connected Folder at another path keeps its setting.
  const moved = { id: folder.id, connectedFolderRoot: join(base, "moved") };
  await mkdir(moved.connectedFolderRoot, { recursive: true });
  assert.equal(index.status(moved).readPicturesAndScans, false);
  await index.setReadPicturesAndScans(folder, true);
  // Off on this computer: off for the folder too, whatever its own setting says, and on again with it.
  await index.setReadPicturesAndScansEverywhere(false, [folder]);
  await index.sync(folder);
  let status = index.status(folder);
  assert.equal(status.readPicturesAndScans, true);
  assert.equal(status.readPicturesAndScansEverywhere, false);
  assert.equal(status.recognition?.turnedOff, true);
  await index.setReadPicturesAndScansEverywhere(true, [folder]);
  await index.sync(folder);
  status = index.status(folder);
  assert.equal(status.recognition?.turnedOff, undefined);
  assert.equal(status.recognition?.files, 1);
});

test("a file alternating ordinary pages and bombs costs a handful of readers: after three pages lost for size the rest are settled", async (t) => {
  const { base } = await sandbox(t);
  const pids = join(base, "pids");
  process.env.AMPLEFILE_TEST_FAKE_READER_PIDS = pids;
  t.after(() => { delete process.env.AMPLEFILE_TEST_FAKE_READER_PIDS; });
  const reader = new IndexReader({ entry: fakeReader, recognition: true, graceMs: 200, exitWaitMs: 300, memoryBytes: 300 * 1024 ** 2, memoryPollMs: 50 });
  t.after(() => reader.close());
  const pages = Array.from({ length: 20 }, (_, index) => index + 1);
  const outcome = await reader.read({ kind: "pdf", mode: "pages", pages, bytes: Buffer.from("MANY20 GROWEVEN") });
  assert.equal(outcome.status, "read");
  if (outcome.status === "read") {
    assert.deepEqual(outcome.result.pages.map((page) => page.page), [1, 3, 5]);
    assert.equal(outcome.result.skipped, 17, "three bombs lost, then the rest of the file");
    assert.deepEqual(outcome.result.unread, []);
  }
  const started = readFileSync(pids, "utf8").trim().split("\n").length;
  assert.ok(started <= 8, `${started} readers`);
});

test("a stop hands back what was read of a PDF; the indexer keeps it, the rest waits, and nothing counts against the file", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300 });
  t.after(() => reader.close());
  const controller = new AbortController();
  setTimeout(() => controller.abort(), 700);
  await assert.rejects(reader.read({ kind: "pdf", mode: "pages", pages: [1, 2, 3, 4, 5, 6, 7, 8], bytes: Buffer.from("MANY8 SLOWPAGE") }, controller.signal), (error: Error & { partial?: { pages: Array<{ page: number }>; unread: number[] } }) => {
    assert.equal(error.name, "AbortError");
    assert.ok(error.partial && error.partial.pages.length >= 2 && error.partial.pages.length < 8, JSON.stringify(error.partial));
    assert.equal(error.partial!.pages.length + error.partial!.unread.length, 8);
    return true;
  });
  // Through the indexer: a stop mid-file keeps the pages read and charges nothing.
  await writeFile(join(root, "long.pdf"), "MANY8 SLOWPAGE");
  const stop = new AbortController();
  const pass = syncConnectedFolderIndex(folder, { signal: stop.signal, shouldStop: () => false, resolve: async () => folder, embedder: noEmbedder, reader, extract: {} });
  await new Promise((resolve) => setTimeout(resolve, 900));
  stop.abort();
  await assert.rejects(pass, { name: "AbortError" });
  const store = ConnectedFolderIndexStore.open(root)!;
  try {
    const row = store.getFile("long.pdf")!;
    const waiting = store.pendingPages(row.sha256!);
    assert.ok(waiting.length >= 1 && waiting.length < 8, JSON.stringify(waiting));
    assert.equal(store.recognitionCounts().pages, 8 - waiting.length);
    assert.equal(row.attempts, 0);
    assert.equal(row.inProgress, false);
  } finally { store.close(); }
});

test("small PDFs go to the reader by their bytes and need no disk; large ones by a copy, one at a time, privately, gone when its read ends", async (t) => {
  const { root, folder } = await sandbox(t);
  const { readerCopiesDir } = await import("../src/local/index/reader-copies.js");
  const { readdirSync, statSync, existsSync: exists } = await import("node:fs");
  const copiesAtRead: number[] = [];
  const inner = new IndexReader({ entry: fakeReader, recognition: true });
  const reader: IndexDocumentReader = {
    recognizes: () => true,
    read: (request, signal) => {
      assert.equal(request.kind === "pdf" ? request.bytes : undefined, undefined, "no PDF bytes go by message");
      if (request.kind === "pdf") {
        assert.ok(request.path?.startsWith(readerCopiesDir()));
        assert.equal(statSync(readerCopiesDir()).mode & 0o777, 0o700);
        assert.equal(statSync(request.path!).mode & 0o777, 0o600);
        copiesAtRead.push(readdirSync(readerCopiesDir()).length);
      }
      return inner.read(request, signal);
    },
    close: () => inner.close(),
  };
  // By default a small PDF goes by its bytes: no copy, no disk space.
  {
    const seen: IndexReaderRequest[] = [];
    const plain = new ConnectedFolderIndexService({ embedder: noEmbedder, reader: { recognizes: () => true, read: (request, signal) => { seen.push(request); return inner.read(request, signal); }, close: async () => undefined }, resolve: async () => folder, delays: quiet });
    await writeFile(join(root, "small.pdf"), "MANY2 small ledger");
    await plain.sync(folder);
    await plain.close();
    assert.ok(seen.length >= 2 && seen.every((request) => request.kind === "pdf" && request.bytes !== undefined && request.path === undefined));
    assert.equal(exists(readerCopiesDir()), false);
    await rm(join(root, "small.pdf"));
  }
  // Every PDF counts as large here (the test's seam), so each is read from a copy.
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet, extract: { pdfBytesByMessage: 0 } });
  t.after(() => index.close());
  for (let file = 1; file <= 6; file++) await writeFile(join(root, `scan-${file}.pdf`), `MANY${file} ledger ${file}`);
  await writeFile(join(root, "plain.pdf"), "hello, a text layer");
  await index.sync(folder);
  assert.equal(index.status(folder).recognition?.pages, 21);
  assert.ok(copiesAtRead.length >= 13, `${copiesAtRead.length} reads`);
  assert.deepEqual([...new Set(copiesAtRead)], [1], "one copy at a time, for the read under way");
  assert.deepEqual(readdirSync(readerCopiesDir()), [], "none left once the reads end");
  // A stop mid-read takes its copy too; closing the index takes the folder.
  await writeFile(join(root, "slow.pdf"), "MANY8 SLOWPAGE");
  const stop = new AbortController();
  const pass = syncConnectedFolderIndex(folder, { signal: stop.signal, shouldStop: () => false, resolve: async () => folder, embedder: noEmbedder, reader, extract: { pdfBytesByMessage: 0 } });
  await new Promise((resolve) => setTimeout(resolve, 600));
  stop.abort();
  await assert.rejects(pass, { name: "AbortError" });
  assert.deepEqual(readdirSync(readerCopiesDir()), []);
  await index.close();
  assert.equal(exists(readerCopiesDir()), false);
});

test("a large PDF's copy that cannot be written is not the file's fault: it waits, untouched, pictures and small PDFs do not, and Info's row says why", async (t) => {
  const { root, base, folder } = await sandbox(t);
  const { setDiskSpaceProbeForTests } = await import("../src/local/disk-space.js");
  const { readerCopiesRoot } = await import("../src/local/index/reader-copies.js");
  const reader = new IndexReader({ entry: fakeReader, recognition: true });
  // PDFs past 20 bytes count as large here (the test's seam).
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet, extract: { pdfBytesByMessage: 20 } });
  t.after(() => { setDiskSpaceProbeForTests(null); return index.close(); });
  const releaseHold = () => { const held = ConnectedFolderIndexStore.open(root)!; try { held.setMeta("copyHoldUntil", "0"); } finally { held.close(); } };
  await writeFile(join(root, "scan.pdf"), "SCAN ledger of the north quay");
  await writeFile(join(root, "tiny.pdf"), "SCAN gate");
  await writeFile(join(root, "photo.png"), "a picture of the gate");
  // A full disk.
  setDiskSpaceProbeForTests(async () => 4 * 1024 * 1024);
  await index.sync(folder);
  let store = ConnectedFolderIndexStore.open(root)!;
  try {
    const row = store.getFile("scan.pdf")!;
    assert.deepEqual({ status: row.status, attempts: row.attempts, reason: row.reason }, { status: "pending", attempts: 0, reason: null });
  } finally { store.close(); }
  const status = index.status(folder);
  assert.equal(status.readerCopyProblem, "disk-full");
  assert.match(indexStatusText(status)!.summary, / · Large PDFs are waiting for disk space$/);
  store = ConnectedFolderIndexStore.open(root)!;
  try {
    assert.equal(store.getFile("tiny.pdf")!.status, "indexed", "a small PDF needs no copy");
    assert.equal(store.getFile("photo.png")!.status, "indexed", "a picture needs no copy");
    assert.equal(store.getMeta("copyHoldPasses"), "1", "counted once for the pass");
  } finally { store.close(); }
  assert.equal(index.status(folder).recognition?.pages, 2);
  setDiskSpaceProbeForTests(null);
  releaseHold();
  // A copies folder that is a link elsewhere is not written through.
  const elsewhere = join(base, "elsewhere");
  await mkdir(elsewhere);
  await rm(readerCopiesRoot(), { recursive: true, force: true });
  const { symlinkSync, readdirSync } = await import("node:fs");
  symlinkSync(elsewhere, readerCopiesRoot());
  await index.sync(folder);
  assert.equal(index.status(folder).readerCopyProblem, "not-writable");
  assert.deepEqual(readdirSync(elsewhere), [], "nothing was written into the link's target");
  store = ConnectedFolderIndexStore.open(root)!;
  try { assert.equal(store.getFile("scan.pdf")!.attempts, 0); } finally { store.close(); }
  // Room again: read, and the reason is gone.
  await rm(readerCopiesRoot(), { force: true });
  releaseHold();
  await index.sync(folder);
  assert.equal(index.status(folder).readerCopyProblem, undefined);
  assert.equal(index.status(folder).recognition?.pages, 3);
});

test("copies of a process that is gone are swept at start; a live process's are left alone", async (t) => {
  await sandbox(t);
  const { readerCopiesRoot } = await import("../src/local/index/reader-copies.js");
  const started = Math.round((Date.now() - process.uptime() * 1000) / 1000);
  const live = join(readerCopiesRoot(), `${process.pid}-${started}-aaaaaaaa`);
  const dead = join(readerCopiesRoot(), "999999-1700000000-bbbbbbbb");
  const reused = join(readerCopiesRoot(), `${process.pid}-1700000000-cccccccc`);
  for (const folder of [live, dead, reused]) {
    await mkdir(folder, { recursive: true });
    await writeFile(join(folder, "0b8f9c1e-1111-4222-8333-944455556666.pdf"), "copy");
  }
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader: new IndexReader({ entry: fakeReader }), delays: quiet });
  t.after(() => index.close());
  assert.equal(existsSync(live), true, "a live process's copies stay");
  assert.equal(existsSync(dead), false, "a gone process's copies are swept");
  assert.equal(existsSync(reused), false, "a pid now another process's: the folder's own process is gone");
});

test("the reader reads only copies in its own folder: a path elsewhere or a link is refused, and a missing copy is the host's, not the file's", async (t) => {
  const { base } = await sandbox(t);
  const { readerCopiesDir } = await import("../src/local/index/reader-copies.js");
  const reader = new IndexReader({ recognition: true });
  t.after(() => reader.close());
  const outside = join(base, "outside.pdf");
  await writeFile(outside, pdfDocument([{ text: ["A secret outside the copies folder."] }]));
  // Refused, and a refusal is the host's mistake: the file is not settled.
  const refused = await reader.read({ kind: "pdf", mode: "text", path: outside });
  assert.deepEqual(refused.status === "unavailable" ? refused.detail : refused, "The reader may not read that copy.");
  await mkdir(readerCopiesDir(), { recursive: true, mode: 0o700 });
  const { symlinkSync } = await import("node:fs");
  const link = join(readerCopiesDir(), "0b8f9c1e-1111-4222-8333-944455556666.pdf");
  symlinkSync(outside, link);
  const linked = await reader.read({ kind: "pdf", mode: "text", path: link });
  assert.deepEqual(linked.status === "unavailable" ? linked.detail : linked, "The reader may not read that copy.");
  // A second name for a file (a hard link) is refused too.
  const { linkSync, rmSync } = await import("node:fs");
  rmSync(link);
  const original = join(readerCopiesDir(), "0b8f9c1e-1111-4222-8333-944455556668.pdf");
  await writeFile(original, pdfDocument([{ text: ["A copy with a second name."] }]));
  linkSync(original, join(base, "second-name.pdf"));
  const twice = await reader.read({ kind: "pdf", mode: "text", path: original });
  assert.deepEqual(twice.status === "unavailable" ? twice.detail : twice, "The reader may not read that copy.");
  const gone = await reader.read({ kind: "pdf", mode: "text", path: join(readerCopiesDir(), "0b8f9c1e-1111-4222-8333-944455556667.pdf") });
  assert.equal(gone.status, "unavailable");
});

test("pictures left out for their size cost nothing: a document with honest oversize pages and a reader replaced is read to the end", async (t) => {
  await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, graceMs: 200, exitWaitMs: 300, memoryBytes: 300 * 1024 ** 2, memoryPollMs: 50 });
  t.after(() => reader.close());
  const outcome = await reader.read({ kind: "pdf", mode: "pages", pages: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10], bytes: Buffer.from("MANY10 LEFTOUT3 GROWAFTER4") });
  assert.equal(outcome.status, "read");
  if (outcome.status === "read") {
    assert.deepEqual(outcome.result.pages.map((page) => page.page), [4, 5, 6, 7, 8, 9, 10]);
    assert.equal(outcome.result.skipped, 3);
  }
});

test("the German re-read: German with or without function words is read German first; French, Spanish, and English are not", () => {
  const cases: Array<[string, boolean]> = [
    ["Der Hafenausschuss tagte am Dienstag, um den Baggerplan zu prufen.", true],
    ["Liegeplatzgebühr Oktober 186,00 Stromzähler Ablesung", true],
    ["Rechnung Liegeplatzgebuhr Stromzáhler Múllgebúhr Gesamtbetrag", true],
    ["Le comité des usagers a examiné des devis pour la réfection des quais.", false],
    ["El puerto es pequeño y la entrada es estrecha, pero el muelle es nuevo.", false],
    ["I am sure the die is cast, and I am told the den is closed at ten am.", false],
    ["A comissão do porto reuniu-se das dez às onze para rever o calendário.", false],
  ];
  for (const [text, german] of cases) assert.equal(looksGerman(text), german, text);
});

test("lines in capitals in a reading in small letters are found, and headings are kept by the reading itself", () => {
  const letter = "CONFIDENTIAL INFORMATION\nThis letter sets out the terms on which the berth is let.\nINDEMNIFICATION LIMITATION\nThe holder shall keep the authority harmless.";
  assert.deepEqual(shoutedLines(letter), [0, 2]);
  assert.equal(keptReading(letter), letter, "headings stay unless a Japanese reading shows them to be Japanese");
  assert.deepEqual(shoutedLines("NOTICE OF TERMINATION\nYOU ARE HEREBY NOTIFIED"), [], "a page all in capitals has no lines apart");
});

test("a page the file's time cuts off mid-reading waits for the next pass rather than counting as no text", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ recognition: true, limits: { recognitionFileMs: 1_200 } });
  t.after(() => reader.close());
  const pages = [0, 1, 2, 3].map((index) => scannedPage([`Ledger page ${index + 1} of the north quay accounts`, "Berth fees and mooring charges for the winter months."]));
  await writeFile(join(root, "scan.pdf"), pdfDocument(pages.map((page) => ({ picture: { jpeg: page.jpeg, width: page.width, height: page.height } }))));
  for (let pass = 0; pass < 12; pass++) {
    assert.equal(await syncConnectedFolderIndex(folder, { signal: new AbortController().signal, shouldStop: () => false, resolve: async () => folder, embedder: noEmbedder, reader, extract: {} }), "done");
    const store = ConnectedFolderIndexStore.open(root)!;
    const counts = store.recognitionCounts();
    store.close();
    assert.equal(counts.withoutText, 0, `pass ${pass}: no page was counted as without text`);
    if (!counts.waitingPages) break;
  }
  const store = ConnectedFolderIndexStore.open(root)!;
  try { assert.deepEqual({ pages: store.recognitionCounts().pages, waiting: store.recognitionCounts().waitingPages }, { pages: 4, waiting: 0 }); } finally { store.close(); }
});

test("a process ended by SIGTERM, SIGINT, or SIGHUP takes its copies with it and still ends by the signal", async (t) => {
  const { base } = await sandbox(t);
  for (const signal of ["SIGTERM", "SIGINT", "SIGHUP"] as const) {
    const script = join(base, `copies-${signal}.mts`);
    const state = join(base, `state-${signal}`);
    await writeFile(script, `
const { configureAmpleFileStateRoot } = await import(${JSON.stringify(fileURLToPath(new URL("../src/local/state-paths.ts", import.meta.url)))});
configureAmpleFileStateRoot(${JSON.stringify(state)});
const { readerCopiesDir } = await import(${JSON.stringify(fileURLToPath(new URL("../src/local/index/reader-copies.ts", import.meta.url)))});
const { mkdirSync, writeFileSync } = await import("node:fs");
mkdirSync(readerCopiesDir(), { recursive: true });
writeFileSync(readerCopiesDir() + "/0b8f9c1e-1111-4222-8333-944455556666.pdf", "copy");
process.send(readerCopiesDir());
setInterval(() => undefined, 1000);
`);
    const child = fork(script, [], { execArgv: ["--import", "tsx"], stdio: ["ignore", "ignore", "inherit", "ipc"] });
    const folder = await new Promise<string>((resolve) => child.once("message", (message) => resolve(String(message))));
    assert.equal(existsSync(folder), true);
    const ended = new Promise<NodeJS.Signals | null>((resolve) => child.once("exit", (_code, how) => resolve(how)));
    child.kill(signal);
    assert.equal(await ended, signal, "the signal still ends the process");
    assert.equal(existsSync(folder), false, `${signal}: the copies went with it`);
  }
});

test("recognition goes on while searches keep arriving: queries come first for the embedder, and no page is read twice", async (t) => {
  const { root, folder } = await sandbox(t);
  // An embedder that serves queries first: background work waits a second after each.
  let lastQueryAt = 0;
  const embedder = {
    id: "test-priority",
    dimension: 4,
    available: () => true,
    acceptsBackgroundWork: () => Date.now() - lastQueryAt > 1_000,
    backgroundResumesAt: () => (Date.now() - lastQueryAt > 1_000 ? null : lastQueryAt + 1_000),
    async embed(inputs: Array<{ text: string }>, _signal?: AbortSignal, options: { priority?: "query" | "background" } = {}) {
      if (options.priority === "query") lastQueryAt = Date.now();
      await new Promise((resolve) => setTimeout(resolve, 20));
      return inputs.map(() => ({ vector: new Float32Array([1, 0, 0, 0]) }));
    },
    close: async () => undefined,
  };
  const real = new IndexReader({ entry: fakeReader, recognition: true });
  const readPages: number[] = [];
  const reader: IndexDocumentReader = {
    recognizes: () => real.recognizes(),
    async read(request, signal) {
      const outcome = await real.read(request, signal);
      if (request.kind === "pdf" && request.mode === "pages") {
        const result = outcome.status === "read" ? outcome.result : outcome.status === "ended-reader" ? outcome.partial : undefined;
        for (const page of result?.pages ?? []) readPages.push(page.page);
      }
      return outcome;
    },
    close: () => real.close(),
  };
  const index = new ConnectedFolderIndexService({ embedder, reader, resolve: async () => folder, delays: quiet, recognitionSliceMs: 400 });
  t.after(() => index.close());
  await writeFile(join(root, "notes.md"), "notes about the quay\n");
  // Eight pictures of 300 ms each: with a slice of 400 ms they take several passes, each behind searches.
  for (let picture = 1; picture <= 8; picture++) await writeFile(join(root, `p${picture}.png`), `SLOW picture ${picture}`);
  await writeFile(join(root, "minutes.pdf"), "MANY20 SLOWPAGE");
  const started = Date.now();
  const progress: number[] = [];
  let recognition = index.status(folder).recognition;
  // A search every 100 ms, each waiting for the folder's sync as the app's search does; they overlap.
  const searches: Array<Promise<unknown>> = [];
  while (Date.now() - started < 30_000 && !(recognition && recognition.pages === 28 && recognition.files === 9 && !recognition.waitingFiles)) {
    searches.push(index.recall(folder, "quay"));
    recognition = index.status(folder).recognition;
    progress.push(recognition?.pages ?? 0);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  await Promise.all(searches);
  assert.ok(recognition, "recognition is counted");
  assert.deepEqual({ pages: recognition.pages, files: recognition.files, waitingFiles: recognition.waitingFiles, waitingPages: recognition.waitingPages }, { pages: 28, files: 9, waitingFiles: 0, waitingPages: 0 }, `read meanwhile: ${progress.join(" ")}`);
  assert.ok(new Set(progress).size >= 4, `reading went on between searches: ${progress.join(" ")}`);
  assert.deepEqual([...readPages].sort((a, b) => a - b), Array.from({ length: 20 }, (_, index) => index + 1), "every page read once, none again");
  assert.ok(progress.every((pages, index) => !index || pages >= progress[index - 1]), "what was read stays read");
  const found = await index.recall(folder, "page 20 north quay ledger", { refresh: "background" });
  assert.ok(found.hits.some((hit) => hit.location?.page === 20 && hit.location.recognized === true));
});

test("one recognition held open across searches is never stopped or started again", async (t) => {
  const { root, folder } = await sandbox(t);
  let release!: () => void;
  const held = new Promise<void>((resolve) => { release = resolve; });
  const signals: Array<AbortSignal | undefined> = [];
  let pictureReads = 0;
  const reader: IndexDocumentReader = {
    recognizes: () => true,
    async read(request, signal) {
      if (request.kind === "image") {
        pictureReads++;
        signals.push(signal);
        await held;
      }
      return { status: "read", result: { pageCount: 1, pages: [{ page: 1, text: "held picture of the quay", recognized: true }], needsRecognition: [], mayNeedRecognition: [], recognized: 1, withoutText: 0, skipped: 0, blank: 0, unread: [], truncated: false, languages: ["eng+spa+deu"] } };
    },
    close: async () => undefined,
  };
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  await writeFile(join(root, "notes.md"), "notes about the quay\n");
  await writeFile(join(root, "held.png"), "a picture");
  void index.sync(folder);
  for (let wait = 0; wait < 100 && !pictureReads; wait++) await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(pictureReads, 1, "the picture's recognition began");
  // Searches arrive every 100 ms while it is held: each answers, and none stops or restarts it.
  const searches = [];
  for (let search = 0; search < 6; search++) {
    searches.push(index.recall(folder, "quay", { waitMs: 200 }));
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  const answers = await Promise.all(searches);
  assert.ok(answers.every((answer) => answer.hits.some((hit) => hit.path === "notes.md")), "every search was answered meanwhile");
  assert.equal(pictureReads, 1, "recognition was not started again");
  assert.equal(signals[0]?.aborted, false, "nor stopped");
  release();
  await index.sync(folder);
  const result = await index.recall(folder, "held picture", { refresh: "background" });
  assert.ok(result.hits.some((hit) => hit.path === "held.png" && hit.location?.recognized === true));
  assert.equal(pictureReads, 1, "it was read once in all");
});

test("the reader's failures carry no words of a file: fixed messages and safe facts only, in the log, the reader, and the status", async (t) => {
  const { root, folder } = await sandbox(t);
  const planted = "PLANTED-READER-TEXT";
  const warnings: string[] = [];
  const warn = console.warn;
  console.warn = (...args: unknown[]) => { warnings.push(args.map(String).join(" ")); };
  t.after(() => { console.warn = warn; });
  // Facts are made only of safe forms: a path, a message, or a name with spaces is dropped.
  const facts = errorFacts(Object.assign(new Error(`Cannot find module '/Users/someone/${planted}/x' ${planted}`), { code: "ENOENT" }));
  assert.deepEqual(facts, { errno: "ENOENT", errorName: "Error" });
  assert.equal(failureText("Text recognition could not start.", { module: "tesseract.js-core/tesseract-core-simd-lstm", thread: "failed" }), "Text recognition could not start (module: tesseract.js-core/tesseract-core-simd-lstm; thread: failed).");
  assert.equal(readerFailureText(`unknown ${planted}`, { errorName: `${planted} Error`, module: `../${planted}` }), "The index reader failed.");
  // Strings shaped like an allowed fact are not facts: each is one of a closed list, or a whole number in range.
  assert.equal(readerFailureText("reader-error", { errno: "EPLANTED", errorName: "PlantedTextError", module: "tesseract.js-core/planted", thread: "online ", engine: "latin2", exitCode: 1.5, seconds: 99_999 }), "The index reader failed.");
  assert.equal(readerFailureText("reader-error", { errno: { toString: () => "ENOENT" }, errorName: ["TypeError"] }), "The index reader failed.");

  // A stand-in reader whose failures quote the file in their text, code, and facts.
  const fake = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300 });
  t.after(() => fake.close());
  const leak = await fake.read({ kind: "image", bytes: Buffer.from(`LEAK ${planted}`) });
  assert.deepEqual(leak, { status: "retry", detail: "The index reader failed." });
  const recognitionFailed = await fake.read({ kind: "image", bytes: Buffer.from(`RECOGFAIL ${planted}`) });
  assert.deepEqual(recognitionFailed, { status: "retry", detail: "Text recognition failed on this file." });
  const broken = await fake.read({ kind: "pdf", mode: "text", bytes: Buffer.from(`BROKEN ${planted}`) });
  assert.deepEqual(broken, { status: "unreadable", detail: "PDF.js could not read the file (error: InvalidPDFException)." });

  // The real reader, on a malformed PDF and a damaged picture that carry the planted words.
  const reader = new IndexReader({ recognition: true });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  const malformed = Buffer.from(`%PDF-1.4\n1 0 obj\n<< /Type /${planted} /Kids /${planted} >>\nendobj\ntrailer\n<< /Root 1 0 R /${planted} (${planted}) >>\n%%EOF\n`, "latin1");
  const pdf = await reader.read({ kind: "pdf", mode: "text", bytes: malformed });
  assert.equal(pdf.status, "unreadable");
  assert.match(pdf.status === "unreadable" ? pdf.detail : "", /^PDF\.js could not read the file( \(error: [A-Za-z]+\))?\.$/u);
  const png = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), Buffer.from(`${planted} not a picture ${planted}`)]);
  const picture = await reader.read({ kind: "image", bytes: png });
  assert.ok(picture.status === "unreadable" || picture.status === "too-large", picture.status);
  await writeFile(join(root, "malformed.pdf"), malformed);
  await writeFile(join(root, "damaged.png"), png);
  await index.sync(folder);
  const status = index.status(folder);
  const seen = JSON.stringify({ leak, recognitionFailed, broken, pdf, picture, warnings, last: [fake.lastFailure(), reader.lastFailure()], status });
  assert.equal(seen.includes(planted), false, `a file's words were said: ${seen}`);
  assert.equal(/\/Users\/|[\u0000-\u0008\u000b-\u001f]/u.test(seen), false, "nor a path or a control character");
});

test("recognition that fails on one file is that file's: nothing else pauses, and the next picture is read", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300 });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  await writeFile(join(root, "a-fails.png"), "RECOGFAIL on this picture");
  await writeFile(join(root, "b-fine.png"), "a fine picture of the quay");
  await index.sync(folder);
  assert.equal(reader.recognitionFault(), null, "recognition is not paused");
  assert.equal(reader.recognitionResumesAt(), null);
  const store = ConnectedFolderIndexStore.open(root)!;
  try {
    const failed = store.getFile("a-fails.png")!;
    assert.equal(failed.status, "pending");
    assert.equal(failed.attempts, 1, "the file's own try is counted, by its own retry rules");
    assert.equal(store.getFile("b-fine.png")?.status, "indexed", "the next picture was read");
  } finally { store.close(); }
  assert.equal(index.status(folder).recognitionNotWorking, undefined);
});

test("recognition that will not start partway through a PDF keeps the pages read, charges nothing, and waits for its resume time", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300 });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  await writeFile(join(root, "long.pdf"), "MANY6 STARTFAILAFTER2");
  await index.sync(folder);
  const store = ConnectedFolderIndexStore.open(root)!;
  try {
    const row = store.getFile("long.pdf")!;
    assert.equal(row.status, "indexed", "its text layer stays searchable");
    assert.deepEqual(store.pendingPages(row.sha256!), [3, 4, 5, 6], "the two pages read are kept; the rest wait");
    assert.equal(row.attempts, 0, "nothing is counted against the file");
    assert.equal(row.reason, null);
  } finally { store.close(); }
  assert.ok((reader.recognitionResumesAt() ?? 0) > Date.now(), "recognition waits for its resume time");
  assert.equal(index.status(folder).recognition?.pages, 2);
  assert.match(index.status(folder).recognitionNotWorking ?? "", /^Text recognition could not start/u);
});

test("paused recognition opens no file; only a reading by the engine clears its fault; a folder with pictures off does not show it", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300, recognitionPauseMs: 400 });
  let recognizing = 0;
  const counting: IndexDocumentReader = {
    recognizes: () => reader.recognizes(),
    read: (request, signal) => { if (request.kind === "image" || request.mode === "pages") recognizing++; return reader.read(request, signal); },
    close: () => reader.close(),
    lastFailure: () => reader.lastFailure(),
    recognitionFault: () => reader.recognitionFault(),
    recognitionResumesAt: () => reader.recognitionResumesAt(),
  };
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader: counting, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  assert.equal((await reader.read({ kind: "image", bytes: Buffer.from("NORECOG") })).status, "unavailable");
  const fault = reader.recognitionFault();
  assert.ok(fault);
  // While paused, nothing is handed over for recognition.
  await writeFile(join(root, "locked.png"), "a picture");
  await writeFile(join(root, "scan.pdf"), "MANY3");
  await index.sync(folder);
  assert.equal(recognizing, 0, "nothing was handed to the reader for recognition while paused");
  // Nor opened: a picture that can no longer be opened is not tried (had it been, its read would have failed and counted).
  await chmod(join(root, "locked.png"), 0o000);
  t.after(() => chmod(join(root, "locked.png"), 0o644).catch(() => undefined));
  await index.sync(folder);
  assert.equal(recognizing, 0);
  const locked = await stat(join(root, "locked.png"));
  const direct = await extractIndexableFile(root, "locked.png", { size: locked.size, mtimeMs: locked.mtimeMs }, { reader: counting, recognize: true });
  assert.equal(direct.status, "deferred", "the file is not opened while recognition is paused");
  const store = ConnectedFolderIndexStore.open(root)!;
  try {
    assert.equal(store.getFile("locked.png")?.attempts ?? 0, 0, "the picture was not opened");
    assert.equal(store.getFile("scan.pdf")?.attempts ?? 0, 0);
  } finally { store.close(); }
  // A folder with reading pictures and scans off does not show the fault as its own.
  await index.setReadPicturesAndScans(folder, false);
  const off = index.status(folder);
  assert.equal(off.recognitionNotWorking, undefined);
  assert.equal(off.readerDetail, undefined);
  await index.setReadPicturesAndScans(folder, true);
  assert.equal(index.status(folder).recognitionNotWorking, fault);
  // After the pause, a blank picture is read without the engine: the fault stands.
  await new Promise((resolve) => setTimeout(resolve, 500));
  assert.equal((await reader.read({ kind: "image", bytes: Buffer.from("BLANK picture") })).status, "read");
  assert.equal(reader.recognitionFault(), fault, "a blank picture proves nothing about the engine");
  // A picture the engine reads clears it.
  assert.equal((await reader.read({ kind: "image", bytes: Buffer.from("a picture the engine reads") })).status, "read");
  assert.equal(reader.recognitionFault(), null);
  assert.equal(reader.lastFailure(), null);
});

test("tesseract.js's own core selector loads only a core the app ships, on relaxed SIMD, SIMD, and neither", async (t) => {
  const { base } = await sandbox(t);
  const require = createRequire(import.meta.url);
  const { tesseractCoreFiles } = require("../scripts/index-reader-files.cjs") as { tesseractCoreFiles: string[] };
  const shipped = new Set(tesseractCoreFiles.filter((name) => name.endsWith(".js")).map((name) => name.replace(/\.js$/u, "")));
  const thread = fileURLToPath(new URL("../src/local/index/reader-recognition-thread.ts", import.meta.url));
  // The real recognition thread, in a worker thread, with the CPU's features and the cores stood in for: what
  // its adapter's getCore asks for, as tesseract.js's worker calls it (with its `lstmOnly` boolean).
  const harness = join(base, "core-harness.mjs");
  await writeFile(harness, `
import Module from "node:module";
import { parentPort, workerData } from "node:worker_threads";
const requested = [];
let adapter = null;
const load = Module._load;
Module._load = function (request, parent, isMain) {
  if (request === "wasm-feature-detect") return { simd: async () => workerData.branch !== "none", relaxedSimd: async () => workerData.branch === "relaxed" };
  if (request.startsWith("tesseract.js-core/")) { requested.push(request.slice("tesseract.js-core/".length)); return {}; }
  if (/tesseract\\.js[\\\\/]src[\\\\/]worker-script[\\\\/]index\\.js$/.test(request)) return { setAdapter: (value) => { adapter = value; }, dispatchHandlers() {} };
  return load.apply(this, arguments);
};
await import(${JSON.stringify(thread)});
for (const lstmOnly of [true, false]) await adapter.getCore(lstmOnly, undefined, { progress() {} });
parentPort.postMessage(requested);
process.exit(0);
`);
  const { Worker } = await import("node:worker_threads");
  for (const branch of ["relaxed", "simd", "none"]) {
    const requested = await new Promise<string[]>((resolve, reject) => {
      const worker = new Worker(harness, { workerData: { branch }, execArgv: ["--import", "tsx"] });
      worker.once("message", resolve);
      worker.once("error", reject);
    });
    const expected = branch === "relaxed" ? "tesseract-core-relaxedsimd-lstm" : branch === "simd" ? "tesseract-core-simd-lstm" : "tesseract-core-lstm";
    assert.deepEqual(requested, [expected], `${branch}: the LSTM core, once (getCore keeps it)`);
    assert.ok(requested.every((name) => shipped.has(name)), `${branch}: ${requested.join(", ")} ships`);
  }
});

test("a file that fails with the reader running is that file's alone: three such PDFs hold nothing back, and their pages read are kept", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300 });
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  t.after(() => index.close());
  for (const name of ["a.pdf", "b.pdf", "c.pdf"]) await writeFile(join(root, name), `MANY4 RECOGFAILAFTER1 ${name}`);
  await writeFile(join(root, "z-healthy.png"), "a healthy picture of the quay");
  await index.sync(folder);
  const store = ConnectedFolderIndexStore.open(root)!;
  try {
    for (const name of ["a.pdf", "b.pdf", "c.pdf"]) {
      const row = store.getFile(name)!;
      assert.equal(row.attempts, 1, `${name}: one try of its own`);
      assert.equal(row.reason, null, `${name}: not recorded as having stopped the reader`);
      assert.deepEqual(store.pendingPages(row.sha256!), [2, 3, 4], `${name}: its first page read is kept`);
    }
    assert.equal(store.getFile("z-healthy.png")?.status, "indexed", "the healthy picture was read in the same pass");
    assert.equal(Number(store.getMeta("readerHoldUntil") ?? 0), 0, "no reader-ends hold: no reader ended");
  } finally { store.close(); }
});

test("only the engine that would not start clears its fault by reading; another engine's reading does not", async (t) => {
  await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300, recognitionPauseMs: 300 });
  t.after(() => reader.close());
  const picture = (text: string) => ({ kind: "image" as const, bytes: Buffer.from(text) });
  assert.equal((await reader.read(picture("NORECOGOTHER"))).status, "unavailable");
  const fault = reader.recognitionFault();
  assert.equal(fault, "Text recognition could not start (engine: other; thread: failed).");
  const firstPause = (reader.recognitionResumesAt() ?? 0) - Date.now();
  await new Promise((resolve) => setTimeout(resolve, 400));
  // The Latin engine reads well: the Japanese engine's fault stands, and its backoff is not reset.
  assert.equal((await reader.read(picture("a Latin picture"))).status, "read");
  assert.equal(reader.recognitionFault(), fault);
  assert.equal((await reader.read(picture("NORECOGOTHER again"))).status, "unavailable");
  const secondPause = (reader.recognitionResumesAt() ?? 0) - Date.now();
  assert.ok(secondPause > firstPause * 1.5, `the pause doubled (${firstPause} then ${secondPause} ms)`);
  await new Promise((resolve) => setTimeout(resolve, secondPause + 100));
  // A reading by the Japanese engine itself clears it.
  assert.equal((await reader.read(picture("OTHERREAD a picture read in both scripts"))).status, "read");
  assert.equal(reader.recognitionFault(), null);
});

test("recognition whose library will not load is an engine that would not start, never a file's retry", async (t) => {
  const { base } = await sandbox(t);
  const hidden = join(base, "hidden-tesseract.mts");
  await writeFile(hidden, `
import { registerHooks } from "node:module";
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "tesseract.js") throw Object.assign(new Error("Cannot find module 'tesseract.js'"), { code: "MODULE_NOT_FOUND" });
    return nextResolve(specifier, context);
  },
});
await import(${JSON.stringify(indexReaderEntry())});
`);
  const { nodeIndexWorkerLauncher } = await import("../src/local/index/index-worker-process.js");
  const reader = new IndexReader({ recognition: true, exitWaitMs: 300, launcher: (_entry, options) => nodeIndexWorkerLauncher(hidden, options) });
  t.after(() => reader.close());
  const outcome = await reader.read({ kind: "image", bytes: textPicture(["A page of plain text to recognize", "and a second line of it."]).png });
  assert.equal(outcome.status, "unavailable", JSON.stringify(outcome));
  assert.equal(reader.recognitionFault(), "Text recognition could not start (engine: latin; module: tesseract.js; error: MODULE_NOT_FOUND; error: Error; thread: not started).");
});
