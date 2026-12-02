import { SearchPreferences } from "../src/local/index/preferences.js";
import { optedInSearch, turnOnFolderSearch } from "./support/search-preferences.js";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, promises as fs } from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { chmod, mkdir, mkdtemp, readFile, rm, stat, symlink, truncate, utimes, writeFile, rename } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { deflateRawSync } from "node:zlib";

import { appendMessage, createConversation } from "../src/local/agent/chat-store.js";
import { executeAmpleFileCliActRequest, parseAmpleFileCliActArgv } from "../src/local/cli/act-commands.js";
import { createAmpleFileCliActRequest } from "../src/local/cli/act-protocol.js";
import { registerLinkedConnectedFolder } from "../src/local/connected-folder.js";
import { recallConnectedFolder } from "../src/local/index/recall.js";
import { setConnectedFolderIgnoreState } from "../src/local/connected-folder-ignore.js";
import { listIndexableFiles, mayAffectConnectedFolderIndex } from "../src/local/index/content-policy.js";
import { noEmbedder, normalizeVector, type ConnectedFolderIndexEmbedder, type EmbedderInput } from "../src/local/index/embedder.js";
import { listZipEntries, readZipMembers } from "../src/local/index/office-archive.js";
import { chunkPlainText, extractIndexableFile, indexExtractionBounds } from "../src/local/index/extract.js";
import { ConnectedFolderIndexService, syncConnectedFolderIndex, type IndexedConnectedFolder } from "../src/local/index/indexer.js";
import { ConnectedFolderIndexStore, connectedFolderIndexDir, connectedFolderIndexFile, connectedFolderIndexSchemaVersion, decodeVector, encodeVector, encodedVectorScore } from "../src/local/index/store.js";
import { startLocalApi } from "../src/local/server.js";
import { openConnectedFolderFileStream } from "../src/local/api/event-streams.js";
import { createAmpleFileAgentRecallToolHost, createRecallToolHost, ampleFileAgentIndexScope, scheduleAmpleFileAgentChatIndex } from "../src/local/api/recall.js";
import type { LocalApiState } from "../src/local/api/state.js";
import { presentAgentRecallResult } from "../src/local/agent/amplefile-agent-recall-tool.js";
import { coverageLine, presentRecallResult } from "../src/local/agent/recall-tool.js";
import type { AmpleFileActFacade } from "../src/local/cli/act-facade.js";
import { ampleFileAgentRoot, ampleFileAgentScopeId, connectedFolderStateDir, configureAmpleFileStateRoot } from "../src/local/state-paths.js";

/**
 * A deterministic stand-in for sentence embeddings: words map to a few
 * shared concepts, so "agreement awaiting signature" lands near "renewal
 * contract still unsigned" without sharing a word with it. Each concept and
 * each other word is a dense pseudo-random direction, as real sentence
 * vectors are dense (the index stores them as 8-bit integers).
 */
function conceptEmbedder(): ConnectedFolderIndexEmbedder & { calls: number } {
  const concepts: Record<string, number> = {
    contract: 0, agreement: 0, renewal: 0, lease: 0,
    unsigned: 1, signature: 1, sign: 1, signed: 1, awaiting: 1, pending: 1,
    banana: 2, bread: 2, bake: 2, oven: 2, recipe: 2, flour: 2,
    invoice: 3, budget: 3, quarterly: 3, payment: 3,
  };
  const dimension = 256;
  const direction = (seed: number) => Array.from({ length: dimension }, (_, index) => {
    const value = Math.sin((seed + 1) * 12.9898 + index * 78.233) * 43758.5453;
    return (value - Math.floor(value)) * 2 - 1;
  });
  const embedder = {
    id: "test-concepts",
    dimension,
    calls: 0,
    available: () => true,
    async embed(inputs: EmbedderInput[]) {
      embedder.calls++;
      return inputs.map(({ text }) => {
        const values = new Array<number>(dimension).fill(0);
        for (const word of text.toLowerCase().match(/[a-z]+/g) ?? []) {
          const concept = concepts[word];
          const basis = direction(concept !== undefined ? concept : 100 + (hash(word) % 10_000));
          const weight = concept !== undefined ? 3 : 0.2;
          basis.forEach((value, index) => { values[index]! += value * weight; });
        }
        const vector = normalizeVector(values);
        return vector ? { vector } : null;
      });
    },
    async close() {},
  };
  return embedder;
}

function hash(value: string): number {
  let result = 7;
  for (const character of value) result = (result * 31 + character.charCodeAt(0)) >>> 0;
  return result;
}

/** A minimal ZIP (deflated members) for Office fixtures. */
function zip(members: Record<string, string>): Buffer {
  const locals: Buffer[] = [];
  const centrals: Buffer[] = [];
  let offset = 0;
  for (const [name, text] of Object.entries(members)) {
    const nameBytes = Buffer.from(name, "utf8");
    const raw = Buffer.from(text, "utf8");
    const data = deflateRawSync(raw);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0); local.writeUInt16LE(20, 4); local.writeUInt16LE(8, 8);
    local.writeUInt32LE(data.length, 18); local.writeUInt32LE(raw.length, 22); local.writeUInt16LE(nameBytes.length, 26);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0); central.writeUInt16LE(20, 4); central.writeUInt16LE(20, 6); central.writeUInt16LE(8, 10);
    central.writeUInt32LE(data.length, 20); central.writeUInt32LE(raw.length, 24); central.writeUInt16LE(nameBytes.length, 28);
    central.writeUInt32LE(offset, 42);
    locals.push(local, nameBytes, data);
    centrals.push(central, nameBytes);
    offset += 30 + nameBytes.length + data.length;
  }
  const centralBytes = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(Object.keys(members).length, 8); end.writeUInt16LE(Object.keys(members).length, 10);
  end.writeUInt32LE(centralBytes.length, 12); end.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, centralBytes, end]);
}

/** A one-font PDF with one line of text per page. */
function pdf(pages: string[]): Buffer {
  const objects: string[] = [];
  const add = (value: string) => { objects.push(value); return objects.length; };
  const catalog = add(""); const pagesObject = add(""); const font = add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
  const kids: number[] = [];
  for (const text of pages) {
    const stream = `BT /F1 12 Tf 72 720 Td (${text}) Tj ET`;
    const content = add(`<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`);
    kids.push(add(`<< /Type /Page /Parent ${pagesObject} 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 ${font} 0 R >> >> /Contents ${content} 0 R >>`));
  }
  objects[catalog - 1] = `<< /Type /Catalog /Pages ${pagesObject} 0 R >>`;
  objects[pagesObject - 1] = `<< /Type /Pages /Kids [${kids.map((kid) => `${kid} 0 R`).join(" ")}] /Count ${kids.length} >>`;
  let out = "%PDF-1.4\n";
  const offsets: number[] = [];
  objects.forEach((object, index) => { offsets.push(out.length); out += `${index + 1} 0 obj\n${object}\nendobj\n`; });
  const xref = out.length;
  out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((value) => `${String(value).padStart(10, "0")} 00000 n \n`).join("")}`;
  out += `trailer\n<< /Size ${objects.length + 1} /Root ${catalog} 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(out, "latin1");
}

async function sandbox(t: { after: (fn: () => Promise<void>) => void }): Promise<{ root: string; state: string; base: string }> {
  const base = await mkdtemp(join(tmpdir(), "amplefile-index-test-"));
  // This hook runs before the test's own (it is added first), so a sync a test
  // left running may still be writing the index: retry while it settles.
  t.after(() => rm(base, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 }));
  const root = join(base, "folder");
  const state = join(base, "state");
  await mkdir(root, { recursive: true });
  configureAmpleFileStateRoot(state);
  return { root, state, base };
}

function service(folder: IndexedConnectedFolder, embedder: ConnectedFolderIndexEmbedder, extra: { isReserved?: () => boolean } = {}): ConnectedFolderIndexService {
  return new ConnectedFolderIndexService({
    preferences: optedInSearch([folder.id]),
    embedder,
    resolve: async (id) => id === folder.id ? folder : null,
    ...(extra.isReserved ? { isReserved: extra.isReserved } : {}),
    delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 },
    extract: { pdf: null },
  });
}

test("opening a folder checks for new files after its native watch failed", async t => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000001", connectedFolderRoot: join(root, "removable") };
  const index = service(folder, noEmbedder);
  try {
    await index.follow([folder]);
    assert.equal(index.status(folder).watchUnavailable, true);
    await mkdir(folder.connectedFolderRoot);
    await writeFile(join(folder.connectedFolderRoot, "first.txt"), "first note");
    await index.sync(folder);
    assert.equal(index.status(folder).scheduled, false);
    await writeFile(join(folder.connectedFolderRoot, "second.txt"), "another note");
    await index.recall(folder, "another note", { refresh: "background" });
    assert.equal(index.status(folder).scheduled, true, "a finished scan cannot stand in for missing file events");
    await index.follow([folder]);
    assert.equal(index.status(folder).watchUnavailable, undefined);
    await index.sync(folder);
    const result = await recallConnectedFolder(folder.connectedFolderRoot, "another note", { exact: true });
    assert.ok(result.hits.some(hit => hit.source === "file" && hit.path === "second.txt" && hit.fresh));
    index.schedule(folder, "shown");
    assert.equal(index.status(folder).scheduled, false, "after recovery a healthy watch can keep the index current");
  } finally {
    await index.close();
  }
});

test("opening a Connected Folder schedules its scan even when the window cannot start a watcher", async t => {
  const { root } = await sandbox(t);
  const folder = await registerLinkedConnectedFolder(root);
  const nativeFs = (await import("node:fs")).default;
  const intercepted = t.mock.method(nativeFs, "watch", () => { throw new Error("File monitoring unavailable"); });
  syncBuiltinESMExports();
  t.after(() => { intercepted.mock.restore(); syncBuiltinESMExports(); });
  const index = service(folder, noEmbedder);
  try {
    await index.follow([folder]);
    await index.sync(folder);
    assert.equal(index.status(folder).scheduled, false);
    const sink = { closed: false, queuedBytes: 0, send: () => true, heartbeat() {}, close() {}, onClose() {} };
    await assert.rejects(openConnectedFolderFileStream({ connectedFolderIndex: index } as LocalApiState, sink, folder.connectedFolderRoot, folder.id), /File monitoring unavailable/);
    assert.equal(index.status(folder).scheduled, true);
  } finally { await index.close(); }
});

test("a root-only fallback keeps nested files discoverable on the next visit", async t => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000002", connectedFolderRoot: root };
  const nativeFs = (await import("node:fs")).default;
  const watch = nativeFs.watch;
  const intercepted = t.mock.method(nativeFs, "watch", (path: string, options: { recursive?: boolean }, listener: () => void) => {
    if (process.platform === "linux" && path === join(root, "nested")) {
      throw Object.assign(new Error("Watch limit reached"), { code: "ENOSPC" });
    }
    if (options.recursive) throw new Error("Recursive monitoring unavailable");
    return watch(path, options, listener);
  });
  syncBuiltinESMExports();
  t.after(() => { intercepted.mock.restore(); syncBuiltinESMExports(); });
  const index = service(folder, noEmbedder);
  try {
    await mkdir(join(root, "nested"));
    await index.follow([folder]);
    assert.equal(index.status(folder).watchUnavailable, true);
    await index.sync(folder);
    await writeFile(join(root, "nested", "later.txt"), "late arrival");
    index.schedule(folder, "shown");
    assert.equal(index.status(folder).scheduled, true);
    await index.sync(folder);
    const result = await recallConnectedFolder(root, "late arrival", { exact: true });
    assert.ok(result.hits.some(hit => hit.source === "file" && hit.path === "nested/later.txt"));
  } finally { await index.close(); }
});

