import assert from "node:assert/strict";
import { fork } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { mkdir, mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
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
import { extractIndexableFile } from "../src/local/index/extract.js";
import { ConnectedFolderIndexService, syncConnectedFolderIndex, type IndexedConnectedFolder } from "../src/local/index/indexer.js";
import { indexReaderBounds, oddWordShare } from "../src/local/index/reader-bounds.js";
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

test("pictures and scanned, mixed, and text PDFs are read through the real reader, found by their words, and marked as read from an image", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ recognition: true, workers: () => 2 });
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
  assert.deepEqual(coverage.recognition, { files: 4, pages: 4, withoutText: 1, skipped: 0, waitingFiles: 0, waitingPages: 0 });
  assert.equal(coverage.files?.pending, 0);
  assert.equal(coverage.wordsComplete, true);
  // The words every surface uses for a hit read from an image.
  assert.equal(describeLocation({ page: 2, recognized: true }), "page 2, read from an image");
  assert.equal(recallLocationText({ location: { page: 2, recognized: true } }), "Page 2 · read from an image");
  assert.equal(recallLocationText({ location: { recognized: true } }), "Read from an image");
  assert.match(recognitionSentence(coverage.recognition)!, /4 files read from images \(4 pages; such text can be misread/);
});

test("recognition waits until the folder's other files are read, and takes a slice of time per pass", async (t) => {
  const { root, folder } = await sandbox(t);
  const calls: Array<{ kind: string; recognize: boolean; textIndexed: boolean }> = [];
  const slow: IndexDocumentReader = {
    recognizes: () => true,
    async read(request: IndexReaderRequest): Promise<IndexReaderOutcome> {
      const store = ConnectedFolderIndexStore.open(root, { create: false });
      const textIndexed = store?.getFile("z-last-by-name.md")?.status === "indexed";
      store?.close();
      calls.push({ kind: request.kind, recognize: request.recognize, textIndexed });
      await new Promise((resolve) => setTimeout(resolve, 40));
      return { status: "read", result: { pageCount: 1, pages: [{ page: 1, text: Buffer.from(request.bytes).toString("utf8"), recognized: true }], needsRecognition: [], recognized: 1, withoutText: 0, skipped: 0, truncated: false, languages: ["eng+spa+deu"] } };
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
  assert.ok(calls.every((call) => call.recognize && call.textIndexed), JSON.stringify(calls));
  // The slice ran out after the first picture: the rest wait for the folder's next pass, which is already asked for.
  assert.equal(calls.length, 1);
  const status = index.status(folder);
  assert.equal(status.recognition?.waitingFiles, 2);
  assert.equal(status.wordsComplete, false, "files waiting for recognition are not read yet");
  assert.equal(status.scheduled, true);
  assert.equal(indexStatusText({ ...status, running: true })?.summary, "Reading scanned pages… 1 of 3");
});

test("budgets hold: pages past the per-file budget are skipped and counted, and pixels are bounded", async (t) => {
  const { root } = await sandbox(t);
  const reader = new IndexReader({ recognition: true, workers: () => 1, limits: { maxRecognizedPages: 2, maxRecognitionPixels: 1_000_000 } });
  t.after(() => reader.close());
  const page = textPicture(["Ledger page"], { width: 600, size: 30 });
  await writeFile(join(root, "many.pdf"), pdfDocument(Array.from({ length: 5 }, () => ({ picture: { jpeg: page.jpeg, width: page.width, height: page.height } }))));
  const many = await extract(root, "many.pdf", { reader, recognize: true });
  assert.equal(many.status, "indexed");
  assert.deepEqual(many.status === "indexed" ? many.recognition : null, { recognized: 2, withoutText: 0, skipped: 3 });

  // A picture claiming 40,000 × 40,000 pixels is refused from its header, never decoded.
  await writeFile(join(root, "claims.png"), whitePng(40_000, 40_000, { claimOnly: true }));
  let started = performance.now();
  assert.equal((await extract(root, "claims.png", { reader, recognize: true })).status, "too-large");
  assert.ok(performance.now() - started < 10_000);

  // A decompression bomb within the decode bound (49 megapixels in a few
  // kilobytes) is decoded in the reader, scaled to the pixel budget, and
  // gives no text; the host never holds its pixels.
  const bomb = whitePng(7_000, 7_000);
  assert.ok(bomb.length < 1024 * 1024);
  await writeFile(join(root, "bomb.png"), bomb);
  const hostBefore = process.memoryUsage().rss;
  started = performance.now();
  const decoded = await extract(root, "bomb.png", { reader, recognize: true });
  assert.equal(decoded.status, "indexed");
  assert.deepEqual(decoded.status === "indexed" ? decoded.recognition : null, { recognized: 0, withoutText: 1, skipped: 0 });
  assert.ok(process.memoryUsage().rss - hostBefore < 150 * 1024 ** 2, "the host never decodes the picture");
  t.diagnostic(`a 49-megapixel bomb took ${Math.round(performance.now() - started)} ms in the reader`);

  // A PDF listing thousands of pages is read to the page bound, quickly.
  await writeFile(join(root, "thousands.pdf"), pdfDocument([{ text: ["One line on a page listed many times over."] }], { repeat: 3_000 }));
  started = performance.now();
  const long = await extract(root, "thousands.pdf", { reader, recognize: true });
  assert.equal(long.status, "indexed");
  assert.equal(long.status === "indexed" ? long.truncated : null, true);
  assert.equal(long.status === "indexed" ? Math.max(...long.chunks.map((chunk) => chunk.location.page ?? 0)) : null, indexReaderBounds.maxPdfPages);
  t.diagnostic(`3,000 listed pages read to ${indexReaderBounds.maxPdfPages} in ${Math.round(performance.now() - started)} ms`);

  // A page of 200 by 200 inches is rendered within the pixel budget.
  const poster = textPicture(["Poster"], { width: 400, size: 40 });
  await writeFile(join(root, "poster.pdf"), pdfDocument([{ picture: { jpeg: poster.jpeg, width: poster.width, height: poster.height }, size: [14_400, 14_400] }]));
  started = performance.now();
  assert.equal((await extract(root, "poster.pdf", { reader, recognize: true })).status, "indexed");
  assert.ok(performance.now() - started < 60_000);
});

test("a page in a script no bundled model reads gives no text rather than wrong words", async (t) => {
  // Russian read as Latin comes back confident and full of words that are no words.
  assert.ok(oddWordShare("Co6paHue XnnbLoB COCTOUTCA B YETBEPT BEYEPOM. O6cyanm peMoHT nudpTa n y6opKy ABOpa.") > indexReaderBounds.maxOddWordShare);
  assert.equal(oddWordShare("Order 2 gal of paint, 10kg of plaster, and the 3rd ladder."), 0);
  const reader = new IndexReader({ recognition: true, workers: () => 1 });
  t.after(() => reader.close());
  const russian = textPicture(["Собрание жильцов состоится в четверг вечером.", "Обсудим ремонт лифта и уборку двора."]);
  const outcome = await reader.read({ kind: "image", bytes: russian.png, recognize: true });
  assert.equal(outcome.status, "read");
  if (outcome.status !== "read") return;
  assert.deepEqual({ pages: outcome.result.pages, withoutText: outcome.result.withoutText }, { pages: [], withoutText: 1 });
});

test("hostile and damaged files cost a bounded amount and never the host", async (t) => {
  const { root } = await sandbox(t);
  const reader = new IndexReader({ recognition: true, workers: () => 1 });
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
  // The reader is still there for the next file.
  await writeFile(join(root, "good.pdf"), good);
  const read = await extract(root, "good.pdf", { reader, recognize: true });
  assert.equal(read.status, "indexed");
});

test("the reader starts on demand, ends when idle, is ended for a hang or a stop, and starts again", async (t) => {
  const { base } = await sandbox(t);
  const pids = join(base, "pids");
  process.env.AMPLEFILE_TEST_FAKE_READER_PIDS = pids;
  t.after(() => { delete process.env.AMPLEFILE_TEST_FAKE_READER_PIDS; });
  const reader = new IndexReader({ entry: fakeReader, recognition: true, idleMs: 200, graceMs: 200, exitWaitMs: 300, limits: { textFileMs: 300, pageMs: 300 } });
  t.after(() => reader.close());
  const started = () => existsSync(pids) ? readFileSync(pids, "utf8").trim().split("\n").filter(Boolean) : [];
  const alive = (pid: string) => { try { process.kill(Number(pid), 0); return true; } catch { return false; } };
  const bytes = (text: string) => Buffer.from(text);
  assert.equal(started().length, 0, "nothing starts before the first read");
  const first = await reader.read({ kind: "pdf", bytes: bytes("hello"), recognize: false });
  assert.equal(first.status, "read");
  assert.equal(started().length, 1);
  // Idle: it ends by itself.
  await new Promise((resolve) => setTimeout(resolve, 700));
  assert.equal(alive(started()[0]!), false, "the idle reader ended");
  // A crash ends only the reader; the file in hand is reported, and the next read starts a new one.
  assert.deepEqual(await reader.read({ kind: "pdf", bytes: bytes("CRASH"), recognize: false }), { status: "ended-reader", detail: "The index reader stopped while reading the file." });
  assert.equal((await reader.read({ kind: "pdf", bytes: bytes("again"), recognize: false })).status, "read");
  // A hang past the reader's limits ends it.
  const hangStarted = performance.now();
  const hang = await reader.read({ kind: "pdf", bytes: bytes("HANG"), recognize: false });
  assert.equal(hang.status, "ended-reader");
  assert.ok(performance.now() - hangStarted < 3_000);
  // Progress keeps a slow read alive past its inactivity limit; its own answers count.
  assert.equal((await reader.read({ kind: "image", bytes: bytes("SLOW"), recognize: true })).status, "read");
  assert.deepEqual(await reader.read({ kind: "image", bytes: bytes("TOOBIG"), recognize: true }), { status: "too-large", detail: "too many pixels" });
  assert.deepEqual(await reader.read({ kind: "pdf", bytes: bytes("BROKEN"), recognize: false }), { status: "unreadable", detail: "damaged" });
  assert.deepEqual(await reader.read({ kind: "pdf", bytes: bytes("TIMEOUT"), recognize: false }), { status: "retry", detail: "slow" });
  // A stop from outside ends the reader at once.
  const controller = new AbortController();
  const stopped = reader.read({ kind: "pdf", bytes: bytes("HANG"), recognize: false }, controller.signal);
  await new Promise((resolve) => setTimeout(resolve, 100));
  const before = started().at(-1)!;
  const stopAt = performance.now();
  controller.abort();
  await assert.rejects(stopped, { name: "AbortError" });
  assert.ok(performance.now() - stopAt < 200);
  await new Promise((resolve) => setTimeout(resolve, 500));
  assert.equal(alive(before), false, "the stopped reader is gone");
  // Closing ends it too.
  assert.equal((await reader.read({ kind: "pdf", bytes: bytes("last"), recognize: false })).status, "read");
  const last = started().at(-1)!;
  await reader.close();
  await new Promise((resolve) => setTimeout(resolve, 300));
  assert.equal(alive(last), false);
  for (const pid of started()) assert.equal(alive(pid), false, `reader ${pid} outlived the test`);
});

test("a file whose reading ends the reader costs restarts of the reader, never the app, and is given up on after three passes", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = new IndexReader({ entry: fakeReader, recognition: true, exitWaitMs: 300 });
  t.after(() => reader.close());
  await writeFile(join(root, "killer.pdf"), "CRASH this reader");
  await writeFile(join(root, "notes.md"), "ordinary notes about moorings\n");
  await writeFile(join(root, "fine.png"), "a picture the reader reads");
  const pass = async () => {
    const outcome = await syncConnectedFolderIndex(folder, { signal: new AbortController().signal, shouldStop: () => false, resolve: async () => folder, embedder: noEmbedder, reader, extract: {} });
    assert.equal(outcome, "done");
    // The next try is spaced by time; the test moves the clock on by making it due now.
    const store = ConnectedFolderIndexStore.open(root)!;
    const row = store.getFile("killer.pdf")!;
    if (row.retryAfter) store.transaction(() => store.putFile({ ...row, retryAfter: Date.now() - 1 }));
    store.close();
    return row;
  };
  const first = await pass();
  assert.equal(first.status, "pending");
  assert.equal(first.attempts, 1);
  assert.ok(first.retryAfter! > Date.now() - 1_000, "tried again later, not at once");
  assert.equal((await pass()).attempts, 2);
  const given = await pass();
  assert.equal(given.status, "unreadable");
  assert.equal(given.reason, "stopped-the-reader");
  assert.ok(given.retryAfter! > Date.now() + 5 * 60 * 60_000, "tried again on the slow schedule: nothing is final while the bytes are the same");
  // Everything else was read, the picture through the restarted reader.
  const store = ConnectedFolderIndexStore.open(root)!;
  assert.equal(store.getFile("notes.md")?.status, "indexed");
  assert.equal(store.getFile("fine.png")?.status, "indexed");
  store.close();
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, reader, resolve: async () => folder, delays: quiet });
  const coverage = index.status(folder);
  assert.equal(coverage.stoppedTheReader, 1);
  assert.match(indexStatusText(coverage)!.reasons.join("\n"), /1 skipped because reading it stopped the index reader/);
  const line = coverageLine("folder", {
    query: "q", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 },
    coverage: { complete: false, folders: { complete: 0, wordsOnly: 1, partial: 0, notIndexed: 0, failed: 0 }, files: coverage.files!, stoppedTheReader: 1, ranking: "lexical", staleHits: 0, running: false },
  });
  assert.match(line, /1 skipped because reading it stopped the index reader/);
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
// The reader process: fetch, http, https, and sockets throw there.
const { blockNetwork } = await import(${source("../src/local/index/reader-network.ts")});
blockNetwork();
const http = await import("node:http"); const https = await import("node:https"); const net = await import("node:net");
const tries = { fetch: () => fetch("https://example.com"), http: () => http.request("http://127.0.0.1:9"), https: () => https.get("https://example.com"), net: () => net.connect(9, "127.0.0.1"), socket: () => new net.Socket().connect(9, "127.0.0.1") };
results.refused = [];
for (const [name, attempt] of Object.entries(tries)) { try { await attempt(); } catch (error) { if (/never uses the network/.test(error.message)) results.refused.push(name); } }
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
  assert.deepEqual(results.refused, ["fetch", "http", "https", "net", "socket"]);
  // And the real reader recognizes with all of that refused.
  assert.ok(indexReaderEntry().endsWith("reader-process.ts"));
  const reader = new IndexReader({ recognition: true, workers: () => 1 });
  t.after(() => reader.close());
  const picture = textPicture(["Offline recognition works"]);
  const outcome = await reader.read({ kind: "image", bytes: picture.png, recognize: true });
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

test("with recognition turned off, pictures are a kind the index does not read and scanned pages are counted as not read", async (t) => {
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
  assert.deepEqual(status.recognition, { files: 0, pages: 0, withoutText: 0, skipped: 1, waitingFiles: 0, waitingPages: 0, turnedOff: true });
  assert.match(indexStatusText(status)!.reasons.join("\n"), /1 scanned page not read \(text recognition is off\)/);
  assert.equal(recognitionSentence(undefined), null);
  const read = await readFile(join(root, "scan.pdf"));
  assert.ok(read.length > 0);
});