test("the content policy follows Search's and History's rules and reports its bounds", async (t) => {
  const { root } = await sandbox(t);
  await writeFile(join(root, "notes.txt"), "kept\n");
  await mkdir(join(root, ".amplefile"), { recursive: true });
  await writeFile(join(root, ".amplefile", "connected-folder.json"), "{}");
  await mkdir(join(root, ".pi"), { recursive: true });
  await writeFile(join(root, ".pi", "settings.json"), "{}");
  await mkdir(join(root, "node_modules", "pkg"), { recursive: true });
  await writeFile(join(root, "node_modules", "pkg", "index.js"), "x");
  await writeFile(join(root, ".gitignore"), "build/\n");
  await mkdir(join(root, "build"), { recursive: true });
  await writeFile(join(root, "build", "out.txt"), "generated");
  await mkdir(join(root, "cache"), { recursive: true });
  await writeFile(join(root, "cache", "CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55");
  await writeFile(join(root, "cache", "blob.txt"), "cached");
  await writeFile(join(root, "~$report.docx"), "lock");
  await writeFile(join(root, "secret.txt"), "hidden from Files");
  await symlink(join(root, "notes.txt"), join(root, "link.txt"));
  await setConnectedFolderIgnoreState(root, ["secret.txt"], true);

  const walk = await listIndexableFiles(root);
  assert.ok(walk.files.some((file) => file.path === "notes.txt"));
  for (const left of ["node_modules/pkg/index.js", "build/out.txt", "cache/blob.txt", "~$report.docx", "secret.txt", "link.txt", ".pi/settings.json", ".amplefile/connected-folder.json"]) {
    assert.ok(!walk.files.some((file) => file.path === left), `${left} is not indexable`);
  }
  assert.equal(walk.excluded.symbolicLink, 1);
  assert.equal(walk.excluded.lockFile + walk.excluded.hidden >= 3, true, "the lock file and the hidden support folders");
  assert.ok(walk.excluded.ignored >= 1);
  assert.ok(walk.excluded.gitignored >= 1);
  assert.ok(walk.excluded.generated >= 2, "node_modules and the CACHEDIR.TAG cache");
  assert.equal(walk.complete, true);
  assert.equal(walk.stoppedBy, null);

  const bounded = await listIndexableFiles(root, { bounds: { maxFiles: 1 } });
  assert.equal(bounded.files.length, 1);
  assert.equal(bounded.stoppedBy, "files");
  assert.equal(bounded.complete, false);
});

test("text and Markdown are chunked by paragraph with headings, line ranges, and bounds", () => {
  const paragraph = (seed: string, words: number) => Array.from({ length: words }, (_, index) => `${seed}${index}`).join(" ");
  const markdown = [
    "# Plan",
    "",
    paragraph("intro", 120),
    "",
    "## Budget",
    "",
    paragraph("budget", 180),
    "",
    paragraph("more", 180),
    "",
    "```",
    "# not a heading",
    "```",
  ].join("\n");
  const { chunks, truncated } = chunkPlainText(markdown, { markdown: true });
  assert.equal(truncated, false);
  assert.ok(chunks.length >= 2);
  for (const chunk of chunks) {
    assert.ok(chunk.text.split(/\s+/).length <= indexExtractionBounds.maxWords + 60, "a chunk stays near the maximum");
    assert.ok(chunk.location.lines && chunk.location.lines.start <= chunk.location.lines.end);
  }
  const budget = chunks.find((chunk) => chunk.text.includes("budget0"));
  assert.deepEqual(budget?.location.headings, ["Plan", "Budget"]);
  assert.ok(!chunks.some((chunk) => chunk.location.headings?.includes("not a heading")), "a fenced line is not a heading");

  const long = chunkPlainText(Array.from({ length: 300 }, (_, index) => `line ${index} ${paragraph("w", 20)}`).join("\n\n"), { markdown: false });
  assert.equal(long.truncated, false);
  assert.ok(long.chunks[1]!.location.lines!.start <= long.chunks[0]!.location.lines!.end, "consecutive chunks overlap by a short paragraph");
  const huge = chunkPlainText(Array.from({ length: 60_000 }, (_, index) => `line ${index} ${paragraph("w", 20)}`).join("\n\n"), { markdown: false });
  assert.equal(huge.truncated, true);
  assert.equal(huge.chunks.length, indexExtractionBounds.maxChunksPerFile);
});

test("Word, Excel, and PowerPoint text is read from their XML with locations", async (t) => {
  const { root } = await sandbox(t);
  await writeFile(join(root, "memo.docx"), zip({
    "[Content_Types].xml": "<Types/>",
    "word/document.xml": `<w:document><w:body>
      <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Henderson</w:t></w:r></w:p>
      <w:p><w:r><w:t xml:space="preserve">Renewal is &amp; remains </w:t></w:r><w:r><w:t>unsigned.</w:t></w:r></w:p>
    </w:body></w:document>`,
  }));
  await writeFile(join(root, "plan.xlsx"), zip({
    "xl/workbook.xml": `<workbook><sheets><sheet name="Budget" sheetId="1" r:id="rId1"/></sheets></workbook>`,
    "xl/sharedStrings.xml": `<sst><si><t>Quarterly</t></si><si><r><t>travel</t></r></si></sst>`,
    "xl/worksheets/sheet1.xml": `<worksheet><sheetData><row r="3"><c r="A3" t="s"><v>0</v></c><c r="B3" t="s"><v>1</v></c><c r="C3"><v>1200</v></c></row></sheetData></worksheet>`,
  }));
  await writeFile(join(root, "deck.pptx"), zip({
    "ppt/slides/slide2.xml": `<p:sld><a:p><a:r><a:t>Second slide</a:t></a:r></a:p></p:sld>`,
    "ppt/slides/slide1.xml": `<p:sld><a:p><a:r><a:t>Launch timeline</a:t></a:r></a:p></p:sld>`,
  }));
  const extract = async (path: string) => {
    const info = await stat(join(root, path));
    return extractIndexableFile(root, path, { size: info.size, mtimeMs: info.mtimeMs }, { pdf: null });
  };
  const word = await extract("memo.docx");
  assert.equal(word.status, "indexed");
  if (word.status !== "indexed") return;
  assert.equal(word.kind, "docx");
  assert.match(word.chunks[0]!.text, /Renewal is & remains unsigned\./);
  assert.deepEqual(word.chunks[0]!.location.headings, ["Henderson"]);
  assert.ok(word.chunks[0]!.location.paragraphs);

  const sheet = await extract("plan.xlsx");
  assert.equal(sheet.status, "indexed");
  if (sheet.status !== "indexed") return;
  assert.equal(sheet.chunks[0]!.text, "Quarterly | travel | 1200");
  assert.deepEqual(sheet.chunks[0]!.location, { sheet: "Budget", rows: { start: 3, end: 3 } });

  const slides = await extract("deck.pptx");
  assert.equal(slides.status, "indexed");
  if (slides.status !== "indexed") return;
  assert.deepEqual(slides.chunks.map((chunk) => [chunk.location.slide, chunk.text]), [[1, "Launch timeline"], [2, "Second slide"]]);

  await writeFile(join(root, "scan.pdf"), pdf(["text"]));
  assert.equal((await extract("scan.pdf")).status, "unsupported", "PDFs are unsupported without a PDF reader");
  await writeFile(join(root, "photo.png"), Buffer.from([0x89, 0x50, 0x4e, 0x47, 0, 0, 0]));
  assert.equal((await extract("photo.png")).status, "unsupported");
  await writeFile(join(root, "blob.bin"), Buffer.from([1, 2, 0, 3, 4]));
  assert.equal((await extract("blob.bin")).status, "binary");
  await writeFile(join(root, "broken.docx"), "not a zip");
  assert.equal((await extract("broken.docx")).status, "not-read");
});

test("a vector is stored as 8-bit integers with one scale and scores as a cosine", () => {
  const vector = normalizeVector(Array.from({ length: 384 }, (_, index) => Math.sin(index * 1.7) + Math.cos(index * 0.3)))!;
  const encoded = encodeVector(vector);
  assert.equal(encoded.byteLength, 390, "a scale, the dimension, and one byte per dimension: 390 bytes for 384 dimensions");
  const decoded = decodeVector(encoded);
  assert.equal(decoded.length, 384);
  const error = Math.max(...vector.map((value, index) => Math.abs(value - decoded[index]!)));
  assert.ok(error <= Math.max(...vector.map(Math.abs)) / 127 / 2 + 1e-7, "each value is within half a step of the original");
  assert.ok(Math.abs(encodedVectorScore(vector, encoded) - 1) < 1e-3, "a vector scores 1 against itself");
  const other = normalizeVector(Array.from({ length: 384 }, (_, index) => Math.sin(index * 2.9 + 1)))!;
  const exact = vector.reduce((sum, value, index) => sum + value * other[index]!, 0);
  assert.ok(Math.abs(encodedVectorScore(other, encoded) - exact) < 0.01, "scores match float cosines closely");
  assert.equal(encodedVectorScore(other.subarray(0, 100), encoded), 0, "a query of another dimension scores nothing");
  assert.equal(decodeVector(encoded.subarray(0, 100)).length, 0, "a cut row decodes to nothing, never to part of a vector");
  const zero = encodeVector(new Float32Array(384));
  assert.equal(encodedVectorScore(vector, zero), 0, "an all-zero vector stays finite");
});

test("an index of an older schema (the macOS embedder's) is deleted and rebuilt", async (t) => {
  const { root } = await sandbox(t);
  await mkdir(connectedFolderIndexDir(root), { recursive: true });
  const old = new DatabaseSync(connectedFolderIndexFile(root));
  old.exec("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL); INSERT INTO meta VALUES ('lastSyncAt', 'then'); CREATE TABLE vectors (chunk_id INTEGER, embedder TEXT, language TEXT, passages INTEGER, encoded BLOB); PRAGMA user_version = 5");
  old.close();
  assert.equal(connectedFolderIndexSchemaVersion, 16);
  const store = ConnectedFolderIndexStore.open(root)!;
  assert.equal(store.getMeta("lastSyncAt"), null, "nothing of the old index is read");
  assert.equal(store.countVectors("mac-natural-language"), 0);
  store.close();
});

test("a damaged or other-version index is deleted and rebuilt", async (t) => {
  const { root } = await sandbox(t);
  assert.equal(ConnectedFolderIndexStore.open(root, { create: false }), null, "no index is not an index");
  await mkdir(connectedFolderIndexDir(root), { recursive: true });
  await writeFile(connectedFolderIndexFile(root), "this is not a database");
  const rebuilt = ConnectedFolderIndexStore.open(root);
  assert.ok(rebuilt);
  rebuilt.setMeta("probe", "1");
  rebuilt.close();
  const damaged = await readFile(connectedFolderIndexFile(root));
  damaged[100] = 0; // Invalid page type in the schema b-tree, with the SQLite header intact.
  await writeFile(connectedFolderIndexFile(root), damaged);
  const recovered = ConnectedFolderIndexStore.open(root)!;
  assert.equal(recovered.getMeta("probe"), null);
  recovered.setMeta("probe", "1");
  recovered.close();
  const raw = new DatabaseSync(connectedFolderIndexFile(root));
  raw.exec("PRAGMA user_version = 99");
  raw.close();
  const fresh = ConnectedFolderIndexStore.open(root)!;
  assert.equal(fresh.getMeta("probe"), null, "a newer schema is not read");
  fresh.close();
});

async function indexSnapshot(root: string) {
  const path = connectedFolderIndexFile(root);
  const { ino } = await stat(path);
  const db = new DatabaseSync(path, { readOnly: true });
  try {
    const tables = db.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name").all();
    const rows = tables.map(({ name }) => [name, db.prepare(`SELECT * FROM "${name}"`).all()]);
    return { ino, version: db.prepare("PRAGMA user_version").get()!.user_version, rows };
  } finally { db.close(); }
}

test("status and recall leave absent, healthy and old-schema indexes untouched", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "lab", connectedFolderRoot: root };
  const embedder = conceptEmbedder();
  const index = service(folder, embedder);
  t.after(() => index.close());
  assert.equal(index.status(folder).files, null);
  assert.deepEqual((await recallConnectedFolder(root, "renewal")).hits, []);
  assert.equal(existsSync(connectedFolderIndexDir(root)), false);
  await writeFile(join(root, "lease.md"), "The renewal contract is still unsigned.");
  await index.sync(folder);
  const path = connectedFolderIndexFile(root);
  const db = new DatabaseSync(path);
  db.exec("DELETE FROM meta WHERE key = 'vectorsToken'");
  db.close();
  const healthy = await indexSnapshot(root);
  assert.equal(index.status(folder).files?.indexed, 1);
  assert.equal((await recallConnectedFolder(root, "renewal", { embedder })).coverage.ranking, "hybrid");
  assert.deepEqual(await indexSnapshot(root), healthy, "even a cold vector-cache load writes nothing");

  const legacy = new DatabaseSync(path);
  assert.equal(legacy.prepare("PRAGMA journal_mode").get()?.journal_mode, "wal");
  legacy.exec("BEGIN IMMEDIATE; UPDATE files SET status = 'pending'");
  assert.equal(index.status(folder).files?.indexed, 1, "a reader sees committed rows while a pass writes");
  assert.equal((await recallConnectedFolder(root, "renewal")).hits.length, 1);
  legacy.exec("ROLLBACK; ALTER TABLE files DROP COLUMN identity; PRAGMA user_version = 10");
  legacy.close();
  const old = await indexSnapshot(root);
  assert.equal(index.status(folder).files, null);
  const unknown = await recallConnectedFolder(root, "renewal");
  assert.equal(unknown.coverage.state, "not-indexed");
  assert.equal(unknown.coverage.indexUnreadable, true);
  assert.deepEqual(unknown.hits, []);
  assert.deepEqual(await indexSnapshot(root), old, "same inode, schema version and rows");
  // A ranked request is an ordinary trigger: its pass migrates the index in place, and the answer follows.
  const migrated = await index.recall(folder, "renewal");
  assert.equal(migrated.hits.length, 1);
  assert.equal(migrated.coverage.indexUnreadable, undefined);
  assert.equal((await stat(path)).ino, old.ino);
  assert.equal(index.status(folder).files?.indexed, 1);
});

test("an exclusive lock returns unknown coverage promptly and leaves the index untouched", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await writeFile(join(root, "budget.txt"), "Budget for May.");
  await index.sync(folder);
  const before = await indexSnapshot(root);
  const db = new DatabaseSync(connectedFolderIndexFile(root));
  try {
    db.exec("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE");
    const warnings = t.mock.method(console, "warn", () => {});
    const start = performance.now();
    const status = index.status(folder);
    // The request's own pass cannot open the locked file either: it gives up promptly and changes nothing.
    const result = await index.recall(folder, "budget");
    warnings.mock.restore();
    const elapsed = performance.now() - start;
    t.diagnostic(`locked status and ranked request together: ${elapsed.toFixed(1)} ms`);
    assert.ok(elapsed < 400);
    assert.deepEqual([status.files, status.running, status.scheduled], [null, false, false]);
    assert.deepEqual([result.hits, result.coverage.state, result.coverage.files], [[], "not-indexed", null]);
  } finally { db.close(); }
  assert.deepEqual(await indexSnapshot(root), before);
  assert.equal(index.status(folder).files?.indexed, 1);
});

test("a missing full-text table gives unknown coverage until a writer rebuilds it", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await writeFile(join(root, "budget.txt"), "Budget for May.");
  await index.sync(folder);
  const db = new DatabaseSync(connectedFolderIndexFile(root));
  db.exec("DROP TABLE chunk_text");
  db.close();
  const damaged = await indexSnapshot(root);
  assert.equal(index.status(folder).files, null);
  const result = await index.recall(folder, "budget", { refresh: "background" });
  // The read answers unknown and changes nothing; the request has asked the writer for a pass.
  assert.deepEqual([result.hits, result.coverage.state, index.status(folder).scheduled], [[], "not-indexed", true]);
  assert.equal(result.coverage.indexUnreadable, true);
  assert.deepEqual((await recallConnectedFolder(root, "", { similarTo: "budget.txt" })).hits, []);
  assert.deepEqual(await indexSnapshot(root), damaged);
  const warnings = t.mock.method(console, "warn", () => {});
  await index.sync(folder);
  assert.ok(warnings.mock.calls.some(call => String(call.arguments[0]).includes("Missing index table: chunk_text.")));
  assert.equal((await recallConnectedFolder(root, "budget")).hits.length, 1);
});

test("a not-downloaded row is read when its bytes arrive with unchanged size and mtime", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  const path = "lease.md";
  await writeFile(join(root, path), "The renewal contract is still unsigned.");
  const { size, mtimeMs } = await stat(join(root, path));
  const store = ConnectedFolderIndexStore.open(root)!;
  store.putFile({ path, size, mtimeMs, sha256: null, status: "not-downloaded", indexedAt: null });
  store.close();
  await index.sync(folder);
  const files = index.status(folder).files;
  assert.deepEqual([files?.indexed, files?.["not-downloaded"]], [1, 0]);
  assert.equal((await recallConnectedFolder(root, "renewal")).hits.length, 1);
});

test("identical code and Markdown keep separate content and existing vectors migrate in place", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "lab", connectedFolderRoot: root };
  const embedder = conceptEmbedder();
  const index = service(folder, embedder);
  t.after(() => index.close());
  const bytes = "# Renewal\n\nThe renewal contract is still unsigned.";
  await writeFile(join(root, "a.js"), bytes);
  await writeFile(join(root, "other.md"), "A banana bread recipe.");
  await index.sync(folder);
  const path = connectedFolderIndexFile(root);
  const inode = (await stat(path)).ino;
  const db = new DatabaseSync(path);
  t.after(() => db.close());
  // Version 10 used the bare digest for every kind, including the misclassified alias.
  for (const table of ["files", "contents", "chunks"]) db.exec(`UPDATE ${table} SET sha256 = substr(sha256, 1, 64)`);
  const digest = db.prepare("SELECT sha256 FROM files WHERE path = 'a.js'").get()!.sha256;
  await writeFile(join(root, "b.md"), bytes);
  const { size, mtimeMs } = await stat(join(root, "b.md"));
  db.prepare("INSERT INTO files(path,size,mtime_ms,sha256,status) VALUES ('b.md',?,?,?,'indexed')").run(size, mtimeMs, digest!);
  db.exec("ALTER TABLE files DROP COLUMN identity; PRAGMA user_version = 10");
  const healthy = () => db.prepare(`SELECT c.id, v.encoded FROM chunks c LEFT JOIN vectors v ON v.chunk_id = c.id
    WHERE c.sha256 IN (SELECT sha256 FROM files WHERE path IN ('a.js','other.md')) ORDER BY c.id`).all();
  const preserved = healthy();
  assert.ok(preserved.some(row => row.encoded));
  const calls = t.mock.method(embedder, "embed");
  await index.sync(folder);
  assert.deepEqual(healthy(), preserved);
  assert.equal((await stat(path)).ino, inode);
  assert.ok(calls.mock.calls.length);
  assert.ok(calls.mock.calls.flatMap(call => call.arguments[0]).every(input => input.text.includes("renewal")));
  await writeFile(join(root, "copy.md"), bytes);
  await index.sync(folder);
  const hits = (await recallConnectedFolder(root, "renewal")).hits.filter(hit => hit.source === "file");
  assert.deepEqual(hits.map(hit => hit.path).sort(), ["a.js", "b.md"]);
  const markdown = hits.find(hit => hit.path === "b.md")!;
  assert.deepEqual(markdown.duplicates, ["copy.md"]);
  assert.deepEqual(markdown.location.headings, ["Renewal"]);
  assert.ok(!hits.find(hit => hit.path === "a.js")!.location.headings);
  assert.deepEqual(hits.map(hit => hit.sha256), [digest, digest]);
  const prose = await recallConnectedFolder(root, "agreement awaiting signature", { embedder });
  assert.ok(prose.hits.some(hit => hit.source === "file" && hit.path === "b.md" && hit.reasons.includes("semantic")));
});

test("ranked search fuses lexical and semantic matches, keys content by hash, and checks freshness", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000001", connectedFolderRoot: root };
  await writeFile(join(root, "henderson.md"), "# Henderson\n\nThe renewal contract is still unsigned.\n");
  await writeFile(join(root, "baking.txt"), "Banana bread recipe: bake in the oven with flour.\n");
  await mkdir(join(root, "copies"), { recursive: true });
  await writeFile(join(root, "copies", "henderson-copy.md"), "# Henderson\n\nThe renewal contract is still unsigned.\n");
  const embedder = conceptEmbedder();
  const index = service(folder, embedder);
  t.after(() => index.close());

  const before = index.status(folder);
  assert.equal(before.state, "not-indexed");
  assert.equal(before.files, null, "unknown is never reported as zero");

  await index.sync(folder);
  const status = index.status(folder);
  assert.equal(status.files?.indexed, 3);
  assert.equal(status.files?.pending, 0);
  assert.equal(status.complete, true);
  assert.equal(status.embedder, "test-concepts");

  const semantic = await index.recall(folder, "agreement awaiting signature");
  assert.equal(semantic.coverage.ranking, "hybrid");
  const top = semantic.hits[0]!;
  assert.equal(top.source, "file");
  assert.ok(top.source === "file" && top.path.endsWith("henderson.md") || top.source === "file" && top.path.endsWith("henderson-copy.md"));
  assert.deepEqual(top.reasons, ["semantic"]);
  assert.ok(top.source === "file" && top.duplicates?.length === 1, "identical bytes are one hit with their other path");
  assert.equal(top.fresh, true);
  assert.equal(top.sha256.length, 64);
  assert.ok(top.indexedAt);
  assert.deepEqual(top.location, { lines: { start: 1, end: 3 }, headings: ["Henderson"] });
  assert.match(top.excerpt, /renewal contract/);

  const lexical = await index.recall(folder, "banana");
  assert.equal(lexical.hits[0]?.source === "file" && lexical.hits[0].path, "baking.txt");
  assert.ok(lexical.hits[0]!.reasons.includes("lexical"));

  const narrowed = await index.recall(folder, "renewal", { path: "copies" });
  assert.deepEqual(narrowed.hits.map((hit) => hit.source === "file" ? hit.path : null), ["copies/henderson-copy.md"]);

  // A rename costs no extraction: the content is already known by its hash.
  const chunksBefore = ConnectedFolderIndexStore.open(root)!;
  const chunkCount = chunksBefore.countChunks();
  chunksBefore.close();
  const callsBefore = embedder.calls;
  await rename(join(root, "baking.txt"), join(root, "banana-bread.txt"));
  await index.sync(folder);
  const afterRename = ConnectedFolderIndexStore.open(root)!;
  assert.equal(afterRename.countChunks(), chunkCount);
  assert.equal(afterRename.getFile("baking.txt"), null);
  assert.equal(afterRename.getFile("banana-bread.txt")?.status, "indexed");
  afterRename.close();
  assert.equal(embedder.calls, callsBefore, "nothing new to embed after a rename");

  // A file changed after indexing is flagged, never returned as current.
  await writeFile(join(root, "banana-bread.txt"), "Banana bread recipe: now with walnuts and more flour.\n");
  await utimes(join(root, "banana-bread.txt"), new Date(), new Date(Date.now() + 5_000));
  const stale = await recallWithoutSync(index, folder, "banana");
  assert.equal(stale.hits[0]?.fresh, false);
  assert.equal(stale.coverage.staleHits, 1);
  await index.sync(folder);
  const refreshed = await index.recall(folder, "walnuts", { waitMs: 0 });
  assert.equal(refreshed.hits[0]?.fresh, true);

  // A deleted file leaves the index.
  await rm(join(root, "copies"), { recursive: true });
  await index.sync(folder);
  const afterDelete = await index.recall(folder, "renewal", { waitMs: 0 });
  assert.equal(afterDelete.hits.length, 1);
  assert.ok(!(afterDelete.hits[0]!.source === "file" && afterDelete.hits[0]!.duplicates));

  // Related: neighbours of a file, never the file itself.
  await writeFile(join(root, "lease.txt"), "The lease agreement is pending a signature.\n");
  await index.sync(folder);
  const related = await index.recall(folder, "", { similarTo: "henderson.md", waitMs: 0 });
  assert.equal(related.hits[0]?.source === "file" && related.hits[0].path, "lease.txt");
  assert.ok(!related.hits.some((hit) => hit.source === "file" && hit.path === "henderson.md"));
});

async function recallWithoutSync(index: ConnectedFolderIndexService, folder: IndexedConnectedFolder, query: string) {
  const { recallConnectedFolder } = await import("../src/local/index/recall.js");
  return recallConnectedFolder(folder.connectedFolderRoot, query, { embedder: index.embedder });
}

test("without an embedder search ranks by words and says so", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000002", connectedFolderRoot: root };
  await writeFile(join(root, "a.txt"), "The quarterly budget is due Friday.\n");
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  const result = await index.recall(folder, "budget", { waitMs: 10_000 });
  assert.equal(result.hits.length, 1);
  assert.deepEqual(result.hits[0]!.reasons, ["lexical"]);
  assert.equal(result.coverage.ranking, "lexical");
  assert.equal(result.coverage.embedder, "none");
  assert.equal(result.coverage.lexicalOnlyReason, "embedder-unavailable");
  // Every file is in the index for words, and nothing is ranked by meaning: the state says both.
  assert.equal(result.coverage.state, "words-only");
  assert.equal(result.coverage.complete, false);
  assert.equal(result.coverage.wordsComplete, true);
  assert.equal(result.coverage.vectors, "none");
  const nothing = await index.recall(folder, "agreement", { waitMs: 0 });
  assert.equal(nothing.hits.length, 0);
});

test("code is indexed by words only, and status coverage agrees with what a query does", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000005", connectedFolderRoot: root };
  await writeFile(join(root, "notes.md"), "# Lease\n\nThe lease agreement is pending a signature.\n");
  await writeFile(join(root, "lease.ts"), "// The contract signature is checked here.\nexport const contract = { signature: null };\n");
  await writeFile(join(root, "README"), "The renewal contract is unsigned.\n");
  await writeFile(join(root, ".editorconfig"), "root = true\n");
  const index = service(folder, conceptEmbedder());
  t.after(() => index.close());
  const empty = index.status(folder);
  assert.equal(empty.ranking, "lexical");
  assert.equal(empty.lexicalOnlyReason, "not-embedded-yet");
  await index.sync(folder);
  const status = index.status(folder);
  assert.deepEqual(status.chunks, { total: 4, embedded: 2, embeddable: 2, withVector: 2, withoutVector: 0 }, "only prose chunks are embedded");
  assert.equal(status.complete, true, "code waiting for no embedding is still complete");
  assert.equal(status.ranking, "hybrid", "status says what a query would do once vectors exist");
  assert.equal(status.lexicalOnlyReason, undefined);
  const result = await index.recall(folder, "contract signature", { waitMs: 0 });
  assert.equal(result.coverage.ranking, status.ranking);
  const code = result.hits.find((hit) => hit.source === "file" && hit.path === "lease.ts");
  assert.ok(code, "code is found by its words");
  assert.deepEqual(code.reasons, ["lexical"]);
  assert.ok(result.hits.some((hit) => hit.source === "file" && hit.path === "notes.md" && hit.reasons.includes("semantic")));
});

test("a code-only folder reports words-only coverage with no passages waiting for meaning", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, conceptEmbedder());
  t.after(() => index.close());
  await writeFile(join(root, "budget.js"), "export const budget = 5;");
  await index.sync(folder);
  for (const coverage of [index.status(folder), (await recallWithoutSync(index, folder, "budget")).coverage]) {
    assert.equal(coverage.chunks?.embeddable, 0);
    assert.deepEqual([coverage.state, coverage.vectors, coverage.ranking, coverage.lexicalOnlyReason],
      ["words-only", "none", "lexical", "no-usable-vectors"]);
  }
});

test("Chat messages are indexed with their conversation, message, and role", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000003", connectedFolderRoot: root };
  const conversation = await createConversation(root, "Vendor follow-up");
  await appendMessage(root, conversation.id, { id: "m-user", role: "user", content: "Remind me which vendor sent the invoice.", createdAt: new Date().toISOString() });
  await appendMessage(root, conversation.id, { id: "m-assistant", role: "assistant", content: "Acme sent the invoice on Tuesday.", createdAt: new Date().toISOString() });
  const index = service(folder, conceptEmbedder());
  t.after(() => index.close());
  await index.sync(folder);
  const result = await index.recall(folder, "Acme invoice", { kinds: ["chats"], waitMs: 0 });
  const hit = result.hits.find((item) => item.source === "chat" && item.messageId === "m-assistant");
  assert.ok(hit && hit.source === "chat");
  assert.equal(hit.conversationId, conversation.id);
  assert.equal(hit.role, "assistant");
  assert.equal(hit.title, "Vendor follow-up");
  assert.equal(hit.fresh, true);
  assert.equal(result.coverage.chatMessages, 2);
  const filesOnly = await index.recall(folder, "Acme invoice", { kinds: ["files"], waitMs: 0 });
  assert.equal(filesOnly.hits.length, 0);
});

test("the indexer stops for a reservation, never reads a cloud placeholder, and resumes", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000004", connectedFolderRoot: root };
  for (let index = 0; index < 6; index++) await writeFile(join(root, `note-${index}.txt`), `Note ${index} about the quarterly budget.\n`);
  if (process.platform === "darwin") {
    // A sparse file reports no blocks, as a cloud placeholder does.
    await writeFile(join(root, "cloud.txt"), "");
    await truncate(join(root, "cloud.txt"), 64 * 1024);
  }
  let checks = 0;
  let reserved = true;
  const index = service(folder, conceptEmbedder(), { isReserved: () => reserved && ++checks > 5 });
  t.after(() => index.close());
  await index.sync(folder);
  const stopped = index.status(folder);
  assert.equal(stopped.stoppedFor, "reserved");
  assert.equal(stopped.complete, false);
  assert.ok((stopped.files?.pending ?? 0) > 0, "work left is reported as pending");
  reserved = false;
  await index.sync(folder);
  const resumed = index.status(folder);
  assert.equal(resumed.stoppedFor, undefined);
  assert.equal(resumed.files?.pending, 0);
  if (process.platform === "darwin") {
    // A sparse file has no blocks either, but no dataless flag: it is read, not taken for a placeholder.
    assert.equal(resumed.files?.["not-downloaded"], 0);
    assert.equal(resumed.files?.indexed, 6);
    assert.equal(resumed.files?.binary, 1, "the sparse file is all zero bytes");
  } else {
    assert.equal(resumed.files?.indexed, 6);
  }
  await index.forget(folder);
  assert.equal(existsSync(connectedFolderIndexDir(root)), false, "forgetting a folder deletes its index");
});

test("ranked search through the act lane, the index route, and the CLI flag", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-index-api-test-"));
  const api = await startLocalApi({
    port: 0,
    stateBase: join(base, "state"),
    connectedFolderBase: join(base, "content"),
    loadEnv: false,
    connectedFolderIndex: { embedder: conceptEmbedder(), extract: { pdf: null }, delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 } },
  });
  t.after(async () => { await api.close(); await rm(base, { recursive: true, force: true }); });
  const root = join(base, "Clients");
  await mkdir(join(root, "nested"), { recursive: true });
  await writeFile(join(root, "henderson.md"), "# Henderson\n\nThe renewal contract is still unsigned.\n");
  await writeFile(join(root, "nested", "inside.md"), "The nested renewal contract belongs to the nested folder.\n");
  const facade = api.actFacade;
  const { connectedFolder } = await facade.registerConnectedFolder({ connectedFolderRoot: root });
  await turnOnFolderSearch(api.origin, connectedFolder.id);
  await facade.registerConnectedFolder({ connectedFolderRoot: join(root, "nested") });

  const plain = await facade.search({ connectedFolder: connectedFolder.id, query: "renewal" });
  assert.equal("ranked" in plain, false, "without --ranked the result is unchanged");

  const result = await facade.search({ connectedFolder: connectedFolder.id, query: "agreement awaiting signature", ranked: true });
  assert.ok(Array.isArray(result.files), "the live search fields are still there");
  const ranked = result.ranked!;
  assert.equal(ranked.hits.length, 1, "a nested Connected Folder keeps its own index");
  const hit = ranked.hits[0]!;
  assert.equal(hit.source === "file" && hit.path, "henderson.md");
  assert.deepEqual(hit.location, { lines: { start: 1, end: 3 }, headings: ["Henderson"] });
  assert.match(hit.excerpt, /still unsigned/);
  assert.equal(hit.fresh, true);
  assert.equal(ranked.coverage.ranking, "hybrid");
  assert.equal(ranked.coverage.files?.indexed, 1);
  assert.ok(ranked.coverage.walk && ranked.coverage.walk.excluded.nested >= 1);

  const statusResponse = await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/index`);
  assert.equal(statusResponse.status, 200);
  const { index: status } = await statusResponse.json() as { index: { connectedFolderId: string; files: { indexed: number }; embedder: string; lastSyncAt: string | null; running: boolean } };
  assert.equal(status.connectedFolderId, connectedFolder.id);
  assert.equal(status.files.indexed, 1);
  assert.equal(status.embedder, "test-concepts");
  assert.ok(status.lastSyncAt);
  assert.equal(typeof status.running, "boolean");

  const route = await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/search?q=renewal&ranked=1&rankedLimit=5`);
  const routeBody = await route.json() as { files: unknown[]; ranked: { hits: Array<{ path?: string }> } };
  assert.ok(Array.isArray(routeBody.files));
  assert.equal(routeBody.ranked.hits[0]?.path, "henderson.md");
  const related = await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/search?similarTo=henderson.md`);
  assert.equal(related.status, 200);
  assert.ok("ranked" in (await related.json() as object));
  assert.equal((await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/search?q=x&ranked=yes`)).status, 400);

  const parsed = parseAmpleFileCliActArgv(["search", "--connected-folder", connectedFolder.id, "--query", "renewal", "--ranked", "--json"]);
  assert.equal(parsed.ranked, true);
  assert.throws(() => parseAmpleFileCliActArgv(["files", "list", "--connected-folder", connectedFolder.id, "--ranked"]), /--ranked|cannot be used|Unknown/);
  const token = "act-token-for-index-tests-0123456789";
  const receipts = {
    append: () => Promise.resolve(true),
    hasAccepted: () => Promise.resolve(false),
    lookup: () => Promise.resolve({ accepted: null, settled: null, rejected: null, journalSince: null }),
  };
  const human = await executeAmpleFileCliActRequest(
    createAmpleFileCliActRequest({ id: "33333333-3333-4333-8333-333333333333", argv: ["search", "--connected-folder", connectedFolder.id, "--query", "agreement awaiting signature", "--ranked"], cwd: base, actToken: token }),
    { version: "0.0.0", getActFacade: () => ({ facade, token }), receipts },
  );
  assert.equal(human.exitCode, 0, human.stderr);
  assert.match(human.stdout, /^No exact matches for "agreement awaiting signature" in .*; ranked matches follow:\nBest matches \(1\):\n- henderson\.md:1 — /);

  // Unregistering a Connected Folder deletes its index.
  assert.equal(existsSync(connectedFolderIndexDir(root)), true);
  await facade.connectedFoldersUnregister({ connectedFolder: connectedFolder.id });
  assert.equal(existsSync(connectedFolderIndexDir(root)), false);
});

/** A ZIP whose entries may share one local header, as a hostile archive does. */
function rawZip(entries: Array<{ name: string; data: Buffer; size: number; method?: number; shareWith?: number }>): Buffer {
  const locals: Buffer[] = []; const offsets: number[] = []; let at = 0;
  entries.forEach((entry, index) => {
    if (entry.shareWith !== undefined) { offsets[index] = offsets[entry.shareWith]!; return; }
    const name = Buffer.from(entry.name); const header = Buffer.alloc(30);
    header.writeUInt32LE(0x04034b50, 0); header.writeUInt16LE(entry.method ?? 8, 8); header.writeUInt32LE(entry.data.length, 18); header.writeUInt32LE(entry.size, 22); header.writeUInt16LE(name.length, 26);
    offsets[index] = at; locals.push(header, name, entry.data); at += 30 + name.length + entry.data.length;
  });
  const central: Buffer[] = []; let centralSize = 0;
  entries.forEach((entry, index) => {
    const name = Buffer.from(entry.name); const header = Buffer.alloc(46);
    header.writeUInt32LE(0x02014b50, 0); header.writeUInt16LE(entry.method ?? 8, 10); header.writeUInt32LE(entry.data.length, 20); header.writeUInt32LE(entry.size, 24); header.writeUInt16LE(name.length, 28); header.writeUInt32LE(offsets[index]!, 42);
    central.push(header, name); centralSize += 46 + name.length;
  });
  const end = Buffer.alloc(22); end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(entries.length, 8); end.writeUInt16LE(entries.length, 10); end.writeUInt32LE(centralSize, 12); end.writeUInt32LE(at, 16);
  return Buffer.concat([...locals, ...central, end]);
}

test("malformed Office XML is contained in the disposable reader", async (t) => {
  const { root } = await sandbox(t);
  // An opening tag that is never closed, repeated: a backtracking scan is quadratic in it.
  for (const [name, xml] of [
    ["unclosed-paragraphs.docx", "<w:p>".repeat((2 * 1024 * 1024) / 5)],
    ["unclosed-runs.docx", "<w:p><w:t a=".repeat(2 * 1024 * 1024 / 12)],
    ["closed-paragraphs.docx", "<w:document>" + "<w:p><w:r><w:t>hello world</w:t></w:r></w:p>".repeat(50_000) + "</w:document>"],
  ] as const) {
    const raw = Buffer.from(xml);
    await writeFile(join(root, name), rawZip([{ name: "word/document.xml", data: deflateRawSync(raw), size: raw.length }]));
    const info = await stat(join(root, name));
    const started = performance.now();
    const result = await extractIndexableFile(root, name, { size: info.size, mtimeMs: info.mtimeMs });
    const elapsed = performance.now() - started;
    assert.equal(result.status, name === "closed-paragraphs.docx" ? "indexed" : "not-read", name);
    assert.ok(elapsed < 5_000, `${name} took ${Math.round(elapsed)} ms`);
  }
  const unclosedSheet = Buffer.from(`<worksheet><sheetData>${"<row r=\"1\"><c t=\"s\">".repeat(100_000)}`);
  await writeFile(join(root, "rows.xlsx"), rawZip([{ name: "xl/worksheets/sheet1.xml", data: deflateRawSync(unclosedSheet), size: unclosedSheet.length }]));
  const sheetInfo = await stat(join(root, "rows.xlsx"));
  const started = performance.now();
  assert.equal((await extractIndexableFile(root, "rows.xlsx", { size: sheetInfo.size, mtimeMs: sheetInfo.mtimeMs })).status, "not-read");
  assert.ok(performance.now() - started < 5_000);
});

test("the ZIP reader bounds members, totals, counts, and shared headers", async () => {
  const big = Buffer.alloc(indexExtractionBounds.maxArchiveMemberBytes - 1, 0x20);
  const deflated = deflateRawSync(big);
  // Many central entries pointing at one small local stream claim many large members: refused.
  const shared = rawZip(Array.from({ length: 40 }, (_, index) => ({ name: `ppt/slides/slide${index + 1}.xml`, data: deflated, size: big.length, ...(index ? { shareWith: 0 } : {}) })));
  assert.ok(shared.length < 64 * 1024);
  assert.equal(listZipEntries(shared, () => true), null);
  assert.equal(await readZipMembers(shared, () => true), null);
  // Distinct members within the member bound still stop at the archive's total budget.
  const many = rawZip(Array.from({ length: 6 }, (_, index) => ({ name: `ppt/slides/slide${index + 1}.xml`, data: deflated, size: big.length })));
  const members = await readZipMembers(many, () => true);
  const total = [...members!.values()].reduce((sum, value) => sum + value.length, 0);
  assert.ok(total <= indexExtractionBounds.maxArchiveTotalBytes, `inflated ${total} bytes`);
  assert.ok(members!.size < 6);
  // A stored member past the member bound is left out, whatever its central entry says.
  const stored = rawZip([{ name: "word/document.xml", data: Buffer.alloc(indexExtractionBounds.maxArchiveMemberBytes + 1, 0x20), size: 10, method: 0 }]);
  const storedList = listZipEntries(stored, () => true);
  assert.deepEqual(storedList, { entries: [], truncated: true });
  // Past the count bound, members are left out and the archive is marked truncated.
  const tiny = deflateRawSync(Buffer.from("<p:sld/>"));
  const crowded = rawZip(Array.from({ length: indexExtractionBounds.maxArchiveMembers + 5 }, (_, index) => ({ name: `ppt/slides/slide${index + 1}.xml`, data: tiny, size: 8 })));
  const crowdedList = listZipEntries(crowded, () => true)!;
  assert.equal(crowdedList.entries.length, indexExtractionBounds.maxArchiveMembers);
  assert.equal(crowdedList.truncated, true);
});

test("a spreadsheet's sheet names come from its relationships", async (t) => {
  const { root } = await sandbox(t);
  const member = (text: string) => ({ data: deflateRawSync(Buffer.from(text)), size: Buffer.byteLength(text) });
  await writeFile(join(root, "book.xlsx"), rawZip([
    { name: "xl/workbook.xml", ...member(`<workbook><sheets><sheet name="Summary" sheetId="1" r:id="rId7"/><sheet name="Raw" sheetId="2" r:id="rId3"/></sheets></workbook>`) },
    { name: "xl/_rels/workbook.xml.rels", ...member(`<Relationships><Relationship Id="rId3" Target="worksheets/sheet1.xml"/><Relationship Id="rId7" Target="/xl/worksheets/sheet2.xml"/></Relationships>`) },
    { name: "xl/worksheets/sheet1.xml", ...member(`<worksheet><sheetData><row r="1"><c t="inlineStr"><is><t>raw row</t></is></c></row></sheetData></worksheet>`) },
    { name: "xl/worksheets/sheet2.xml", ...member(`<worksheet><sheetData><row r="2"><c t="inlineStr"><is><t>summary row</t></is></c></row></sheetData></worksheet>`) },
  ]));
  const info = await stat(join(root, "book.xlsx"));
  const result = await extractIndexableFile(root, "book.xlsx", { size: info.size, mtimeMs: info.mtimeMs });
  assert.equal(result.status, "indexed");
  if (result.status !== "indexed") return;
  assert.deepEqual(result.chunks.map((chunk) => [chunk.location.sheet, chunk.text]), [["Summary", "summary row"], ["Raw", "raw row"]]);
});

test("Office XML namespace aliases retain the right sheet, rows, shared strings and inline cells", async t => {
  const { root } = await sandbox(t);
  const spreadsheet = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
  const bytes = zip({
    "xl/workbook.xml": `<x:workbook xmlns:x="${spreadsheet}" xmlns:link="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><x:sheets><x:sheet name="Totals" link:id="target"/></x:sheets></x:workbook>`,
    "xl/_rels/workbook.xml.rels": '<p:Relationships xmlns:p="http://schemas.openxmlformats.org/package/2006/relationships"><p:Relationship Id="target" Target="/xl/worksheets/sheet2.xml"/></p:Relationships>',
    "xl/sharedStrings.xml": `<s:sst xmlns:s="${spreadsheet}"><s:si><s:t>Measured</s:t></s:si></s:sst>`,
    "xl/worksheets/sheet1.xml": "<worksheet/>",
    "xl/worksheets/sheet2.xml": `<x:worksheet xmlns:x="${spreadsheet}" xmlns:other="urn:other"><x:row r="7"><x:c t="s"><x:v>0</x:v></x:c><x:c t="inlineStr"><x:is><x:t>value</x:t></x:is></x:c><x:c><x:v>19</x:v></x:c><other:c><other:v>ignore this</other:v></other:c></x:row></x:worksheet>`,
  });
  const path = join(root, "alias.xlsx");
  await writeFile(path, bytes);
  const read = await extractIndexableFile(root, "alias.xlsx", await stat(path));
  assert.ok(read.status === "indexed");
  assert.deepEqual(read.chunks, [{ ordinal: 0, text: "Measured | value | 19", location: { sheet: "Totals", rows: { start: 7, end: 7 } } }]);
});

test("a long Unicode token and dense Markdown links keep their tails, line locations and character bounds", () => {
  const limit = indexExtractionBounds.maxChunkCharacters;
  const token = "z".repeat(limit - 1) + "🍎ending";
  const text = [token, "", ...Array.from({ length: 240 }, (_, i) => `[entry${i}](${"a".repeat(110)}-link${i})`)].join("\n");
  const { chunks, truncated } = chunkPlainText(text, { markdown: true });
  assert.equal(truncated, false);
  assert.ok(chunks.every(c => c.text.length <= limit && c.text.isWellFormed()));
  assert.equal(chunks[0]!.text + chunks[1]!.text.split("\n")[0], token);
  for (let i = 0; i < 240; i++) {
    assert.ok(chunks.some(c => c.text.includes(`-link${i})`) && c.location.lines!.start <= i + 3 && c.location.lines!.end >= i + 3));
  }
});

test("only printable UTF-8 logs can tolerate isolated null separators", async t => {
  const { root } = await sandbox(t);
  const text = Buffer.from("2026-01-05 job started, waiting for the first record.\0\nThe second record arrived.\n");
  for (const [name, data, readable] of [
    ["console.LOG", text, true], ["same.bin", text, false], ["controls.log", Buffer.concat([text, Buffer.from([2])]), false],
    ["padded.log", Buffer.concat([text, Buffer.alloc(200)]), false], ["encoding.log", Buffer.concat([text, Buffer.from([255])]), false],
  ] as const) {
    await writeFile(join(root, name), data);
    const result = await extractIndexableFile(root, name, await stat(join(root, name)));
    assert.equal(result.status, readable ? "indexed" : "binary");
    if (result.status === "indexed") assert.match(result.chunks[0]!.text, /second record arrived/);
  }
});

test("large structured exports keep a bounded UTF-8 prefix and retain distinct whole-file hashes", async t => {
  const { root } = await sandbox(t);
  const prefix = Buffer.alloc(indexExtractionBounds.maxTextBytes - 1, 0x20);
  prefix.write('{"label":"copper kettle"}\n');
  const digests = new Set<string>();
  for (const tail of ["later", "other"]) {
    const bytes = Buffer.concat([prefix, Buffer.from(`🍎${tail}`)]);
    const path = join(root, "data.ndjson");
    await writeFile(path, bytes);
    const result = await extractIndexableFile(root, "data.ndjson", await stat(path));
    assert.ok(result.status === "indexed" && result.truncated);
    assert.equal(result.chunks[0]!.text, '{"label":"copper kettle"}');
    assert.equal(result.sha256, createHash("sha256").update(bytes).digest("hex"));
    digests.add(result.sha256);
  }
  assert.equal(digests.size, 2);
  assert.equal((await extractIndexableFile(root, "huge.json", { size: indexExtractionBounds.maxExportBytes + 1, mtimeMs: 0 })).status, "too-large");
});

test("an unopenable file waits for a metadata change or a later launch and schedules nothing", { skip: process.getuid?.() === 0 }, async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000006", connectedFolderRoot: root };
  const changed = join(root, "change.txt");
  const unchanged = join(root, "launch.txt");
  await writeFile(changed, "change");
  await chmod(changed, 0);
  await writeFile(unchanged, "retry after launch");
  // A transient open failure can clear without changing anything on disk.
  const open = fs.open;
  let unavailable = true;
  const intercepted = t.mock.method(fs, "open", async (...args: Parameters<typeof open>) => {
    if (unavailable && args[0] === unchanged) throw Object.assign(new Error("Busy"), { code: "EBUSY" });
    return open(...args);
  });
  syncBuiltinESMExports();
  t.after(() => { intercepted.mock.restore(); syncBuiltinESMExports(); });
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(index.status(folder).files?.unreadable, 2);
  assert.equal(index.status(folder).scheduled, false);
  unavailable = false;
  await chmod(changed, 0o600);
  await index.sync(folder);
  assert.equal(index.status(folder).files?.indexed, 1);
  assert.equal(index.status(folder).files?.unreadable, 1);
  const relaunched = service(folder, noEmbedder);
  t.after(() => relaunched.close());
  await relaunched.sync(folder);
  assert.equal(relaunched.status(folder).files?.indexed, 2);
});

test("a scheduled sync is reported, and quiesce waits out a running one", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000007", connectedFolderRoot: root };
  for (let index = 0; index < 20; index++) await writeFile(join(root, `n${index}.txt`), `note ${index}\n`);
  let release: () => void = () => undefined;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const index = new ConnectedFolderIndexService({
    preferences: optedInSearch([folder.id]),
    embedder: noEmbedder,
    resolve: async (id) => { await gate; return id === folder.id ? folder : null; },
    delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 },
  });
  t.after(() => index.close());
  index.schedule(folder, "shown");
  const waiting = index.status(folder);
  assert.equal(waiting.state, "not-indexed");
  assert.equal(waiting.running, false);
  assert.equal(waiting.scheduled, true, "a sync waiting out its debounce is reported");
  const syncing = index.sync(folder);
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(index.status(folder).running, true);
  let quiet = false;
  const quiescing = index.quiesce([folder.id]).then(() => { quiet = true; });
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(quiet, false, "quiesce waits for the sync in flight");
  release();
  await quiescing;
  await syncing;
  assert.equal(index.status(folder).running, false);
});

test("file events the index never reads ask for no sync", () => {
  assert.equal(mayAffectConnectedFolderIndex("notes/plan.md"), true);
  assert.equal(mayAffectConnectedFolderIndex(null), true);
  assert.equal(mayAffectConnectedFolderIndex(".amplefile/conversations/chat-1.jsonl"), true, "Chat records are indexed");
  for (const path of [".amplefile/connected-folder.json", ".git/index", "src/node_modules/pkg/a.js", "docs/~$memo.docx", ".pi/settings.json"]) {
    assert.equal(mayAffectConnectedFolderIndex(path), false, path);
  }
  assert.equal(mayAffectConnectedFolderIndex("build/out.txt", ["build/"]), false);
});

test("a slow ranked half never holds the live search", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-index-deadline-test-"));
  const inner = conceptEmbedder();
  let slow = false;
  const embedder: ConnectedFolderIndexEmbedder = {
    id: inner.id, dimension: inner.dimension, available: () => true, close: async () => undefined,
    embed: async (inputs, signal, options) => {
      if (slow) await new Promise((resolve) => setTimeout(resolve, 3_000));
      return inner.embed(inputs, signal, options);
    },
  };
  const api = await startLocalApi({
    port: 0, stateBase: join(base, "state"), connectedFolderBase: join(base, "content"), loadEnv: false,
    connectedFolderIndex: { embedder, extract: { pdf: null }, delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 } },
  });
  t.after(async () => { await api.close(); await rm(base, { recursive: true, force: true }); });
  const root = join(base, "Clients");
  await mkdir(root, { recursive: true });
  await writeFile(join(root, "henderson.md"), "# Henderson\n\nThe renewal contract is still unsigned.\n");
  const { connectedFolder } = await api.actFacade.registerConnectedFolder({ connectedFolderRoot: root });
  await turnOnFolderSearch(api.origin, connectedFolder.id);
  await api.actFacade.search({ connectedFolder: connectedFolder.id, query: "renewal", ranked: true });
  slow = true;
  const started = Date.now();
  const response = await fetch(`${api.origin}/api/connected-folders/${connectedFolder.id}/search?q=renewal&ranked=1`);
  const body = await response.json() as { files: unknown[]; ranked?: unknown; rankedPending?: boolean };
  assert.ok(Date.now() - started < 2_000, `answered in ${Date.now() - started} ms`);
  assert.ok(body.files.length >= 1, "names and text are answered");
  assert.equal(body.ranked, undefined);
  assert.equal(body.rankedPending, true);
});

test("a long line continues across the character bound and the following paragraphs remain searchable", () => {
  const filler = Array.from({ length: 350 }, (_, index) => `word${index}`).join(" ");
  const text = `${"x".repeat(indexExtractionBounds.maxChunkCharacters + 10)}\n\n${filler}\n\nThe paragraph after the long line.`;
  const { chunks, truncated } = chunkPlainText(text, { markdown: false });
  assert.equal(truncated, false);
  assert.ok(chunks.some((chunk) => chunk.text.includes("The paragraph after the long line.")));
});


test("a small spreadsheet that repeats a long shared string stays bounded", async (t) => {
  const { root } = await sandbox(t);
  const member = (text: string) => ({ data: deflateRawSync(Buffer.from(text)), size: Buffer.byteLength(text) });
  // 256 KiB with no spaces, referenced by 100 cells in each of 40 rows: under a kilobyte on disk.
  const sharedStrings = `<sst><si><t>${"a".repeat(256 * 1024)}</t></si></sst>`;
  const sheet = `<worksheet><sheetData>${`<row r="1">${"<c t=\"s\"><v>0</v></c>".repeat(100)}</row>`.repeat(40)}</sheetData></worksheet>`;
  await writeFile(join(root, "small.xlsx"), rawZip([
    { name: "xl/sharedStrings.xml", ...member(sharedStrings) },
    { name: "xl/worksheets/sheet1.xml", ...member(sheet) },
  ]));
  const info = await stat(join(root, "small.xlsx"));
  assert.ok(info.size < 2048);
  const before = process.memoryUsage().rss;
  const result = await extractIndexableFile(root, "small.xlsx", { size: info.size, mtimeMs: info.mtimeMs });
  assert.equal(result.status, "indexed");
  if (result.status !== "indexed") return;
  assert.equal(result.truncated, true);
  const characters = result.chunks.reduce((sum, chunk) => sum + chunk.text.length, 0);
  assert.ok(result.chunks.every((chunk) => chunk.text.length <= indexExtractionBounds.maxChunkCharacters));
  assert.ok(characters <= indexExtractionBounds.maxChunksPerFile * indexExtractionBounds.maxChunkCharacters, `${characters} characters`);
  assert.ok(process.memoryUsage().rss - before < 300 * 1024 * 1024, "no multiplied text is ever built");
});

test("an extraction attempt is recorded before it starts", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000010", connectedFolderRoot: root };
  await writeFile(join(root, "a.md"), "Page one.\n");
  let seen: boolean | undefined;
  const index = service(folder, noEmbedder, {
    // Asked right after the read: a crash during it would have left this mark behind, and the next pass counts it.
    isReserved: () => {
      const store = ConnectedFolderIndexStore.open(root, { create: false });
      const row = store?.getFile("a.md");
      if (row?.inProgress) seen = true;
      store?.close();
      return false;
    },
  });
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(seen, true);
  const store = ConnectedFolderIndexStore.open(root)!;
  assert.equal(store.getFile("a.md")?.status, "indexed");
  assert.equal(store.getFile("a.md")?.inProgress, false, "a finished read is settled");
  store.close();
});

test("unfinished reads resume after a restart without blaming their bytes", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000010", connectedFolderRoot: root };
  const file = join(root, "book.md");
  await writeFile(file, "First text");
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await index.sync(folder);
  const store = ConnectedFolderIndexStore.open(root)!;
  t.after(() => store.close());
  const initial = store.getFile("book.md")!;
  // The previous launch was interrupted on the confirming read, after the bytes were identified.
  store.putFile({ ...initial, status: "pending", inProgress: true, unfinishedReads: 1 });
  const next = service(folder, noEmbedder);
  t.after(() => next.close());
  await next.sync(folder);
  assert.equal(next.status(folder).stoppedTheApp ?? 0, 0);
  await utimes(file, new Date(), new Date(Date.now() + 5_000));
  await next.sync(folder);
  assert.deepEqual([store.getFile("book.md")?.sha256, store.getFile("book.md")?.unfinishedReads], [initial.sha256, 0]);
  assert.equal(next.status(folder).stoppedTheApp ?? 0, 0);
  await writeFile(file, "Other text");
  await next.sync(folder);
  assert.equal(store.getFile("book.md")?.status, "indexed");
  assert.equal(store.getFile("book.md")?.unfinishedReads, 0);
});

for (const stop of ["abort", "reservation"] as const) {
  test(`a clean ${stop} during chunk writes leaves no unfinished-read mark`, async (t) => {
    const { root } = await sandbox(t);
    const folder = { id: "space-0000000000000010", connectedFolderRoot: root };
    await writeFile(join(root, "book.md"), "Words about a book.\n\n".repeat(80_000));
    const controller = new AbortController();
    let wrote = false;
    const put = ConnectedFolderIndexStore.prototype.putChunks;
    t.mock.method(ConnectedFolderIndexStore.prototype, "putChunks", function (this: ConnectedFolderIndexStore, ...args: Parameters<typeof put>) {
      put.apply(this, args);
      wrote = true;
      if (stop === "abort") queueMicrotask(() => controller.abort());
    });
    const pass = syncConnectedFolderIndex(folder, { embedder: noEmbedder, extract: {}, resolve: async () => folder,
      signal: controller.signal, shouldStop: () => stop === "reservation" && wrote });
    if (stop === "abort") await assert.rejects(pass, { name: "AbortError" });
    else assert.equal(await pass, "reserved");
    assert.equal(wrote, true);
    const store = ConnectedFolderIndexStore.open(root)!;
    assert.deepEqual([store.getFile("book.md")?.inProgress, store.getFile("book.md")?.unfinishedReads], [false, 0]);
    store.close();
  });
}

test("members whose bytes overlap are refused, and failed inflates spend the budget", async () => {
  // Distinct 30-byte headers whose extra field points every member at one deflate stream.
  const big = Buffer.alloc(indexExtractionBounds.maxArchiveMemberBytes + 4096, 0x20);
  const stream = deflateRawSync(big);
  const count = 200;
  const headers = Buffer.alloc(30 * count);
  for (let index = 0; index < count; index++) {
    const at = 30 * index;
    headers.writeUInt32LE(0x04034b50, at); headers.writeUInt16LE(8, at + 8); headers.writeUInt16LE(30 * count - (at + 30), at + 28);
  }
  const central: Buffer[] = [];
  let centralSize = 0;
  for (let index = 0; index < count; index++) {
    const name = Buffer.from(`ppt/slides/slide${index + 1}.xml`); const header = Buffer.alloc(46);
    header.writeUInt32LE(0x02014b50, 0); header.writeUInt16LE(8, 10); header.writeUInt32LE(stream.length, 20); header.writeUInt32LE(big.length, 24); header.writeUInt16LE(name.length, 28); header.writeUInt32LE(30 * index, 42);
    central.push(header, name); centralSize += 46 + name.length;
  }
  const body = Buffer.concat([headers, stream]);
  const end = Buffer.alloc(22); end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(count, 8); end.writeUInt16LE(count, 10); end.writeUInt32LE(centralSize, 12); end.writeUInt32LE(body.length, 16);
  assert.equal(listZipEntries(Buffer.concat([body, ...central, end]), () => true), null);
  // Separate members that each inflate past the member bound: the budget is charged for each, so the run ends early.
  const separate = rawZip(Array.from({ length: 300 }, (_, index) => ({ name: `ppt/slides/slide${index + 1}.xml`, data: stream, size: big.length })));
  const started = performance.now();
  const members = await readZipMembers(separate, () => true);
  assert.equal(members!.size, 0);
  assert.ok(performance.now() - started < 2_000, `took ${Math.round(performance.now() - started)} ms`);
});

test("a sync stuck on a read that never returns does not hold forget or quiesce", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000011", connectedFolderRoot: root };
  await writeFile(join(root, "stuck.pdf"), "%PDF-1.4");
  let wake: () => void = () => undefined;
  let entered: () => void = () => undefined;
  const inRead = new Promise<void>((resolve) => { entered = resolve; });
  const index = new ConnectedFolderIndexService({
    preferences: optedInSearch([folder.id]),
    embedder: noEmbedder,
    resolve: async (id) => id === folder.id ? folder : null,
    delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 },
    stopWaitMs: 100,
    // A read on a drive that stopped answering: it ignores its signal.
    extract: { pdf: { available: () => true, close: () => undefined, read: () => { entered(); return new Promise((resolve) => { wake = () => resolve({ outcome: "read", pages: ["late text"], truncated: false }); }); } } },
  });
  t.after(() => index.close());
  void index.sync(folder);
  await inRead;
  const started = performance.now();
  assert.deepEqual(await index.quiesce([folder.id]), [folder.id], "quiesce says which folder it could not let go of");
  assert.ok(performance.now() - started < 5_000);
  void index.sync(folder);
  await new Promise((resolve) => setTimeout(resolve, 50));
  const forgetting = performance.now();
  await index.forget(folder);
  assert.ok(performance.now() - forgetting < 1_000, "forget does not wait on the stuck read");
  assert.equal(existsSync(connectedFolderIndexDir(root)), false);
  wake();
  await new Promise((resolve) => setTimeout(resolve, 100));
  assert.equal(existsSync(connectedFolderIndexDir(root)), false, "the woken sync writes nothing and recreates nothing");
});

test("a words-only index is reported as finished, with what it left out", async () => {
  const files = { indexed: 40, pending: 0, "not-downloaded": 7, binary: 0, "too-large": 2, unsupported: 3, unreadable: 0 };
  const words = { state: "words-only", complete: false, wordsComplete: true, vectors: "none", files, chatMessages: 0, chunks: { total: 9, embedded: 0, embeddable: 9 }, embedder: "none", ranking: "lexical", lexicalOnlyReason: "embedder-unavailable", lastSyncAt: "x", running: false, walk: null, staleHits: 0 };
  const across = {
    query: "q", groups: [{ connectedFolder: { id: "a", name: "A", path: "" }, hits: [] }], notIndexed: [], searched: 1, withoutHits: 0, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 },
    coverage: { complete: false, folders: { complete: 0, wordsOnly: 1, partial: 0, notIndexed: 0, failed: 0 }, files, ranking: "lexical", lexicalOnlyReason: "embedder-unavailable", staleHits: 0, running: false },
  };
  const line = coverageLine("folder", across as never);
  assert.match(line, /^Index up to date: 40 files indexed; left out: 7 not downloaded/);
  assert.match(line, /3 of a kind the index does not read, 2 too large/);
  assert.match(line, /Smart Search matched words only\./);
  // The CLI's words say the same: finished, not catching up.
  const token = "act-token-for-words-only-0123456789";
  const facade = { search: async () => ({ connectedFolder: { id: "a", name: "A", connectedFolderRoot: "/x" }, scope: "all", query: "q", names: [], files: [], chats: [], truncated: false, scannedFiles: 0, ranked: { query: "q", hits: [], coverage: words } }) } as unknown as AmpleFileActFacade;
  const receipts = { append: () => Promise.resolve(true), hasAccepted: () => Promise.resolve(false), lookup: () => Promise.resolve({ accepted: null, settled: null, rejected: null, journalSince: null }) };
  const response = await executeAmpleFileCliActRequest(
    createAmpleFileCliActRequest({ id: "44444444-4444-4444-8444-444444444444", argv: ["search", "--connected-folder", "a", "--query", "q", "--ranked"], cwd: process.cwd(), actToken: token }),
    { version: "0.0.0", getActFacade: () => ({ facade, token }), receipts },
  );
  assert.equal(response.exitCode, 0, response.stderr);
  assert.doesNotMatch(response.stdout, /catching up/);
  assert.match(response.stdout, /Smart Search matched words only\./);
});

test("the ranked follow-up joins the work already running, and a newer search stops the older one", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-index-follow-up-test-"));
  const inner = conceptEmbedder();
  let slow = false;
  const queries: string[] = [];
  const stopped: string[] = [];
  const embedder: ConnectedFolderIndexEmbedder = {
    id: inner.id, dimension: inner.dimension, available: () => true, close: async () => undefined,
    embed: async (inputs, signal, options) => {
      if (slow && options?.priority === "query") {
        queries.push(inputs[0]!.text);
        await new Promise<void>((resolve, reject) => {
          const timer = setTimeout(resolve, 700);
          signal?.addEventListener("abort", () => { clearTimeout(timer); stopped.push(inputs[0]!.text); reject(Object.assign(new Error("stopped"), { name: "AbortError" })); }, { once: true });
        });
      }
      return inner.embed(inputs, signal, options);
    },
  };
  const api = await startLocalApi({
    port: 0, stateBase: join(base, "state"), connectedFolderBase: join(base, "content"), loadEnv: false,
    connectedFolderIndex: { embedder, extract: { pdf: null }, delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 } },
  });
  t.after(async () => { await api.close(); await rm(base, { recursive: true, force: true }); });
  const root = join(base, "Clients");
  await mkdir(root, { recursive: true });
  await writeFile(join(root, "henderson.md"), "# Henderson\n\nThe renewal contract is still unsigned.\n");
  const { connectedFolder } = await api.actFacade.registerConnectedFolder({ connectedFolderRoot: root });
  await turnOnFolderSearch(api.origin, connectedFolder.id);
  await api.actFacade.search({ connectedFolder: connectedFolder.id, query: "renewal", ranked: true });
  slow = true;
  const url = (q: string, extra = "") => `${api.origin}/api/connected-folders/${connectedFolder.id}/search?q=${encodeURIComponent(q)}&ranked=1${extra}`;
  const first = await (await fetch(url("renewal contract"))).json() as { rankedPending?: boolean };
  assert.equal(first.rankedPending, true);
  const followUp = await (await fetch(url("renewal contract", "&rankedOnly=1"))).json() as { ranked?: { hits: unknown[] }; files?: unknown };
  assert.ok(followUp.ranked && followUp.ranked.hits.length >= 1, "the follow-up carries the ranked half");
  assert.equal(followUp.files, undefined, "and skips the live search");
  assert.deepEqual(queries, ["renewal contract"], "the query was embedded once, not again for the follow-up");
  // A newer search for the same folder stops the older ranked work.
  const older = await (await fetch(url("renewal agreement"))).json() as { rankedPending?: boolean };
  assert.equal(older.rankedPending, true);
  await (await fetch(url("unsigned agreement"))).json();
  assert.ok(stopped.includes("renewal agreement"), "the superseded query's embedding was stopped");
});


test("an Office document past its wall-clock limit counts as unreadable until the next launch", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000013", connectedFolderRoot: root };
  const member = Buffer.from("<w:document><w:body><w:p><w:r><w:t>hello</w:t></w:r></w:p></w:body></w:document>");
  await writeFile(join(root, "memo.docx"), rawZip([{ name: "word/document.xml", data: deflateRawSync(member), size: member.length }]));
  const index = new ConnectedFolderIndexService({ preferences: optedInSearch([folder.id]), resolve: async () => folder, embedder: noEmbedder, extract: { deadline: 0 } });
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(index.status(folder).files?.unreadable, 1);
  assert.equal(index.status(folder).scheduled, false);
  const next = service(folder, noEmbedder);
  t.after(() => next.close());
  await next.sync(folder);
  assert.equal(next.status(folder).files?.indexed, 1);
});

test("truncation is reported: a cut sheet, a cut shared string, and the count in coverage and words", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000014", connectedFolderRoot: root };
  const member = (text: string) => ({ data: deflateRawSync(Buffer.from(text)), size: Buffer.byteLength(text) });
  // A sheet past the member bound is skipped, and the file says so.
  const big = `<worksheet><sheetData>${"<row r=\"1\"><c t=\"inlineStr\"><is><t>x</t></is></c></row>".repeat(Math.ceil(indexExtractionBounds.maxArchiveMemberBytes / 50) + 10)}</sheetData></worksheet>`;
  await writeFile(join(root, "export.xlsx"), rawZip([
    { name: "xl/worksheets/sheet1.xml", ...member("<worksheet><sheetData><row r=\"1\"><c t=\"inlineStr\"><is><t>kept</t></is></c></row></sheetData></worksheet>") },
    { name: "xl/worksheets/sheet2.xml", ...member(big) },
  ]));
  let info = await stat(join(root, "export.xlsx"));
  const sheet = await extractIndexableFile(root, "export.xlsx", { size: info.size, mtimeMs: info.mtimeMs });
  assert.equal(sheet.status, "indexed");
  assert.equal(sheet.status === "indexed" && sheet.truncated, true, "a skipped sheet marks the file truncated");
  // A shared string cut at its bound marks the file truncated too.
  await writeFile(join(root, "strings.xlsx"), rawZip([
    { name: "xl/sharedStrings.xml", ...member(`<sst><si><t>${"b".repeat(indexExtractionBounds.maxCellCharacters + 100)}</t></si></sst>`) },
    { name: "xl/worksheets/sheet1.xml", ...member("<worksheet><sheetData><row r=\"1\"><c t=\"s\"><v>0</v></c></row></sheetData></worksheet>") },
  ]));
  info = await stat(join(root, "strings.xlsx"));
  const strings = await extractIndexableFile(root, "strings.xlsx", { size: info.size, mtimeMs: info.mtimeMs });
  assert.equal(strings.status === "indexed" && strings.truncated, true);
  // Coverage counts files indexed only in part, and the words say so.
  await writeFile(join(root, "short.md"), "A short note.\n");
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await index.sync(folder);
  const status = index.status(folder);
  assert.equal(status.partlyIndexed, 2);
  assert.equal(status.files?.indexed, 3);
  const across = {
    query: "q", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 },
    coverage: { complete: false, folders: { complete: 0, wordsOnly: 1, partial: 0, notIndexed: 0, failed: 0 }, files: status.files, partlyIndexed: status.partlyIndexed, ranking: "lexical", lexicalOnlyReason: "embedder-unavailable", staleHits: 0, running: false },
  };
  assert.match(coverageLine("folder", across as never), /^Index up to date: 3 files indexed \(2 of them only in part: too long, or with pages that could not be read/);
  // Ordinary long prose is kept far past the old 400-chunk cut.
  const prose = "The committee reviewed the annual budget and approved it unanimously last summer.\n\n".repeat(Math.floor((4 * 1024 * 1024 - 16) / 83));
  const kept = chunkPlainText(prose, { markdown: true });
  const characters = kept.chunks.reduce((sum, chunk) => sum + chunk.text.length, 0);
  assert.ok(characters > 0.9 * prose.length, `${characters} of ${prose.length} characters kept`);
});

test("a cancelled caller does not cancel another caller sharing the same vector load", async (t) => {
  const { root } = await sandbox(t);
  const store = ConnectedFolderIndexStore.open(root)!;
  const vector = () => normalizeVector(Array.from({ length: 64 }, () => Math.random() - 0.5))!;
  for (let file = 0; file < 3000; file += 500) store.transaction(() => {
    for (let index = file; index < file + 500; index++) {
      store.putContent(`sha${index}`, "markdown", [{ ordinal: 0, location: {}, text: `budget note ${index}` }], false);
      store.putFile({ path: `f${index}.md`, size: 1, mtimeMs: 1, sha256: `sha${index}`, status: "indexed", indexedAt: "x" });
    }
  });
  for (;;) { const batch = store.chunksToEmbed("fake", 1000); if (!batch.length) break; store.transaction(() => { for (const chunk of batch) store.putVector(chunk.chunkId, "fake", vector()); }); }
  store.setMeta("walk", JSON.stringify({ complete: true })); store.setMeta("lastSyncAt", "x");
  store.close();
  const query = vector();
  const embedder = { id: "fake", dimension: 64, available: () => true, embed: async (inputs: EmbedderInput[]) => inputs.map(() => ({ vector: query })), close: async () => undefined } as ConnectedFolderIndexEmbedder;
  const { recallConnectedFolder } = await import("../src/local/index/recall.js");
  const controller = new AbortController();
  const first = recallConnectedFolder(root, "budget", { embedder, signal: controller.signal }).then(() => "ok", (error: Error) => error.name);
  const second = recallConnectedFolder(root, "budget note", { embedder }).then((result) => `ok ${result.coverage.ranking}`, (error: Error) => `${error.name}: ${error.message}`);
  controller.abort();
  assert.equal(await first, "AbortError", "the cancelled caller stops");
  assert.equal(await second, "ok hybrid", "the other caller still gets its answer");
});

test("two windows searching one folder each keep their own ranked work", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-index-windows-test-"));
  const inner = conceptEmbedder();
  let slow = false;
  const stopped: string[] = [];
  const embedder: ConnectedFolderIndexEmbedder = {
    id: inner.id, dimension: inner.dimension, available: () => true, close: async () => undefined,
    embed: async (inputs, signal, options) => {
      if (slow && options?.priority === "query") {
        await new Promise<void>((resolve, reject) => {
          const timer = setTimeout(resolve, 600);
          signal?.addEventListener("abort", () => { clearTimeout(timer); stopped.push(inputs[0]!.text); reject(Object.assign(new Error("stopped"), { name: "AbortError" })); }, { once: true });
        });
      }
      return inner.embed(inputs, signal, options);
    },
  };
  const api = await startLocalApi({
    port: 0, stateBase: join(base, "state"), connectedFolderBase: join(base, "content"), loadEnv: false,
    connectedFolderIndex: { embedder, extract: { pdf: null }, delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 } },
  });
  t.after(async () => { await api.close(); await rm(base, { recursive: true, force: true }); });
  const root = join(base, "Clients");
  await mkdir(root, { recursive: true });
  await writeFile(join(root, "henderson.md"), "# Henderson\n\nThe renewal contract is still unsigned.\n");
  const { connectedFolder } = await api.actFacade.registerConnectedFolder({ connectedFolderRoot: root });
  await turnOnFolderSearch(api.origin, connectedFolder.id);
  await api.actFacade.search({ connectedFolder: connectedFolder.id, query: "renewal", ranked: true });
  slow = true;
  const url = (q: string, session: string, extra = "") => `${api.origin}/api/connected-folders/${connectedFolder.id}/search?q=${encodeURIComponent(q)}&ranked=1&searchSession=${session}${extra}`;
  const [one, two] = await Promise.all([
    fetch(url("renewal contract", "windowA")).then((response) => response.json() as Promise<{ rankedPending?: boolean }>),
    fetch(url("unsigned agreement", "windowB")).then((response) => response.json() as Promise<{ rankedPending?: boolean }>),
  ]);
  assert.equal(one.rankedPending, true);
  assert.equal(two.rankedPending, true);
  const [followA, followB] = await Promise.all([
    fetch(url("renewal contract", "windowA", "&rankedOnly=1")).then((response) => response.json() as Promise<{ ranked?: unknown }>),
    fetch(url("unsigned agreement", "windowB", "&rankedOnly=1")).then((response) => response.json() as Promise<{ ranked?: unknown }>),
  ]);
  assert.ok(followA.ranked && followB.ranked, "each window gets its own ranked half");
  assert.deepEqual(stopped, [], "neither window's search stopped the other's");
  // Without a session, a newer query stops the older one, and the stopped follow-up asks the window to try again.
  const older = fetch(url("renewal agreement", "")).then((response) => response.json() as Promise<{ rankedPending?: boolean }>);
  await new Promise((resolve) => setTimeout(resolve, 100));
  await fetch(url("contract unsigned", "")).then((response) => response.json());
  assert.equal((await older).rankedPending, true, "a ranked half stopped by another caller is answered as pending");
  // A fresh identical search never gets a kept result with old freshness flags.
  slow = false;
  const first = await (await fetch(url("henderson", "windowC"))).json() as { ranked?: { hits: Array<{ fresh: boolean }> } };
  assert.ok(first.ranked);
  await writeFile(join(root, "henderson.md"), "# Henderson\n\nThe renewal contract is still unsigned, and now signed.\n");
  await utimes(join(root, "henderson.md"), new Date(), new Date(Date.now() + 5_000));
  const again = await (await fetch(url("henderson", "windowC"))).json() as { ranked?: { hits: Array<{ fresh: boolean }> } };
  assert.equal(again.ranked?.hits[0]?.fresh, false, "the second search checked freshness again");
});


test("two launches interrupted while opening the same file resume on the following launch", { skip: process.platform === "win32" ? "uses a shell-less child" : false }, async (t) => {
  const { root, state } = await sandbox(t);
  await writeFile(join(root, "killer.md"), "killer\n");
  await writeFile(join(root, "notes.md"), "ordinary notes\n");
  const script = join(root, "..", "launch.mts");
  const repo = process.cwd();
  await writeFile(script, `
// Opening this one file ends the process, as a crash while reading it would.
const { createRequire, syncBuiltinESMExports } = await import("node:module");
const fs = createRequire(import.meta.url)("node:fs/promises");
const open = fs.open;
fs.open = (path, ...rest) => process.env.INTERRUPT_INDEX_TEST === "yes" && String(path).endsWith("killer.md") ? process.exit(42) : open(path, ...rest);
syncBuiltinESMExports();
const { syncConnectedFolderIndex } = await import(${JSON.stringify(join(repo, "src/local/index/indexer.ts"))});
const { noEmbedder } = await import(${JSON.stringify(join(repo, "src/local/index/embedder.ts"))});
const root = ${JSON.stringify(root)};
await syncConnectedFolderIndex({ id: "space-0000000000000099", connectedFolderRoot: root }, {
  signal: new AbortController().signal, shouldStop: () => false, resolve: async (id) => ({ id, connectedFolderRoot: root }), embedder: noEmbedder,
  extract: { pdf: null }, beginRun: (store) => store.beginRun(),
});
`);
  const { spawnSync } = await import("node:child_process");
  const outcomes: string[] = [];
  for (let launch = 0; launch < 4; launch++) {
    const run = spawnSync(process.execPath, [join(repo, "node_modules/tsx/dist/cli.mjs"), script], { env: { ...process.env, AMPLEFILE_STATE_DIR: state, INTERRUPT_INDEX_TEST: launch < 2 ? "yes" : "no" }, encoding: "utf8" });
    outcomes.push(run.status === 42 ? "died" : run.status === 0 ? "ok" : `exit ${run.status}: ${run.stderr.slice(0, 200)}`);
  }
  assert.deepEqual(outcomes, ["died", "died", "ok", "ok"]);
  const store = ConnectedFolderIndexStore.open(root)!;
  const row = store.getFile("killer.md")!;
  assert.equal(row.status, "indexed");
  assert.equal(row.reason, null);
  assert.equal(row.unfinishedReads, 0);
  assert.equal(store.getFile("notes.md")?.status, "indexed", "the rest of the folder is indexed");
  store.close();
  await writeFile(join(root, "killer.md"), "replacement bytes");
  const folder = { id: "space-0000000000000099", connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(index.status(folder).files?.indexed, 2);
});

test("a long text's chunks are written in slices, and coverage counts prose ranked by meaning only in part", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "space-0000000000000015", connectedFolderRoot: root };
  const prose = "The committee reviewed the annual budget and approved it unanimously last summer.\n\n".repeat(30_000);
  await writeFile(join(root, "book.md"), prose);
  await writeFile(join(root, "short.md"), "A short note.\n");
  const index = service(folder, conceptEmbedder());
  t.after(() => index.close());
  const { monitorEventLoopDelay } = await import("node:perf_hooks");
  const delay = monitorEventLoopDelay({ resolution: 1 });
  delay.enable();
  await index.sync(folder);
  delay.disable();
  const status = index.status(folder);
  assert.equal(status.files?.indexed, 2);
  assert.ok((status.chunks?.total ?? 0) > 400);
  assert.equal(status.partlyEmbedded, 1, "the long file is ranked by meaning only in its first part");
  assert.equal(status.chunks?.embeddable, 401, "400 of the long file's chunks and the short file's one are embedded");
  const store = ConnectedFolderIndexStore.open(root)!;
  // A write cut short leaves chunks with no content row; they are cleared, never shown.
  store.transaction(() => store.putChunks("unfinished", [{ ordinal: 0, location: {}, text: "budget leftovers" }]));
  store.close();
  await writeFile(join(root, "short.md"), "A short note, edited.\n");
  await index.sync(folder);
  const after = ConnectedFolderIndexStore.open(root)!;
  assert.equal(after.lexical('"leftovers"', 10).length, 0);
  after.close();
});

test("the recall tool's line names files being read when AmpleFile stopped, and prose ranked by meaning only in part", () => {
  const files = { indexed: 40, pending: 0, "not-downloaded": 0, binary: 0, "too-large": 0, unsupported: 0, unreadable: 3 };
  const across = {
    query: "q", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 },
    coverage: { complete: true, folders: { complete: 1, wordsOnly: 0, partial: 0, notIndexed: 0, failed: 0 }, files, partlyIndexed: 0, partlyEmbedded: 2, stoppedTheApp: 1, ranking: "hybrid", staleHits: 0, running: false },
  };
  const line = coverageLine("folder", across as never);
  assert.match(line, /^Index up to date: 40 files indexed \(2 ranked by meaning only in their first part\); left out: 2 unreadable, 1 file was being read when AmpleFile stopped\./);
});

async function indexedPolicyFixture(t: Parameters<typeof sandbox>[0]) {
  const { root } = await sandbox(t);
  const folder = await registerLinkedConnectedFolder(root);
  const index = service(folder, noEmbedder);
  for (const name of ["nested", "generated", "build"]) await mkdir(join(root, name));
  for (const path of ["keep.txt", "hidden.txt", "nested/n.txt", "build/b.txt", "generated/g.txt"]) {
    await writeFile(join(root, path), "amber duplicate");
  }
  await writeFile(join(root, "nested/only.txt"), "private topaz");
  await index.sync(folder);
  await setConnectedFolderIgnoreState(root, ["hidden.txt"], true);
  await registerLinkedConnectedFolder(join(root, "nested"));
  await writeFile(join(root, ".gitignore"), "build/\n");
  await writeFile(join(root, "generated/CACHEDIR.TAG"), "cache");
  return { root, folder, index };
}

test("recall releases only eligible excerpts and duplicate paths before a refresh", async (t) => {
  const { root, index } = await indexedPolicyFixture(t);
  t.after(() => index.close());
  const { hits } = await recallConnectedFolder(root, "amber");
  assert.deepEqual(hits.map(hit => hit.source === "file" && [hit.path, ...(hit.duplicates ?? [])]), [["keep.txt"]]);
  assert.deepEqual((await recallConnectedFolder(root, "topaz")).hits, []);
});

test("a partial walk evicts known exclusions and preserves unseen eligible rows", async (t) => {
  const { root, folder, index } = await indexedPolicyFixture(t);
  await index.close();
  const bounded = new ConnectedFolderIndexService({ preferences: optedInSearch([folder.id]), embedder: noEmbedder, resolve: async () => folder, walkBounds: { maxFiles: 1 } });
  t.after(() => bounded.close());
  await bounded.sync(folder);
  assert.equal(bounded.status(folder).walk?.complete, false);
  const store = ConnectedFolderIndexStore.open(root)!;
  try { assert.deepEqual(store.listFiles().map(row => row.path).sort(), [".gitignore", "keep.txt"]); }
  finally { store.close(); }
});

for (const file of ["ignore.json", ".gitignore"]) {
  test("unreadable " + file + " leaves the walk incomplete and withholds affected files", async (t) => {
    const { root } = await sandbox(t);
    await writeFile(join(root, "before.txt"), "amber");
    const folder = { id: "lab", connectedFolderRoot: root };
    const index = service(folder, noEmbedder);
    t.after(() => index.close());
    await index.sync(folder);
    // A directory in place of the policy file makes readFile fail even as root.
    await mkdir(join(file === "ignore.json" ? connectedFolderStateDir(root) : root, file));
    await writeFile(join(root, "after.txt"), "topaz");
    await index.sync(folder);
    assert.equal(index.status(folder).walk?.complete, false);
    assert.ok(index.status(folder).walk!.excluded.unreadable);
    assert.deepEqual((await recallConnectedFolder(root, "amber")).hits, []);
    const store = ConnectedFolderIndexStore.open(root)!;
    try { assert.equal(store.getFile("after.txt"), null); } finally { store.close(); }
  });
}

test("unchanged Chats are never reopened and a size- and mtime-preserving rewrite requires the live digest", async (t) => {
  const { root } = await sandbox(t);
  const chat = await createConversation(root, "Notes");
  const file = join(root, ".amplefile", "conversations", chat.id + ".jsonl");
  for (const content of ["original topaz", "keep amber"]) await appendMessage(root, chat.id, { id: content, role: "user", content, createdAt: new Date().toISOString() });
  const date = new Date("2025-01-01");
  await utimes(file, date, date);
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await index.sync(folder);
  const opened = t.mock.method(fs, "open");
  const read = t.mock.method(fs, "readFile");
  syncBuiltinESMExports();
  t.after(() => { opened.mock.restore(); read.mock.restore(); syncBuiltinESMExports(); });
  const reads = () => [...opened.mock.calls, ...read.mock.calls].filter(call => call.arguments[0] === file).length;
  await index.sync(folder);
  assert.equal((await recallConnectedFolder(root, "topaz")).hits.length, 1);
  assert.equal(reads(), 0, "both the pass and recall used only the stored identity");
  await writeFile(file, (await readFile(file, "utf8")).replace('"content":"original topaz"', '"content":"changed onyx!!"'));
  await utimes(file, date, date);
  const before = reads();
  assert.deepEqual((await recallConnectedFolder(root, "topaz")).hits, []);
  assert.equal((await recallConnectedFolder(root, "amber")).hits.length, 1);
  assert.equal(reads() - before, 2, "one bounded verification per search");
  await index.sync(folder);
  assert.equal((await recallConnectedFolder(root, "onyx")).hits.length, 1);
  assert.deepEqual((await recallConnectedFolder(root, "topaz")).hits, []);
  assert.equal((await recallConnectedFolder(root, "amber")).hits.length, 1);
});

test("path scope keeps lexical and semantic candidates past 200 stronger matches", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "lab", connectedFolderRoot: root };
  const embedder: ConnectedFolderIndexEmbedder = { ...noEmbedder, id: "scope-test", dimension: 2, available: () => true,
    async embed(inputs) { return inputs.map(({ text }) => ({ vector: normalizeVector(text.includes("eligible") ? [1, 0.1] : [1, 0])! })); } };
  const index = service(folder, embedder);
  t.after(() => index.close());
  await mkdir(join(root, "inside"));
  await writeFile(join(root, "inside/target.txt"), "eligible invoice plus some additional words");
  for (let n = 0; n < 205; n++) await writeFile(join(root, n + ".txt"), "invoice invoice invoice " + n);
  await index.sync(folder);
  const result = await recallConnectedFolder(root, "invoice", { path: "inside", embedder });
  assert.deepEqual(result.hits.map(hit => [hit.source === "file" && hit.path, hit.reasons]), [["inside/target.txt", ["lexical", "semantic"]]]);
});

test("the machine switch forgets folder, orphan and Agent indexes and gates ranked search until enabled", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "index-off-"));
  const options = { port: 0, stateBase: join(base, "state"), connectedFolderBase: join(base, "content"), loadEnv: false };
  let api = await startLocalApi(options);
  t.after(async () => { await api.close(); await rm(base, { recursive: true, force: true }); });
  const setting = async (enabled?: boolean) => {
    const response = await fetch(api.origin + "/api/settings/search", enabled === undefined ? {} : {
      method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ enabled }),
    });
    assert.equal(response.status, 200);
    assert.deepEqual(await response.json(), { enabled: enabled ?? true });
  };
  await setting();
  const root = join(base, "Folder");
  await mkdir(root);
  await writeFile(join(root, "renewal.md"), "renewal contract");
  const { connectedFolder } = await api.actFacade.registerConnectedFolder({ connectedFolderRoot: root });
  const query = { connectedFolder: connectedFolder.id, query: "renewal", ranked: true };
  const resume = await fetch(api.origin + "/api/settings/search/folders", {
    method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ action: "resume" }),
  });
  assert.equal(resume.status, 200);
  const before = await api.actFacade.search(query);
  assert.ok(before.names.length && before.files.length, "ordinary search works before folder opt-in");
  assert.match(before.ranked!.coverage.disabledReason!, /off for this Connected Folder/);
  assert.equal(existsSync(connectedFolderIndexFile(root)), false);
  await turnOnFolderSearch(api.origin, connectedFolder.id);
  assert.ok((await api.actFacade.search(query)).ranked!.hits.length);
  const dirs = [root, join(base, "disconnected"), join(options.stateBase, "management")].map(connectedFolderIndexDir);
  for (const dir of dirs) {
    await mkdir(dir, { recursive: true });
    await writeFile(join(dir, "index.sqlite-wal"), "sidecar");
    await writeFile(join(dir, "index.sqlite-shm"), "sidecar");
  }
  await setting(false);
  const assertGone = () => assert.ok(dirs.every((dir) => !existsSync(dir)));
  assertGone();
  await api.close();
  api = await startLocalApi(options);
  const opened = t.mock.method(ConnectedFolderIndexStore, "open");
  const live = await api.actFacade.search(query);
  assert.ok(live.names.length && live.files.length);
  assert.match(live.ranked!.coverage.disabledReason!, /turned off/);
  assert.match((await api.actFacade.searchEverywhere({ query: "renewal" })).ranked.coverage.disabledReason!, /turned off/);
  const token = "act-token-for-index-tests-0123456789";
  const receipts = { append: async () => true, hasAccepted: async () => false, lookup: async () => ({ accepted: null, settled: null, rejected: null, journalSince: null }) };
  for (const scope of [["--everywhere"], ["--connected-folder", connectedFolder.id]]) {
    const request = createAmpleFileCliActRequest({ id: crypto.randomUUID(), argv: ["search", ...scope, "--query", "renewal", "--ranked"], cwd: base, actToken: token });
    const human = await executeAmpleFileCliActRequest(request, { version: "0.0.0", getActFacade: () => ({ facade: api.actFacade, token }), receipts });
    assert.equal(human.exitCode, 0, human.stderr);
    assert.match(human.stdout, /turned off/);
  }
  const folderUrl = api.origin + "/api/connected-folders/" + connectedFolder.id;
  for (const suffix of ["/index", "/search?q=renewal&ranked=1", "/search?similarTo=renewal.md", "/search?q=renewal&ranked=1&rankedOnly=1"]) {
    const response = await fetch(folderUrl + suffix);
    assert.equal(response.status, 200);
    assert.match(await response.text(), /turned off/);
  }
  assert.equal(opened.mock.callCount(), 0);
  await setting(true);
  assertGone();
  assert.ok((await api.actFacade.search(query)).ranked!.hits.length);
});

test("turning off drains a running pass and gates shown, changed, turn and recall triggers", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "index-drain-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  configureAmpleFileStateRoot(join(base, "state"));
  const folder = { id: "folder", connectedFolderRoot: join(base, "Folder") };
  await mkdir(folder.connectedFolderRoot);
  await writeFile(join(folder.connectedFolderRoot, "note.md"), "A renewal contract.");
  const active = Promise.withResolvers<void>();
  const closeReader = t.mock.fn();
  const embedder = { ...conceptEmbedder(), close: t.mock.fn(async () => {}), async embed(_inputs: EmbedderInput[], signal?: AbortSignal) {
    active.resolve();
    await new Promise<void>((resolve) => signal!.addEventListener("abort", () => resolve(), { once: true }));
    return [];
  } };
  const index = new ConnectedFolderIndexService({ preferences: optedInSearch([folder.id]), embedder, extract: { pdf: { available: () => true, read: async () => ({ outcome: "stopped" }), close: closeReader } }, resolve: async () => folder });
  t.after(() => index.close());
  const state = { connectedFolderIndex: index } as LocalApiState;
  const running = index.sync(folder);
  await active.promise;
  const agent = ampleFileAgentIndexScope();
  const queued = index.sync(agent);
  await index.forgetAll();
  await Promise.all([running, queued]);
  assert.equal(closeReader.mock.callCount(), 1);
  assert.equal(embedder.close.mock.callCount(), 1);
  const opened = t.mock.method(ConnectedFolderIndexStore, "open");
  for (const trigger of ["shown", "changed", "turn", "stale", "retry", "query"] as const) index.schedule(folder, trigger, 0);
  scheduleAmpleFileAgentChatIndex(state);
  const worker = createRecallToolHost(state, folder.id);
  const tool = createAmpleFileAgentRecallToolHost(state);
  for (const scope of ["folder", "tree"] as const) {
    const input = { scope, query: "renewal", limit: 2 };
    assert.match(presentRecallResult(input, await worker.recall(input)).coverage, /turned off/);
  }
  for (const scope of ["my-chats", "connected-folder", "everywhere"] as const) {
    const input = { scope, query: "renewal", limit: 2, connectedFolder: folder.id };
    assert.match(presentAgentRecallResult(input, await tool.recall(input)).coverage, /turned off/);
  }
  assert.equal(opened.mock.callCount(), 0);
  assert.equal(index.status(folder).running, false);
  for (const scope of [folder, agent]) assert.equal(existsSync(connectedFolderIndexDir(scope.connectedFolderRoot)), false);
});

test("indexing leaves an old system-only transcript and the window's Chat list cache untouched", async (t) => {
  const { root } = await sandbox(t);
  const chat = await createConversation(root, "Opened without a message");
  const path = join(root, ".amplefile", "conversations", chat.id + ".jsonl");
  const live = await createConversation(root, "In use");
  await appendMessage(root, live.id, { id: "one", role: "user", content: "hello", createdAt: "2025-01-01" });
  const original = await readFile(path);
  await utimes(path, new Date(0), new Date(0));
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.deepEqual(await readFile(path), original);
  assert.equal((await stat(path)).mtimeMs, 0);
  assert.equal(existsSync(join(connectedFolderStateDir(root), "conversation-index.json")), false);
  assert.equal(index.status(folder).chatMessages, 1);
});

test("a long Chat yields during indexing and keeps its 5,000-message cut on the next pass", async (t) => {
  const { root } = await sandbox(t);
  const dir = join(root, ".amplefile", "conversations");
  await mkdir(dir, { recursive: true });
  const path = join(dir, "chat-long.jsonl");
  const { open } = await import("node:fs/promises");
  const file = await open(path, "w");
  try {
    for (let start = 0; start < 5100; start += 100) {
      const lines = Array.from({ length: 100 }, (_, j) => {
        const id = start + j;
        return JSON.stringify({ id: String(id), role: "user", content: "renewal ledger ".repeat(145) + id, createdAt: "2025-01-01" });
      });
      await file.write(lines.join("\n") + "\n");
    }
  } finally { await file.close(); }
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  const rss = process.memoryUsage.rss();
  let peak = rss, longest = 0, last = performance.now();
  const measure = () => {
    const now = performance.now();
    longest = Math.max(longest, now - last);
    last = now;
    peak = Math.max(peak, process.memoryUsage.rss());
  };
  const sample = () => { measure(); pulse = setImmediate(sample); };
  let pulse = setImmediate(sample);
  try { await index.sync(folder); measure(); } finally { clearImmediate(pulse); }
  t.diagnostic(`${(await stat(path)).size} bytes, longest event-loop gap ${longest.toFixed(1)} ms, sampled peak RSS ${(peak / 2**20).toFixed(1)} MiB (+${((peak-rss) / 2**20).toFixed(1)} MiB)`);
  assert.ok(longest < 150, `longest gap ${longest} ms`);
  assert.ok(peak - rss < 128 * 2**20, `RSS grew by ${peak - rss} bytes`);
  for (const pass of [1, 2]) {
    if (pass === 2) await index.sync(folder);
    const status = index.status(folder);
    assert.equal(status.chatMessages, 5000);
    assert.equal(status.chatsComplete, false);
    assert.equal(status.wordsComplete, false);
  }
});

test("the Agent Chat index remembers a cut message and a cut byte budget without losing a whole final record", async (t) => {
  await sandbox(t);
  const root = ampleFileAgentRoot();
  const dir = join(root, ".amplefile", "conversations");
  await mkdir(dir, { recursive: true });
  const record = (id: string, content: string) => JSON.stringify({ id, content, role: "user", createdAt: "2025-01-01" });
  const folder = { id: ampleFileAgentScopeId, connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  const path = join(dir, "chat-parts.jsonl");
  await writeFile(path, record("long", "renewal ".repeat(14_000)));
  await index.sync(folder);
  await index.sync(folder);
  assert.equal(index.status(folder).chatMessages, 1);
  assert.equal(index.status(folder).chatsComplete, false);
  assert.equal((await recallConnectedFolder(root, "renewal")).hits.length, 1);
  const { open } = await import("node:fs/promises");
  const file = await open(path, "w");
  try {
    // Large JSON records, small searchable messages. The byte budget is reached before the message limit.
    const padding = " ".repeat(256 * 1024);
    for (let n = 0; n < 68; n++) await file.write(record(String(n), "small " + n) + padding + "\n");
  } finally { await file.close(); }
  await index.sync(folder);
  assert.equal(index.status(folder).chatMessages, 63);
  assert.equal(index.status(folder).chatsComplete, false);
  await writeFile(path, record("oversize", "x".repeat(600_000)) + "\n" + record("later", "sapphire"));
  await index.sync(folder);
  assert.equal(index.status(folder).chatMessages, 1);
  assert.equal(index.status(folder).chatsComplete, false);
  assert.equal((await recallConnectedFolder(root, "sapphire")).hits.length, 1);
});

test("schema 9 Chat rows acquire an identity once without rebuilding or re-embedding", async (t) => {
  const { root } = await sandbox(t);
  const chat = await createConversation(root, "History");
  await appendMessage(root, chat.id, { id: "first", role: "user", content: "renewal", createdAt: "2025-01-01" });
  const embedder = conceptEmbedder();
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, embedder);
  t.after(() => index.close());
  await index.sync(folder);
  const calls = embedder.calls;
  const path = connectedFolderIndexFile(root);
  const db = new DatabaseSync(path);
  t.after(() => db.close());
  const vectors = () => db.prepare("SELECT chunk_id, hex(encoded) AS bytes FROM vectors").all();
  const before = vectors();
  assert.ok(before.length);
  db.exec(`ALTER TABLE conversations DROP COLUMN identity; ALTER TABLE conversations DROP COLUMN truncated;
    ALTER TABLE conversations ADD COLUMN size INTEGER NOT NULL DEFAULT 0; ALTER TABLE conversations ADD COLUMN mtime_ms REAL NOT NULL DEFAULT 0;
    ALTER TABLE files DROP COLUMN identity; PRAGMA user_version = 9`);
  assert.equal(index.status(folder).files, null);
  assert.deepEqual((await recallConnectedFolder(root, "renewal")).hits, []);
  assert.ok(!db.prepare("PRAGMA table_info(conversations)").all().some(row => row.name === "identity"));
  await index.sync(folder);
  assert.ok(db.prepare("SELECT identity FROM conversations").get()?.identity);
  assert.deepEqual(vectors(), before);
  assert.equal(embedder.calls, calls);
});

test("a transcript replaced between write slices never certifies the old excerpts", async (t) => {
  const { root } = await sandbox(t);
  const chat = await createConversation(root, "Original");
  const file = join(root, ".amplefile", "conversations", chat.id + ".jsonl");
  const record = (content: string) => JSON.stringify({ id: "one", role: "user", content, createdAt: "2025-01-01" });
  await writeFile(file, record("topaz") + "\n" + " ".repeat(32 * 1024));
  await writeFile(file + ".new", record("onyx"));
  const { renameSync } = await import("node:fs");
  const original = ConnectedFolderIndexStore.prototype.putMessage;
  t.mock.method(ConnectedFolderIndexStore.prototype, "putMessage", function (this: ConnectedFolderIndexStore, ...args: Parameters<typeof original>) {
    original.apply(this, args);
    renameSync(file + ".new", file);
  }, { times: 1 });
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(index.status(folder).chatsComplete, false);
  assert.deepEqual((await recallConnectedFolder(root, "topaz")).hits, []);
  await index.sync(folder);
  assert.equal(index.status(folder).chatsComplete, true);
  assert.equal((await recallConnectedFolder(root, "onyx")).hits.length, 1);
});

test("a power change parks background work, preserves literal results and honors a person's pause", async (t) => {
  const { root } = await sandbox(t);
  const folder = { id: "power", name: "Power Sample", connectedFolderRoot: root };
  let low = false;
  let notify = () => {};
  const index = new ConnectedFolderIndexService({
    preferences: optedInSearch([folder.id]),
    embedder: conceptEmbedder(),
    extract: { pdf: null },
    resolve: async id => id === folder.id ? folder : null,
    power: { read: async () => low, subscribe: callback => { notify = callback; return () => {}; } },
  });
  try {
    await writeFile(join(root, "Supplies.txt"), "The kitchen needs flour for bread.");
    await writeFile(join(root, "Menu.txt"), "Banana recipes include baked fruit.");
    await index.sync(folder);
    low = true;
    notify();
    await new Promise<void>(resolve => setImmediate(resolve));
    await writeFile(join(root, "Arrival.txt"), "The survey has arrived.");
    index.schedule(folder, "changed", 0);
    assert.equal(index.status(folder).pausedFor, "battery");
    const saved = await index.recall(folder, "flour", { exact: true });
    assert.deepEqual(saved.hits.map(hit => [hit.source === "file" && hit.path, hit.reasons]), [["Supplies.txt", ["lexical"]]]);
    assert.equal(index.status(folder).files?.indexed, 2);
    await index.configure(folder, { mode: "paused" });
    low = false;
    notify();
    await new Promise<void>(resolve => setImmediate(resolve));
    assert.equal(index.status(folder).pausedFor, "person");
    assert.equal(index.status(folder).files?.indexed, 2);
    await index.configure(folder, { mode: "on" });
    await index.sync(folder);
    assert.equal(index.status(folder).files?.indexed, 3);
  } finally { await index.close(); }
});

test("Unicode text discovery uses signatures and byte patterns across file kinds and rejects malformed or ambiguous binary", async t => {
  const { root } = await sandbox(t);
  const text = "Heading\r\nOrchard 🍎 and 漢字\r\n";
  const wide = Buffer.from(text, "utf16le");
  const little = Buffer.from([0xff, 0xfe]), big = Buffer.from([0xfe, 0xff]);
  for (const [name, bytes, expected] of [
    ["utf8.md", Buffer.from("\uFEFF" + text), true],
    ["marked.csv", Buffer.concat([little, wide]), true], ["marked.tsv", Buffer.concat([big, Buffer.from(wide).swap16()]), true],
    ["unknown.myexport", wide, true], ["flipped", Buffer.from(wide).swap16(), true],
    ["broken.log", Buffer.concat([little, wide, Buffer.from([0x42])]), false],
    ["surrogate.txt", Buffer.concat([little, Buffer.from([0x00, 0xdc])]), false],
    ["utf32.csv", Buffer.from([0xff, 0xfe, 0, 0, 65, 0, 0, 0]), false],
    ["marked-binary.csv", Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.alloc(100, 1)]), false],
    ["padding.bin", Buffer.alloc(128), false], ["controls.csv", Buffer.concat([little, Buffer.from([2, 0])]), false],
  ] as const) {
    const file = join(root, name);
    await writeFile(file, bytes);
    const result = await extractIndexableFile(root, name, await stat(file));
    assert.equal(result.status, expected ? "indexed" : "binary", name);
    if (result.status === "indexed") assert.ok(result.chunks.some(c => c.text.includes("Orchard 🍎 and 漢字")), name);
  }
});

test("ranked search detects replacement and in-place edits with preserved size and modification time", async t => {
  const { root } = await sandbox(t);
  const folder = { id: "lab", connectedFolderRoot: root };
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  const path = join(root, "invoice.txt");
  const timestamp = new Date("2026-11-20T12:00:00Z");
  await writeFile(path, "invoice approved");
  await utimes(path, timestamp, timestamp);
  await index.sync(folder);

  for (const [original, next, replace] of [["approved", "rejected", true], ["rejected", "deferred", false]] as const) {
    const target = replace ? join(root, "replacement") : path;
    await writeFile(target, "invoice " + next);
    await utimes(target, timestamp, timestamp);
    if (replace) await rename(target, path);
    const find = async (word: string) => (await recallConnectedFolder(root, word, { exact: true })).hits;
    assert.equal((await find(original))[0]?.fresh, false);
    const stalePaths: string[] = [];
    await assert.rejects(recallConnectedFolder(root, "", { similarTo: "invoice.txt", onStale: path => stalePaths.push(path) }), /not indexed yet/);
    assert.deepEqual(stalePaths, ["invoice.txt"]);
    await index.sync(folder);
    assert.deepEqual(await find(original), []);
    assert.equal((await find(next))[0]?.fresh, true);
  }
});

test("a schema 15 index revalidates unchanged timestamps after reopening", async t => {
  const { root } = await sandbox(t);
  const folder = { id: "space-00000000000000a2", connectedFolderRoot: root };
  const original = service(folder, noEmbedder);
  const path = join(root, "decision.txt");
  const timestamp = new Date("2026-11-20T12:00:00Z");
  await writeFile(path, "invoice approved");
  await utimes(path, timestamp, timestamp);
  try { await original.sync(folder); } finally { await original.close(); }
  const legacy = new DatabaseSync(connectedFolderIndexFile(root));
  try { legacy.exec("ALTER TABLE files DROP COLUMN identity; PRAGMA user_version = 15"); } finally { legacy.close(); }
  await writeFile(path, "invoice rejected");
  await utimes(path, timestamp, timestamp);
  const index = service(folder, noEmbedder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal((await recallConnectedFolder(root, "rejected", { exact: true })).hits[0]?.fresh, true);
  assert.deepEqual((await recallConnectedFolder(root, "approved", { exact: true })).hits, []);
});

test("a Connected Folder starts off and ignores passive, sync and recall triggers until it opts in", async t => {
  const { root } = await sandbox(t);
  const folder = { id: "opt-in", connectedFolderRoot: root };
  await writeFile(join(root, "invoice.txt"), "An invoice from the garden store.");
  const index = new ConnectedFolderIndexService({ embedder: noEmbedder, extract: { pdf: null }, resolve: async () => folder });
  t.after(() => index.close());
  await index.follow([folder]);
  for (const reason of ["shown", "changed", "turn", "query"] as const) index.schedule(folder, reason, 0);
  await index.sync(folder);
  assert.equal(index.status(folder).mode, "off");
  assert.equal(index.status(folder).running, false);
  const ranked = await index.recall(folder, "invoice");
  assert.match(ranked.coverage.disabledReason!, /off for this Connected Folder/);
  assert.deepEqual(ranked.hits, []);
  assert.equal(existsSync(connectedFolderIndexFile(root)), false);
  await index.configure(folder, { mode: "on" });
  await index.sync(folder);
  assert.equal(index.status(folder).mode, "on");
  assert.ok((await index.recall(folder, "invoice")).hits.length);
});

test("explicit folder opt-ins survive completed work and restart; legacy background work never opts a folder in", async t => {
  const { base } = await sandbox(t);
  const file = join(base, "smart-search.json");
  await writeFile(file, JSON.stringify({ automatic: { mode: "on", pictures: true, dirty: true },
    explicit: { mode: "on", pictures: true, dirty: false }, paused: { mode: "paused", pictures: true }, textOnly: { mode: "on", pictures: false }, off: { mode: "off", pictures: false } }));
  const preferences = new SearchPreferences(file);
  for (const id of ["new", "automatic", "off"]) assert.equal(preferences.get(id).mode, "off");
  assert.equal(preferences.get(ampleFileAgentScopeId).mode, "on");
  assert.equal(preferences.get("paused").mode, "paused");
  assert.equal(preferences.get("explicit").mode, "on");
  assert.deepEqual(preferences.get("textOnly"), { mode: "on", pictures: false, dirty: false });
  preferences.set("new", { mode: "on", dirty: true });
  preferences.set("new", { dirty: false });
  const reopened = new SearchPreferences(file);
  assert.equal(reopened.get("new").mode, "on");
  assert.equal(reopened.get("another").mode, "off");
  assert.equal(reopened.get("automatic").mode, "off");
  reopened.set("new", { mode: "off" });
  assert.equal(new SearchPreferences(file).get("new").mode, "off");
});
