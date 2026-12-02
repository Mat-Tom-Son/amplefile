import { optedInSearch } from "./support/search-preferences.js";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmod, mkdir, mkdtemp, readFile, rm, stat, truncate, utimes, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";

import { coverageLine } from "../src/local/agent/recall-tool.js";
import { noEmbedder } from "../src/local/index/embedder.js";
import { nodeIndexWorkerLauncher, type IndexWorkerLauncher, type IndexWorkerProcess } from "../src/local/index/index-worker-process.js";
import { ConnectedFolderIndexService } from "../src/local/index/indexer.js";
import { IndexReader, type IndexPdfReader, type PdfReadOutcome } from "../src/local/index/reader.js";
import { indexReaderBounds } from "../src/local/index/reader-contract.js";
import { connectedFolderIndexSchemaVersion, ConnectedFolderIndexStore, connectedFolderIndexDir, connectedFolderIndexFile } from "../src/local/index/store.js";
import { configureAmpleFileStateRoot } from "../src/local/state-paths.js";

/** A one-font PDF with one line of text per page; `locked` adds a password no one knows; a `null` page is one PDF.js cannot read. */
function pdf(pages: Array<string | null>, options: { locked?: boolean; missingPage?: number } = {}): Buffer {
  const objects: string[] = [];
  const add = (value: string) => { objects.push(value); return objects.length; };
  const catalog = add(""); const pagesObject = add(""); const font = add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
  const kids: number[] = [];
  for (const text of pages) {
    const filter = text === null ? " /Filter [(Unreadable)]" : "";
    const stream = `BT /F1 12 Tf 72 720 Td (${text}) Tj ET`;
    const content = add(`<< /Length ${stream.length}${filter} >>\nstream\n${stream}\nendstream`);
    kids.push(add(`<< /Type /Page /Parent ${pagesObject} 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 ${font} 0 R >> >> /Contents ${content} 0 R >>`));
  }
  objects[catalog - 1] = `<< /Type /Catalog /Pages ${pagesObject} 0 R >>`;
  objects[pagesObject - 1] = `<< /Type /Pages /Kids [${kids.map((kid) => `${kid} 0 R`).join(" ")}] /Count ${kids.length} >>`;
  if (options.missingPage) objects[kids[options.missingPage - 1]! - 1] = "null";
  const encrypt = options.locked ? add(`<< /Filter /Standard /V 1 /R 2 /O <${"ab".repeat(32)}> /U <${"cd".repeat(32)}> /P -4 >>`) : 0;
  let out = "%PDF-1.4\n";
  const offsets: number[] = [];
  objects.forEach((object, index) => { offsets.push(out.length); out += `${index + 1} 0 obj\n${object}\nendobj\n`; });
  const xref = out.length;
  out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((value) => `${String(value).padStart(10, "0")} 00000 n \n`).join("")}`;
  out += `trailer\n<< /Size ${objects.length + 1} /Root ${catalog} 0 R${encrypt ? ` /Encrypt ${encrypt} 0 R /ID [<${"01".repeat(16)}> <${"01".repeat(16)}>]` : ""} >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(out, "latin1");
}

/** A reader process played by the test: it answers what the test says, and ends when killed. */
class FakeProcess implements IndexWorkerProcess {
  killed = false;
  readonly sent: unknown[] = [];
  #message: ((message: unknown) => void) | null = null;
  #exit: ((code: number | null) => void) | null = null;
  constructor(readonly request: (process: FakeProcess) => void) {}
  send(message: unknown): void { this.sent.push(message); this.request(this); }
  onMessage(listener: (message: unknown) => void): void { this.#message = listener; }
  onExit(listener: (code: number | null) => void): void { this.#exit = listener; }
  kill(): void {
    if (this.killed) return;
    this.killed = true;
    queueMicrotask(() => this.#exit?.(null));
  }
  answer(message: unknown): void { queueMicrotask(() => this.#message?.(message)); }
}

function fakeLauncher(start: (process: FakeProcess) => void, requests: Array<(process: FakeProcess) => void>): { launcher: IndexWorkerLauncher; launched: FakeProcess[] } {
  const launched: FakeProcess[] = [];
  const launcher: IndexWorkerLauncher = () => {
    const process = new FakeProcess((self) => requests.shift()!(self));
    launched.push(process);
    setImmediate(() => start(process));
    return process;
  };
  return { launcher, launched };
}

const bytes = Buffer.from("%PDF-1.4");

test("the reader's outcomes: an answer keeps the process, and anything abnormal ends it", async () => {
  const requests: Array<(process: FakeProcess) => void> = [];
  const { launcher, launched } = fakeLauncher((process) => process.answer({ type: "ready" }), requests);
  const reader = new IndexReader({ launcher, requestMs: 200, idleMs: 60_000 });
  requests.push((process) => process.answer({ type: "read", pageCount: 3, pages: ["one", "two"], truncated: false }));
  requests.push((process) => process.answer({ type: "read", pageCount: 3, pages: ["three"], truncated: false }));
  assert.deepEqual(await reader.read(bytes), { outcome: "read", pages: ["one", "two", "three"], truncated: false }, "a batch that stops short is followed by the next");
  assert.deepEqual(launched[0]!.sent.map((message) => (message as { from: number }).from), [1, 3]);
  requests.push((process) => process.answer({ type: "not-read", reason: "locked" }));
  assert.deepEqual(await reader.read(bytes), { outcome: "not-read", reason: "locked" });
  requests.push((process) => process.answer({ type: "not-read", reason: "damaged" }));
  assert.deepEqual(await reader.read(bytes), { outcome: "not-read", reason: "damaged" });
  assert.equal(launched.length, 1, "answers keep the one process for the next request");
  // A malformed answer: a reason off the closed list, or text past the bounds.
  for (const message of [
    { type: "not-read", reason: "could not open /Users/someone/secret.pdf" },
    { type: "read", pageCount: 1, pages: [42], truncated: false },
    { type: "read", pageCount: 900, pages: Array.from({ length: indexReaderBounds.maxPdfPages + 1 }, () => ""), truncated: true },
    { type: "ready" },
  ]) {
    // Each failed batch goes to a new process; two in a row with nothing read leave the PDF not read.
    requests.push((process) => process.answer(message), (process) => process.answer(message));
    assert.deepEqual(await reader.read(bytes), { outcome: "not-read", reason: "reader-ended" }, JSON.stringify(message).slice(0, 80));
    assert.equal(launched.at(-1)!.killed, true, "and the process is ended");
  }
  requests.push((process) => process.kill(), (process) => process.kill());
  assert.deepEqual(await reader.read(bytes), { outcome: "not-read", reason: "reader-ended" }, "a process that ends mid-request");
  requests.push(() => undefined, () => undefined);
  assert.deepEqual(await reader.read(bytes), { outcome: "not-read", reason: "timed-out" }, "a request past its deadline");
  assert.equal(launched.at(-1)!.killed, true);
  const controller = new AbortController();
  requests.push(() => controller.abort());
  assert.deepEqual(await reader.read(bytes, controller.signal), { outcome: "stopped" }, "an outside stop");
  assert.equal(launched.at(-1)!.killed, true);
  assert.equal(launched.length, 13, "each abnormal end took its process; every next request got a new one");
  assert.equal(reader.available(), true, "none of that was a failed start");
  reader.close();
});

test("a fresh read ends the running reader first; a send that throws is the reader ending", async () => {
  const requests: Array<(process: FakeProcess) => void> = [];
  const { launcher, launched } = fakeLauncher((process) => process.answer({ type: "ready" }), requests);
  const reader = new IndexReader({ launcher, requestMs: 200, idleMs: 60_000 });
  const page = (process: FakeProcess) => process.answer({ type: "read", pageCount: 1, pages: ["one"], truncated: false });
  requests.push(page, page);
  await reader.read(bytes);
  await reader.read(bytes);
  assert.equal(launched.length, 1);
  requests.push(page);
  assert.equal((await reader.read(bytes, undefined, { fresh: true })).outcome, "read");
  assert.equal(launched.length, 2, "a confirming try is read by a new reader");
  assert.equal(launched[0]!.killed, true, "the one that read other files is ended");
  // The process went just before the message: its send throws.
  requests.push(() => { throw new Error("process is not running"); }, () => { throw new Error("process is not running"); });
  assert.deepEqual(await reader.read(bytes), { outcome: "not-read", reason: "reader-ended" });
  assert.equal(launched[1]!.killed, true);
  requests.push(page);
  assert.equal((await reader.read(bytes)).outcome, "read", "and the next request gets a new process");
  assert.equal(launched.length, 4);
  reader.close();
});

test("two starts that fail in a row make the reader unavailable until the next launch; a good start resets the count", async () => {
  const starts = ["exit", "ready", "ready", "exit", "silent"];
  const requests: Array<(process: FakeProcess) => void> = [(process) => process.kill(), (process) => process.kill()];
  const { launcher, launched } = fakeLauncher((process) => {
    const start = starts.shift();
    if (start === "ready") process.answer({ type: "ready" });
    else if (start === "exit") process.kill();
  }, requests);
  const reader = new IndexReader({ launcher, requestMs: 200 });
  assert.deepEqual(await reader.read(bytes), { outcome: "unavailable" }, "a failed start is never the file's");
  assert.equal(reader.available(), true, "one failed start is not enough");
  assert.deepEqual(await reader.read(bytes), { outcome: "not-read", reason: "reader-ended" }, "after a good start, a failure is the file's");
  assert.deepEqual(await reader.read(bytes), { outcome: "unavailable" });
  assert.equal(reader.available(), true, "the good start between reset the count");
  assert.deepEqual(await reader.read(bytes), { outcome: "unavailable" }, "a start that never says ready");
  assert.equal(reader.available(), false);
  assert.deepEqual(await reader.read(bytes), { outcome: "unavailable" });
  assert.equal(launched.length, 5, "an unavailable reader is not started again");
  reader.close();
});

test("PDF.js in the reader process reads page text, says damaged and locked, and the process idles out", async () => {
  let exits = 0;
  const launcher: IndexWorkerLauncher = (entry, options) => {
    const process = nodeIndexWorkerLauncher(entry, options);
    process.onExit(() => { exits++; });
    return process;
  };
  const reader = new IndexReader({ launcher, idleMs: 300 });
  assert.deepEqual(await reader.read(pdf(["Henderson renewal contract", "Banana bread"])), { outcome: "read", pages: ["Henderson renewal contract", "Banana bread"], truncated: false });
  assert.deepEqual(await reader.read(Buffer.from("not a PDF at all")), { outcome: "not-read", reason: "damaged" });
  assert.deepEqual(await reader.read(pdf(["Secret"], { locked: true })), { outcome: "not-read", reason: "locked" });
  assert.equal(exits, 0, "one process served all three");
  await new Promise((resolve) => setTimeout(resolve, 1_000));
  assert.equal(exits, 1, "an idle reader ends");
  reader.close();
});

test("a reader past its heap limit ends, and the request is reader-ended", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-reader-heap-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  const entry = join(base, "hungry.mjs");
  await writeFile(entry, `process.on("message", () => { const kept = []; for (;;) kept.push(new Array(100_000).fill(Math.random())); });
process.on("disconnect", () => process.exit(0));
process.send({ type: "ready" });
`);
  const reader = new IndexReader({ entry, heapMb: 32, requestMs: 30_000 });
  const started = performance.now();
  assert.deepEqual(await reader.read(bytes), { outcome: "not-read", reason: "reader-ended" });
  assert.ok(performance.now() - started < 20_000, "ended by its heap limit, not the deadline");
  reader.close();
});

test("the reader process ends with the app, even one that dies", { skip: process.platform === "win32" ? "uses pgrep" : false }, async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-reader-host-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  const script = join(base, "host.mts");
  await writeFile(script, `
const { execFileSync } = await import("node:child_process");
const { IndexReader } = await import(${JSON.stringify(join(process.cwd(), "src/local/index/reader.ts"))});
const reader = new IndexReader({ idleMs: 60_000 });
await reader.read(Buffer.from("not a PDF"));
console.log(execFileSync("/usr/bin/pgrep", ["-P", String(process.pid), "-f", "reader-process"]).toString().trim());
process.kill(process.pid, "SIGKILL");
`);
  const run = spawnSync(process.execPath, ["--import", "tsx", script], { encoding: "utf8" });
  const pid = Number(run.stdout.trim());
  assert.ok(pid > 0, run.stderr.slice(0, 300));
  const gone = () => { try { process.kill(pid, 0); return false; } catch { return true; } };
  for (let wait = 0; wait < 50 && !gone(); wait++) await new Promise((resolve) => setTimeout(resolve, 100));
  assert.equal(gone(), true, "no orphan");
});

// ---------------------------------------------------------------------------
// The indexer's rules for what the reader says (rule 1)

async function sandbox(t: { after: (fn: () => Promise<void>) => void }) {
  const base = await mkdtemp(join(tmpdir(), "amplefile-reader-index-"));
  t.after(() => rm(base, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 }));
  const root = join(base, "folder");
  await mkdir(root, { recursive: true });
  configureAmpleFileStateRoot(join(base, "state"));
  return { root, folder: { id: "space-00000000000000a1", connectedFolderRoot: root } };
}

/** A PDF reader that answers from a list, and counts its reads. */
function scripted(outcomes: PdfReadOutcome[], options: { available?: () => boolean } = {}): IndexPdfReader & { reads: number; fresh: boolean[] } {
  const reader = {
    reads: 0,
    fresh: [] as boolean[],
    available: options.available ?? (() => true),
    close: () => undefined,
    read: async (_bytes: Uint8Array, _signal?: AbortSignal, read: { fresh?: boolean } = {}) => {
      reader.reads++;
      reader.fresh.push(read.fresh === true);
      return outcomes.shift() ?? { outcome: "read", pages: ["Fine now."], truncated: false };
    },
  };
  return reader as IndexPdfReader & { reads: number; fresh: boolean[] };
}

function indexWith(folder: { id: string; connectedFolderRoot: string }, pdfReader: IndexPdfReader | null) {
  return new ConnectedFolderIndexService({
    preferences: optedInSearch([folder.id]),
    embedder: noEmbedder,
    resolve: async (id) => id === folder.id ? folder : null,
    delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 },
    extract: { pdf: pdfReader },
  });
}

function row(root: string, path: string) {
  const store = ConnectedFolderIndexStore.open(root)!;
  try { return store.getFile(path)!; } finally { store.close(); }
}

test("a possibly collateral failure gets one confirming try; a recorded one waits for new bytes or a new reader", async (t) => {
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "slow.pdf"), "%PDF-1.4 slow");
  const reader = scripted([{ outcome: "not-read", reason: "timed-out" }, { outcome: "not-read", reason: "reader-ended" }]);
  const index = indexWith(folder, reader);
  t.after(() => index.close());
  await index.sync(folder);
  assert.deepEqual([row(root, "slow.pdf").status, row(root, "slow.pdf").readerTries], ["pending", 1], "the first time it is not recorded");
  await index.sync(folder);
  assert.equal(reader.reads, 2, "a later pass tries once more");
  assert.deepEqual(reader.fresh, [false, true], "and the confirming try asks for a fresh reader");
  assert.deepEqual([row(root, "slow.pdf").status, row(root, "slow.pdf").reason, row(root, "slow.pdf").readerTries], ["unreadable", "reader-ended", 2]);
  assert.deepEqual(index.status(folder).pdfsNotRead, { "reader-ended": 1 });
  await index.sync(folder);
  // The same bytes with a new modification time are hashed, not handed to the reader.
  await utimes(join(root, "slow.pdf"), new Date(), new Date(Date.now() + 5_000));
  await index.sync(folder);
  assert.equal(reader.reads, 2, "neither a pass nor a touch reads the same bytes again");
  assert.equal(row(root, "slow.pdf").status, "unreadable");
  // A reader version other than the one that recorded it reads it again.
  const store = ConnectedFolderIndexStore.open(root)!;
  store.putFile({ ...store.getFile("slow.pdf")!, readerVersion: 0 });
  store.close();
  await index.sync(folder);
  assert.equal(reader.reads, 3);
  assert.equal(row(root, "slow.pdf").status, "indexed");
});

test("damaged and locked are recorded at once until the bytes change; a stop and an unavailable reader record nothing", async (t) => {
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "broken.pdf"), "%PDF-1.4 broken");
  const reader = scripted([{ outcome: "not-read", reason: "damaged" }]);
  const index = indexWith(folder, reader);
  t.after(() => index.close());
  await index.sync(folder);
  assert.deepEqual([row(root, "broken.pdf").status, row(root, "broken.pdf").reason], ["unreadable", "damaged"]);
  await index.sync(folder);
  assert.equal(reader.reads, 1);
  await writeFile(join(root, "broken.pdf"), "%PDF-1.4 mended");
  await index.sync(folder);
  assert.equal(reader.reads, 2);
  assert.equal(row(root, "broken.pdf").status, "indexed");
  // Past the size bound: not read, and said so.
  await writeFile(join(root, "huge.pdf"), "");
  await truncate(join(root, "huge.pdf"), indexReaderBounds.maxPdfBytes + 1);
  await index.sync(folder);
  assert.equal(row(root, "huge.pdf").status, "too-large");
  assert.equal(reader.reads, 2);

  // A stop mid-read: nothing recorded, still pending, read on the next pass.
  const stopping: IndexPdfReader = {
    available: () => true, close: () => undefined,
    read: (_bytes, signal) => new Promise((resolve) => signal!.addEventListener("abort", () => resolve({ outcome: "stopped" }), { once: true })),
  };
  await writeFile(join(root, "stopped.pdf"), "%PDF-1.4 stopped");
  const stopped = indexWith(folder, stopping);
  t.after(() => stopped.close());
  void stopped.sync(folder);
  await new Promise((resolve) => setTimeout(resolve, 200));
  await stopped.quiesce([folder.id]);
  assert.deepEqual([row(root, "stopped.pdf").status, row(root, "stopped.pdf").reason, row(root, "stopped.pdf").readerTries], ["pending", null, 0]);

  // An unavailable reader: nothing recorded, the PDF waits, and the index says why.
  const unavailable = indexWith(folder, scripted([], { available: () => false }));
  t.after(() => unavailable.close());
  await unavailable.sync(folder);
  const status = unavailable.status(folder);
  assert.equal(row(root, "stopped.pdf").status, "pending");
  assert.equal(status.pdfReader, "unavailable");
  assert.equal(status.wordsComplete, false);
  const result = await unavailable.recall(folder, "mended", { refresh: "background" });
  assert.equal(result.coverage.pdfReader, "unavailable", "a query's coverage says so too");
});

test("coverage words name each reason and an unavailable reader", () => {
  const files = { indexed: 4, pending: 1, "not-downloaded": 0, binary: 0, "too-large": 1, unsupported: 0, unreadable: 3 };
  const across = {
    query: "q", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 },
    coverage: { complete: false, folders: { complete: 0, wordsOnly: 0, partial: 1, notIndexed: 0, failed: 0 }, files, pdfsNotRead: { locked: 2, "timed-out": 1 }, pdfReader: "unavailable", ranking: "lexical", staleHits: 0, running: false },
  };
  const line = coverageLine("folder", across as never);
  assert.match(line, /2 PDFs need a password/);
  assert.match(line, /1 PDF took too long to read/);
  assert.match(line, /the PDF reader could not start/);
  assert.doesNotMatch(line, /\d+ unreadable/, "every unreadable file here is a PDF said by its reason");
});

test("a failed open preserves a PDF's recorded hash, reader version, reason and tries", { skip: process.getuid?.() === 0 }, async (t) => {
  const { root, folder } = await sandbox(t);
  const path = join(root, "slow.pdf");
  await writeFile(path, "%PDF same bytes");
  const reader = scripted([{ outcome: "not-read", reason: "timed-out" }, { outcome: "not-read", reason: "timed-out" }]);
  const index = indexWith(folder, reader);
  t.after(() => index.close());
  await index.sync(folder);
  await index.sync(folder);
  const outcome = () => {
    const { sha256, reason, readerVersion, readerTries } = row(root, "slow.pdf");
    return { sha256, reason, readerVersion, readerTries };
  };
  const recorded = outcome();
  await utimes(path, new Date(), new Date(Date.now() + 5_000));
  await chmod(path, 0);
  await index.sync(folder);
  assert.deepEqual(outcome(), recorded);
  assert.equal(index.status(folder).files?.unreadable, 1);
  assert.equal(index.status(folder).pdfsNotRead?.["timed-out"], undefined, "the current bytes could not be checked");
  await chmod(path, 0o600);
  const relaunched = indexWith(folder, reader);
  t.after(() => relaunched.close());
  await relaunched.sync(folder);
  assert.equal(reader.reads, 2);
  assert.equal(relaunched.status(folder).pdfsNotRead?.["timed-out"], 1);
});

function legacySchema(db: DatabaseSync, version: 7 | 8) {
  db.exec(`ALTER TABLE conversations DROP COLUMN identity;
    ALTER TABLE conversations DROP COLUMN truncated;
    ALTER TABLE conversations ADD COLUMN size INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE conversations ADD COLUMN mtime_ms REAL NOT NULL DEFAULT 0;
    ALTER TABLE files RENAME COLUMN unfinished_reads TO crashes;
    ALTER TABLE files ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE files ADD COLUMN retry_after REAL;
    ALTER TABLE files ADD COLUMN attempt_launch INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE files ADD COLUMN slow_retries INTEGER NOT NULL DEFAULT 0;
    DROP TABLE embedding_tries;
    CREATE TABLE embed_strikes (chunk_id INTEGER NOT NULL, embedder TEXT NOT NULL, strikes INTEGER NOT NULL, pass INTEGER NOT NULL,
      retry_after REAL, slow_retries INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(chunk_id, embedder)) WITHOUT ROWID;
    UPDATE files SET sha256 = substr(sha256, 1, 64);
    UPDATE contents SET sha256 = substr(sha256, 1, 64);
    UPDATE chunks SET sha256 = substr(sha256, 1, 64);
    ALTER TABLE files DROP COLUMN identity;
    PRAGMA user_version = ${version}`);
  if (version === 7) db.exec("ALTER TABLE files DROP COLUMN reader_version; ALTER TABLE files DROP COLUMN reader_tries");
}

test("schema 8 retry state migrates in place with the same FTS rows and vector bytes", async (t) => {
  const { root, folder } = await sandbox(t);
  for (const path of ["one.md", "two.md", "three.md"]) await writeFile(join(root, path), path + " renewal");
  const index = indexWith(folder, null);
  t.after(() => index.close());
  await index.sync(folder);
  let store = ConnectedFolderIndexStore.open(root)!;
  const [one, two, three] = store.chunksToEmbed("model", 3);
  store.putVector(one!.chunkId, "model", new Float32Array([1, 0]));
  store.putVector(two!.chunkId, "model", null);
  const hits = store.lexical('"renewal"', 3);
  store.close();
  const file = connectedFolderIndexFile(root);
  const inode = (await stat(file)).ino;
  const db = new DatabaseSync(file);
  legacySchema(db, 8);
  const vectors = db.prepare("SELECT chunk_id, hex(encoded) AS bytes FROM vectors ORDER BY chunk_id").all();
  db.exec(`INSERT INTO embed_strikes VALUES (${two!.chunkId}, 'model', 0, 9, 1, 1), (${three!.chunkId}, 'model', 1, 9, NULL, 0);
    INSERT INTO meta VALUES ('launch','4'), ('embedPass','9'), ('embedHoldPasses','2'), ('embedHoldUntil','80000');
    UPDATE files SET status='pending', attempts=1, retry_after=90000 WHERE path='one.md';
    UPDATE files SET status='unreadable', reason='stopped-the-app', crashes=5 WHERE path='two.md'`);
  db.close();
  store = ConnectedFolderIndexStore.open(root)!;
  assert.equal((await stat(file)).ino, inode);
  assert.deepEqual(store.lexical('"renewal"', 3), hits);
  assert.equal(store.getFile("one.md")?.status, "read-failed");
  assert.equal(store.getFile("two.md")?.unfinishedReads, 2);
  assert.deepEqual(store.chunksToEmbed("model", 3), [three]);
  store.recordHelperEnding(three!.chunkId, "model");
  assert.deepEqual(store.chunksToEmbed("model", 3), []);
  store.close();
  const after = new DatabaseSync(file);
  assert.deepEqual(after.prepare("SELECT chunk_id, hex(encoded) AS bytes FROM vectors WHERE chunk_id <> ? ORDER BY chunk_id").all(three!.chunkId), vectors);
  assert.deepEqual(after.prepare("SELECT key FROM meta WHERE key IN ('launch','embedPass','embedHoldPasses','embedHoldUntil')").all(), []);
  assert.equal(after.prepare("PRAGMA user_version").get()?.user_version, connectedFolderIndexSchemaVersion);
  after.close();
});

test("a version-7 index is migrated in place: PDFs are checked for scanned pages, and other text is preserved", async (t) => {
  const { root, folder } = await sandbox(t);
  for (const name of ["failed.pdf", "kept.pdf", "crashed.PDF", "notes.md"]) await writeFile(join(root, name), `${name} text\n`);
  const reader = scripted([]);
  const first = indexWith(folder, scripted([]));
  await first.sync(folder);
  await first.close();
  let store = ConnectedFolderIndexStore.open(root)!;
  const chunks = store.countChunks();
  store.close();
  const raw = new DatabaseSync(connectedFolderIndexFile(root));
  legacySchema(raw, 7);
  raw.exec(`UPDATE files SET status='unreadable', reason='failed', attempts=3, slow_retries=1, retry_after=90000 WHERE path='failed.pdf';
    UPDATE files SET status='unreadable', reason='stopped-the-app', crashes=5 WHERE path='crashed.PDF'`);
  raw.close();
  store = ConnectedFolderIndexStore.open(root)!;
  assert.equal(store.countChunks(), chunks, "nothing is rebuilt");
  assert.deepEqual([store.getFile("failed.pdf")!.status, store.getFile("failed.pdf")!.reason], ["pending", null]);
  assert.deepEqual([store.getFile("crashed.PDF")!.status, store.getFile("crashed.PDF")!.unfinishedReads], ["pending", 0]);
  assert.equal(store.getFile("kept.pdf")!.status, "pending");
  store.close();
  const index = indexWith(folder, reader);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(reader.reads, 3, "PDFs are checked for image-only pages and other content is preserved");
  assert.equal(row(root, "failed.pdf").status, "indexed");
  const version = new DatabaseSync(connectedFolderIndexFile(root));
  assert.equal((version.prepare("PRAGMA user_version").get() as { user_version: number }).user_version, connectedFolderIndexSchemaVersion);
  version.close();
});

test("PDFs left pending schedule nothing, and the words never say indexing is under way", async (t) => {
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "notes.md"), "Plain notes.\n");
  await writeFile(join(root, "slow.pdf"), "%PDF-1.4 slow");
  // A PDF awaiting its confirming try.
  const confirming = indexWith(folder, scripted([{ outcome: "not-read", reason: "timed-out" }]));
  t.after(() => confirming.close());
  await confirming.sync(folder);
  let status = confirming.status(folder);
  assert.deepEqual([status.files?.pending, status.running, status.scheduled], [1, false, false], "nothing is scheduled for it: the next pass, from any trigger, reads it");
  assert.equal(status.pdfReader, undefined);
  // Info's words, loaded as the window's tests load them: no styles, icons as stand-ins.
  const { createRequire, registerHooks } = await import("node:module");
  const icons = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/u.test(name));
  const hook = registerHooks({
    resolve: (specifier, context, next) => /\.css$/u.test(specifier) ? { url: "test:reader-css", shortCircuit: true }
      : specifier === "@fluentui/react-icons" ? { url: "test:reader-icons", shortCircuit: true } : next(specifier, context),
    load: (url, context, next) => url === "test:reader-css" ? { format: "module", source: "export default '';", shortCircuit: true }
      : url === "test:reader-icons" ? { format: "module", source: icons.map((name) => `export const ${name}=()=>null;`).join("\n"), shortCircuit: true } : next(url, context),
  });
  t.after(() => hook.deregister());
  const { indexStatusText } = await import("../web-local/src/components/file-manager/ConnectedFolderIndex.tsx");
  assert.deepEqual(indexStatusText(status), { summary: "1 of 2 files indexed", reasons: ["1 waiting to be indexed", "Ranked by words only: ranking by meaning is turned off"] });
  await confirming.close();

  // Any PDF while the reader is unavailable.
  const unavailable = indexWith(folder, scripted([], { available: () => false }));
  t.after(() => unavailable.close());
  await unavailable.sync(folder);
  status = unavailable.status(folder);
  assert.deepEqual([status.files?.pending, status.running, status.scheduled, status.pdfReader], [1, false, false, "unavailable"]);
  assert.deepEqual(indexStatusText(status)?.summary, "1 of 2 files indexed", "Info's summary is the count, not Indexing…");
  assert.ok(indexStatusText(status)?.reasons.includes("PDFs are not read: the PDF reader could not start, and is tried again when AmpleFile next opens"));
  const ranked = await unavailable.recall(folder, "notes", { refresh: "background" });
  const across = {
    query: "notes", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 },
    coverage: { complete: false, folders: { complete: 0, wordsOnly: 0, partial: 1, notIndexed: 0, failed: 0 }, files: ranked.coverage.files!, pdfReader: "unavailable", ranking: "lexical", staleHits: 0, running: false },
  };
  assert.match(coverageLine("folder", across as never), /Index partial: 1 file indexed; 1 waiting to be indexed, PDFs are not read: the PDF reader could not start/);
  const { executeAmpleFileCliActRequest } = await import("../src/local/cli/act-commands.js");
  const { createAmpleFileCliActRequest } = await import("../src/local/cli/act-protocol.js");
  const token = "act-token-for-reader-words-0123456789";
  const facade = { search: async () => ({ connectedFolder: { id: folder.id, name: "F", connectedFolderRoot: root }, scope: "all", query: "notes", names: [], files: [], chats: [], truncated: false, scannedFiles: 0, ranked }) };
  const receipts = { append: () => Promise.resolve(true), hasAccepted: () => Promise.resolve(false), lookup: () => Promise.resolve({ accepted: null, settled: null, rejected: null, journalSince: null }) };
  const response = await executeAmpleFileCliActRequest(
    createAmpleFileCliActRequest({ id: "55555555-5555-4555-8555-555555555555", argv: ["search", "--connected-folder", folder.id, "--query", "notes", "--ranked"], cwd: root, actToken: token }),
    { version: "0.0.0", getActFacade: () => ({ facade: facade as never, token }), receipts },
  );
  assert.equal(response.exitCode, 0, response.stderr);
  assert.doesNotMatch(response.stdout, /catching up/);
  assert.match(response.stdout, /1 file waiting: PDFs are not read: the PDF reader could not start, and is tried again when AmpleFile next opens\./);
  // A search asks for one pass, as for any folder; that pass leaves nothing scheduled behind it.
  await unavailable.sync(folder);
  assert.deepEqual([unavailable.status(folder).scheduled, unavailable.status(folder).running], [false, false], "no pass is scheduled in a loop for them");
});

// ---------------------------------------------------------------------------
// Review fixes

test("a migration that cannot finish leaves the index exactly as it was, and a later pass migrates it", async (t) => {
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "notes.md"), "Kept notes.\n");
  const first = indexWith(folder, null);
  await first.sync(folder);
  await first.close();
  const file = connectedFolderIndexFile(root);
  const raw = new DatabaseSync(file);
  legacySchema(raw, 7);
  raw.close();
  const inode = (await stat(file)).ino;
  const exclusive = new DatabaseSync(file);
  try {
    exclusive.exec("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE");
    assert.throws(() => ConnectedFolderIndexStore.open(root), /locked|busy/i);
    assert.equal((await stat(file)).ino, inode);
    assert.equal(exclusive.prepare("SELECT path FROM files").get()?.path, "notes.md");
  } finally { exclusive.close(); }
  const holder = new DatabaseSync(file);
  holder.exec("BEGIN IMMEDIATE");
  assert.throws(() => ConnectedFolderIndexStore.open(root), /locked|busy/i, "busy: not openable for now");
  const index = indexWith(folder, null);
  t.after(() => index.close());
  await index.sync(folder);
  holder.exec("ROLLBACK");
  const rows = holder.prepare("SELECT path, status FROM files").all();
  const version = (holder.prepare("PRAGMA user_version").get() as { user_version: number }).user_version;
  holder.close();
  assert.equal((await stat(file)).ino, inode, "the same file");
  assert.deepEqual(rows.map((row) => ({ ...row })), [{ path: "notes.md", status: "indexed" }], "with the same rows");
  assert.equal(version, 7);
  assert.equal(index.status(folder).scheduled, false, "the failed pass schedules nothing");
  await index.sync(folder);
  const store = ConnectedFolderIndexStore.open(root)!;
  assert.equal(store.getFile("notes.md")?.status, "indexed");
  store.close();
  const after = new DatabaseSync(file);
  assert.equal((after.prepare("PRAGMA user_version").get() as { user_version: number }).user_version, connectedFolderIndexSchemaVersion, "the next ordinary pass migrates it");
  after.close();
});

test("a parent watch that cannot start leaves the reader unavailable and the child exits", async (t) => {
  const { root } = await sandbox(t);
  const entry = join(root, "failed-watch.mjs");
  await writeFile(entry, `import threads from "node:worker_threads";
import { syncBuiltinESMExports } from "node:module";
threads.Worker = class { constructor() { throw new Error("thread unavailable"); } };
syncBuiltinESMExports();
await import(${JSON.stringify(join(process.cwd(), "src/local/index/reader-process.ts"))});`);
  let exited = false;
  const reader = new IndexReader({ entry, launcher: (path, options) => {
    const child = nodeIndexWorkerLauncher(path, options);
    child.onExit(() => { exited = true; });
    return child;
  } });
  try {
    assert.deepEqual(await reader.read(bytes), { outcome: "unavailable" });
    assert.equal(exited, true);
  } finally { reader.close(); }
});

test("the reader ends with its host even while its main thread is blocked", { skip: process.platform === "win32" ? "uses pgrep" : false }, async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-reader-blocked-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  // The real reader, with a stand-in for PDF.js holding its main thread for a minute.
  const entry = join(base, "blocked-reader.mjs");
  await writeFile(entry, `await import(${JSON.stringify(join(process.cwd(), "src/local/index/reader-process.ts"))});
process.on("message", () => { const end = Date.now() + 60_000; while (Date.now() < end) { /* PDF.js stuck */ } });
`);
  const script = join(base, "host.mts");
  await writeFile(script, `
const { execFileSync } = await import("node:child_process");
const { IndexReader } = await import(${JSON.stringify(join(process.cwd(), "src/local/index/reader.ts"))});
const reader = new IndexReader({ entry: ${JSON.stringify(entry)} });
void reader.read(Buffer.from("not a PDF"));
await new Promise((resolve) => setTimeout(resolve, 1_500));
console.log(execFileSync("/usr/bin/pgrep", ["-P", String(process.pid), "-f", "blocked-reader"]).toString().trim());
process.kill(process.pid, "SIGKILL");
`);
  const run = spawnSync(process.execPath, ["--import", "tsx", script], { encoding: "utf8" });
  const pid = Number(run.stdout.trim());
  assert.ok(pid > 0, run.stderr.slice(0, 300));
  const gone = () => { try { process.kill(pid, 0); return false; } catch { return true; } };
  for (let wait = 0; wait < 50 && !gone(); wait++) await new Promise((resolve) => setTimeout(resolve, 100));
  const alive = !gone();
  if (alive) process.kill(pid, "SIGKILL");
  assert.equal(alive, false, "gone within five seconds, not when PDF.js lets go");
});

test("pages PDF.js cannot read do not count as read: all of them is damaged, some leaves the file read in part", async (t) => {
  const reader = new IndexReader({ idleMs: 300 });
  t.after(() => reader.close());
  assert.deepEqual(await reader.read(pdf([null])), { outcome: "not-read", reason: "damaged" });
  assert.deepEqual(await reader.read(pdf(["Readable page", null])), { outcome: "read", pages: ["Readable page", ""], truncated: true }, "the page that succeeded keeps its text and number");
  assert.deepEqual(await reader.read(pdf(["", "Second"])), { outcome: "read", pages: ["", "Second"], truncated: false }, "a blank page is read");
  const capped = Array<string | null>(indexReaderBounds.maxPdfPages).fill(null);
  assert.deepEqual(await reader.read(pdf([...capped, "Readable last page"])), { outcome: "read", pages: capped.map(() => ""), truncated: true });
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "half.pdf"), pdf(["Readable page", null]));
  const index = indexWith(folder, new IndexReader({ idleMs: 300 }));
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(index.status(folder).partlyIndexed, 1, "coverage counts it read in part");
});

test("an answer with any key beyond its shape ends the reader", async (t) => {
  const base = await mkdtemp(join(tmpdir(), "amplefile-reader-keys-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  const standIn = async (name: string, ready: string, answer: string) => {
    const entry = join(base, `${name}.mjs`);
    await writeFile(entry, `process.on("message", () => process.send(${answer}));
process.on("disconnect", () => process.exit(0));
process.send(${ready});
`);
    return new IndexReader({ entry, requestMs: 5_000 });
  };
  const readyWithDetail = await standIn("ready", `{ type: "ready", detail: "chatty" }`, `{ type: "not-read", reason: "locked" }`);
  assert.deepEqual(await readyWithDetail.read(bytes), { outcome: "unavailable" }, "a ready with more is no ready");
  readyWithDetail.close();
  const lockedWithDetail = await standIn("locked", `{ type: "ready" }`, `{ type: "not-read", reason: "locked", detail: "/Users/someone/secret.pdf" }`);
  assert.deepEqual(await lockedWithDetail.read(bytes), { outcome: "not-read", reason: "reader-ended" });
  assert.deepEqual(await lockedWithDetail.read(bytes), { outcome: "not-read", reason: "reader-ended" }, "and each request meets a new process that answers the same");
  lockedWithDetail.close();
  const extra = await standIn("pages", `{ type: "ready" }`, `{ type: "read", pages: Object.assign(["page"], { detail: "fixture" }), pageCount: 1, truncated: false }`);
  try { assert.deepEqual(await extra.read(bytes), { outcome: "read", pages: ["page"], truncated: false }); } finally { extra.close(); }
});

test("a PDF past the size limit is too-large at once, even while the reader is unavailable", async (t) => {
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "huge.pdf"), "");
  await truncate(join(root, "huge.pdf"), indexReaderBounds.maxPdfBytes + 1);
  const index = indexWith(folder, scripted([], { available: () => false }));
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(row(root, "huge.pdf").status, "too-large");
});

test("no surface says indexing is under way while nothing runs: a PDF awaiting its confirming try, and the reader unavailable", async (t) => {
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "only.pdf"), "%PDF-1.4 only");
  const { registerHooks, createRequire } = await import("node:module");
  const icons = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/u.test(name));
  const hook = registerHooks({
    resolve: (specifier, context, next) => /\.css$/u.test(specifier) ? { url: "test:reader-css2", shortCircuit: true }
      : specifier === "@fluentui/react-icons" ? { url: "test:reader-icons2", shortCircuit: true } : next(specifier, context),
    load: (url, context, next) => url === "test:reader-css2" ? { format: "module", source: "export default '';", shortCircuit: true }
      : url === "test:reader-icons2" ? { format: "module", source: icons.map((name) => `export const ${name}=()=>null;`).join("\n"), shortCircuit: true } : next(url, context),
  });
  t.after(() => hook.deregister());
  const { indexStatusText, rankedNoteText } = await import("../web-local/src/components/file-manager/ConnectedFolderIndex.tsx");
  const { executeAmpleFileCliActRequest } = await import("../src/local/cli/act-commands.js");
  const { createAmpleFileCliActRequest } = await import("../src/local/cli/act-protocol.js");
  const receipts = { append: () => Promise.resolve(true), hasAccepted: () => Promise.resolve(false), lookup: () => Promise.resolve({ accepted: null, settled: null, rejected: null, journalSince: null }) };
  const cli = async (argv: string[], facade: unknown) => {
    const token = "act-token-for-reader-surfaces-0123456789";
    const response = await executeAmpleFileCliActRequest(createAmpleFileCliActRequest({ id: "66666666-6666-4666-8666-666666666666", argv, cwd: root, actToken: token }), { version: "0.0.0", getActFacade: () => ({ facade: facade as never, token }), receipts });
    assert.equal(response.exitCode, 0, response.stderr);
    return response.stdout;
  };
  await t.test("Best Matches reports disabled folders alongside any pending indexing", async () => {
    const index = indexWith(folder, null);
    try {
      const pending = index.status(folder);
      await index.configure(folder, { mode: "off" });
      const disabled = index.status(folder);
      assert.equal(rankedNoteText([disabled]), "Smart Search is off for this Connected Folder.");
      assert.match(rankedNoteText([disabled, pending])!, /Smart Search is off for some folders.*Not indexed yet/);
    } finally { await index.close(); }
  });
  await t.test("an unwritable index directory leaves Best Matches not indexed yet", { skip: process.getuid?.() === 0 || process.platform === "win32" }, async () => {
    const first = indexWith(folder, null);
    const dir = connectedFolderIndexDir(root);
    await mkdir(dir, { recursive: true });
    await chmod(dir, 0o500);
    try {
      first.schedule(folder, "shown");
      assert.match(rankedNoteText([first.status(folder)])!, /Smart Search is getting ready/);
      await first.sync(folder);
      const idle = first.status(folder);
      assert.deepEqual([idle.running, idle.scheduled], [false, false]);
      assert.equal(rankedNoteText([idle]), "Not indexed yet");
    } finally { await chmod(dir, 0o700); await first.close(); }
  });
  for (const [name, reader, readerWords] of [
    ["awaiting its confirming try", scripted([{ outcome: "not-read", reason: "timed-out" }]), ""],
    ["the reader unavailable", scripted([], { available: () => false }), "PDFs are not read: the PDF reader could not start, and is tried again when AmpleFile next opens"],
  ] as const) {
    const index = indexWith(folder, reader);
    t.after(() => index.close());
    await index.sync(folder);
    const status = index.status(folder);
    assert.deepEqual([status.files?.pending, status.running, status.scheduled], [1, false, false], name);
    const coverage = (await index.recall(folder, "only", { refresh: "background" })).coverage;
    // The window: Best Matches and Info.
    assert.equal(rankedNoteText([coverage]), "1 file is waiting to be indexed, so results may be incomplete.", name);
    assert.equal(indexStatusText(status)?.summary, "0 of 1 file indexed", name);
    assert.equal(indexStatusText(status)?.reasons[0], "1 waiting to be indexed", name);
    // The recall tool (the AmpleFile Agent's Everywhere and tree scopes share these words).
    const across = { query: "only", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 },
      coverage: { complete: false, folders: { complete: 0, wordsOnly: 0, partial: 1, notIndexed: 0, failed: 0 }, files: coverage.files!, ...(coverage.pdfReader ? { pdfReader: coverage.pdfReader } : {}), ranking: "lexical", staleHits: 0, running: false } };
    const line = coverageLine("folder", across as never);
    assert.match(line, /Index partial: 0 files indexed; 1 waiting to be indexed/, name);
    assert.doesNotMatch(line, /still being read|catching up/, name);
    // The CLI: one folder, and everywhere.
    const one = await cli(["search", "--connected-folder", folder.id, "--query", "only", "--ranked"], { search: async () => ({ connectedFolder: { id: folder.id, name: "F", connectedFolderRoot: root }, scope: "all", query: "only", names: [], files: [], chats: [], truncated: false, scannedFiles: 0, ranked: { query: "only", hits: [], coverage } }) });
    assert.match(one, readerWords ? /1 file waiting: PDFs are not read/ : /1 file waiting to be indexed; see ranked\.coverage in --json\./, name);
    const everywhere = await cli(["search", "--everywhere", "--ranked", "--query", "only"], { searchEverywhere: async () => ({ everywhere: true, query: "only", scope: "all", ranked: across }) });
    assert.match(everywhere, /Some indexes are not complete \(1 file waiting to be indexed\)/, name);
    for (const words of [one, everywhere]) assert.doesNotMatch(words, /catching up|Still indexing/, name);
    if (readerWords) assert.ok(indexStatusText(status)?.reasons.includes(readerWords));
    await index.close();
  }
});

// ---------------------------------------------------------------------------
// Long scans: a PDF is read in batches of recognized pages

/** An image-only PDF: each page one JPEG of its line, with no text layer, as a scanner makes. */
async function scannedPdf(lines: string[]): Promise<Buffer> {
  const { createCanvas } = await import("@napi-rs/canvas");
  const parts: Buffer[] = [];
  const offsets: number[] = [];
  let length = 0;
  const push = (chunk: Buffer | string) => { const data = typeof chunk === "string" ? Buffer.from(chunk, "latin1") : chunk; parts.push(data); length += data.length; };
  const object = (number: number, ...body: Array<Buffer | string>) => { offsets[number - 1] = length; push(`${number} 0 obj\n`); body.forEach(push); push("\nendobj\n"); };
  push("%PDF-1.4\n");
  object(1, "<< /Type /Catalog /Pages 2 0 R >>");
  object(2, `<< /Type /Pages /Kids [${lines.map((_, index) => `${3 + index * 3} 0 R`).join(" ")}] /Count ${lines.length} >>`);
  lines.forEach((line, index) => {
    const canvas = createCanvas(1200, 360);
    const context = canvas.getContext("2d");
    context.fillStyle = "white"; context.fillRect(0, 0, 1200, 360);
    context.fillStyle = "black"; context.font = "48px sans-serif"; context.fillText(line, 60, 180);
    const jpeg = canvas.toBuffer("image/jpeg");
    const page = 3 + index * 3, content = "q 400 0 0 120 0 0 cm /Im0 Do Q";
    object(page, `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 120] /Resources << /XObject << /Im0 ${page + 2} 0 R >> >> /Contents ${page + 1} 0 R >>`);
    object(page + 1, `<< /Length ${content.length} >>\nstream\n${content}\nendstream`);
    object(page + 2, `<< /Type /XObject /Subtype /Image /Width 1200 /Height 360 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${jpeg.length} >>\nstream\n`, jpeg, "\nendstream");
  });
  const xref = length;
  push(`xref\n0 ${offsets.length + 1}\n0000000000 65535 f \n${offsets.map((offset) => `${String(offset).padStart(10, "0")} 00000 n \n`).join("")}`);
  push(`trailer\n<< /Size ${offsets.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`);
  return Buffer.concat(parts);
}

test("an 80-page scan is read in batches: a phrase on page 77 is found, with its page", async (t) => {
  const { root, folder } = await sandbox(t);
  const lines = Array.from({ length: 80 }, (_, index) => `Ledger page ${index + 1} quarterly figures`);
  lines[76] = "The marmalade lighthouse ledger";
  await writeFile(join(root, "scan.pdf"), await scannedPdf(lines));
  const index = indexWith(folder, new IndexReader({ idleMs: 300 }));
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(row(root, "scan.pdf").status, "indexed");
  assert.equal(index.status(folder).partlyIndexed, 0, "every page was read");
  const result = await index.recall(folder, "marmalade lighthouse");
  const hit = result.hits[0];
  assert.ok(hit?.source === "file" && hit.path === "scan.pdf", JSON.stringify(result.hits).slice(0, 300));
  assert.deepEqual(hit.location, { page: 77 });
});

/** A reader process that answers each batch from the request it was sent. */
function batches(answer: (request: { from: number; ocrPages: number }, process: FakeProcess) => void) {
  const requests: Array<(process: FakeProcess) => void> = [];
  const { launcher, launched } = fakeLauncher((process) => process.answer({ type: "ready" }), requests);
  const each = (process: FakeProcess) => { requests.push(each); answer(process.sent.at(-1) as { from: number; ocrPages: number }, process); };
  requests.push(each);
  return { launcher, launched };
}

const zebra = (number: number) => `zebra${number} page`;
/** Twenty pages, each batch answering what it recognizes, except the batch from page 9, which ends the reader. */
const endsAtNine = ({ from, ocrPages }: { from: number; ocrPages: number }, process: FakeProcess) => {
  if (from === 9) { process.kill(); return; }
  process.answer({ type: "read", pageCount: 20, pages: Array.from({ length: Math.min(ocrPages, 20 - from + 1) }, (_, offset) => zebra(from + offset)), truncated: false });
};

test("a batch that ends the reader loses only its own pages; the next batch gets a fresh reader and the file is read in part", async (t) => {
  const { launcher, launched } = batches(endsAtNine);
  const reader = new IndexReader({ launcher, requestMs: 1_000, idleMs: 60_000 });
  t.after(() => reader.close());
  const read = await reader.read(bytes);
  assert.ok(read.outcome === "read");
  assert.equal(read.truncated, true);
  assert.deepEqual(read.pages, [...Array.from({ length: 8 }, (_, offset) => zebra(offset + 1)), ...Array<string>(8).fill(""), zebra(17), zebra(18), zebra(19), zebra(20)]);
  assert.equal(launched.length, 2, "the batch after the ended one went to a new process");
  assert.deepEqual(launched[1]!.sent.map((message) => (message as { from: number }).from), [17]);

  // Through the index: read in part, not lost, and later pages keep their numbers.
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "long.pdf"), "%PDF-1.4 long");
  const index = indexWith(folder, new IndexReader({ launcher: batches(endsAtNine).launcher, requestMs: 1_000 }));
  t.after(() => index.close());
  await index.sync(folder);
  assert.deepEqual([row(root, "long.pdf").status, row(root, "long.pdf").readerTries], ["indexed", 0]);
  assert.equal(index.status(folder).partlyIndexed, 1);
  const hit = (await index.recall(folder, "zebra18")).hits[0];
  assert.ok(hit?.source === "file");
  assert.deepEqual(hit.location, { page: 18 });
});

test("a PDF's recognized pages stop at the limit, checked before each batch", async (t) => {
  const { launcher, launched } = batches(({ from, ocrPages }, process) => {
    const length = ocrPages || 450 - from + 1;
    const pages = Array.from({ length }, (_, i) => ocrPages || from + i === 450 ? zebra(from + i) : "");
    process.answer({ type: "read", pageCount: 450, pages, truncated: !ocrPages });
  });
  const reader = new IndexReader({ launcher, idleMs: 60_000 });
  t.after(() => reader.close());
  const read = await reader.read(bytes);
  assert.ok(read.outcome === "read");
  assert.equal(read.pages[299], zebra(300));
  assert.equal(read.pages[300], "");
  assert.equal(read.pages[449], zebra(450), "later native text remains searchable");
  assert.equal(read.truncated, true);
  const sent = launched[0]!.sent as Array<{ from: number; ocrPages: number }>;
  assert.deepEqual(sent.at(-1)?.ocrPages, 0);
  assert.equal(sent.reduce((total, message) => total + message.ocrPages, 0), indexReaderBounds.maxRecognizedPdfPages);
});

test("a stop between batches abandons the file: nothing of it is kept and it stays pending", async (t) => {
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "long.pdf"), "%PDF-1.4 long");
  let index: ConnectedFolderIndexService | null = null;
  const { launcher, launched } = batches(({ from }, process) => {
    if (from === 1) process.answer({ type: "read", pageCount: 20, pages: Array.from({ length: 8 }, (_, offset) => zebra(offset + 1)), truncated: false });
    else void index!.quiesce([folder.id]);
  });
  index = indexWith(folder, new IndexReader({ launcher, requestMs: 5_000 }));
  t.after(() => index!.close());
  await index.sync(folder).catch(() => undefined);
  await index.quiesce([folder.id]);
  assert.equal(launched[0]!.killed, true, "the reader is ended");
  assert.equal(launched[0]!.sent.length, 2, "the stop came after the first batch");
  assert.deepEqual([row(root, "long.pdf").status, row(root, "long.pdf").reason, row(root, "long.pdf").readerTries], ["pending", null, 0]);
  assert.equal((await index.recall(folder, "zebra3", { refresh: "background" })).hits.length, 0, "the first batch's pages were not kept");
});

test("a TIFF picture's text is recognized; a TIFF claiming more pixels than the bound is not decoded", async (t) => {
  const { createCanvas } = await import("@napi-rs/canvas");
  const { default: UTIF } = await import("utif") as unknown as { default: { encodeImage(rgba: Uint8Array, width: number, height: number): ArrayBuffer } };
  const canvas = createCanvas(900, 240);
  const context = canvas.getContext("2d");
  context.fillStyle = "white"; context.fillRect(0, 0, 900, 240);
  context.fillStyle = "black"; context.font = "48px sans-serif"; context.fillText("Quince harbour invoice", 40, 140);
  const tiff = Buffer.from(UTIF.encodeImage(new Uint8Array(context.getImageData(0, 0, 900, 240).data), 900, 240));
  const reader = new IndexReader({ idleMs: 300 });
  t.after(() => reader.close());
  const read = await reader.read(tiff, undefined, { format: "tiff" });
  assert.ok(read.outcome === "read", JSON.stringify(read));
  assert.match(read.pages[0]!, /Quince harbour invoice/);
  // The width field (tag 256) of the first image says 100,000 pixels across: refused before any decoding.
  const huge = Buffer.from(UTIF.encodeImage(new Uint8Array(4 * 4 * 4), 4, 4));
  const little = huge.toString("latin1", 0, 2) === "II";
  const short = (at: number) => little ? huge.readUInt16LE(at) : huge.readUInt16BE(at);
  const ifd = little ? huge.readUInt32LE(4) : huge.readUInt32BE(4);
  for (let entry = 0; entry < short(ifd); entry++) {
    const at = ifd + 2 + entry * 12;
    if (short(at) !== 256 && short(at) !== 257) continue;
    // A SHORT value sits in the first two bytes of the field; a LONG fills all four.
    if (short(at + 2) === 3) little ? huge.writeUInt16LE(60_000, at + 8) : huge.writeUInt16BE(60_000, at + 8);
    else little ? huge.writeUInt32LE(100_000, at + 8) : huge.writeUInt32BE(100_000, at + 8);
  }
  assert.deepEqual(await reader.read(huge, undefined, { format: "tiff" }), { outcome: "not-read", reason: "damaged" });
});

test("an email's stored text reads as the message does, without the converter's escapes", async (t) => {
  const reader = new IndexReader({ idleMs: 300 });
  t.after(() => reader.close());
  const message = "From: Ada Lovelace <ada@example.com>\nTo: Charles <charles@example.com>\nSubject: Engine notes [draft] *two*\nContent-Type: text/plain\n\nCost: $1,000 + 20% (approx.) in C:\\Ledger.\n- not a list\nAda\n";
  const read = await reader.read(Buffer.from(message), undefined, { format: "email" });
  assert.ok(read.outcome === "read");
  const text = read.pages[0]!;
  assert.match(text, /^From: Ada Lovelace <ada@example\.com>$/m);
  assert.match(text, /^To: Charles <charles@example\.com>$/m);
  assert.match(text, /Engine notes \[draft\] \*two\*/);
  assert.match(text, /Cost: \$1,000 \+ 20% \(approx\.\) in C:\\Ledger\.\n- not a list\nAda/);
});

test("a missing page dictionary preserves the numbering and text of its later siblings", async t => {
  const reader = new IndexReader();
  t.after(() => reader.close());
  const read = await reader.read(pdf(["Opening", "Missing", "Closing"], { missingPage: 2 }));
  assert.ok(read.outcome === "read");
  assert.equal(read.truncated, true);
  assert.deepEqual(read.pages.map(text => text.trim()), ["Opening", "", "Closing"]);
});

test("a three-page Group 4 TIFF retains a searchable location for every page", async t => {
  const { root, folder } = await sandbox(t);
  const name = "Inventory.tiff";
  await writeFile(join(root, name), await readFile(new URL("./fixtures/index-eval/three-pages.tiff", import.meta.url)));
  const index = indexWith(folder, new IndexReader());
  t.after(() => index.close());
  await index.sync(folder);
  for (const [page, words] of ["Silver cabinet ledger", "Emerald garden window", "Cobalt kettle inventory"].entries()) {
    const hit = (await index.recall(folder, words)).hits[0];
    assert.ok(hit?.source === "file" && hit.path === name);
    assert.deepEqual(hit.location, { page: page + 1 });
  }
});

test("an upgrade checks previously complete PDFs for mixed content and schedules partial scans, TIFFs and email", async t => {
  const { root } = await sandbox(t);
  const seed = ConnectedFolderIndexStore.open(root)!;
  const db = new DatabaseSync(connectedFolderIndexFile(root));
  for (const [path, key, partial] of [
    ["complete.pdf", "a:pdf:ocr2", false], ["partial.pdf", "b:pdf:ocr2", true],
    ["old.eml", "c:email:2", false], ["book.tif", "d:picture:2", false],
  ] as const) {
    seed.putContent(key, path.endsWith(".pdf") ? "pdf" : "document", [{ ordinal: 0, location: {}, text: "Stored phrase" }], partial);
    db.prepare("INSERT INTO files (path, sha256, size, mtime_ms, status, indexed_at) VALUES (?, ?, 100, 1, 'indexed', 'then')").run(path, key);
  }
  seed.close();
  db.exec("ALTER TABLE files DROP COLUMN identity; PRAGMA user_version = 12");
  db.close();
  const store = ConnectedFolderIndexStore.open(root)!;
  try {
    assert.equal(store.getFile("complete.pdf")?.status, "pending");
    assert.equal(store.fileContentKey("a", "complete.pdf"), "a:pdf:ocr5");
    for (const [path, digest, expected] of [
      ["partial.pdf", "b", "b:pdf:ocr5"], ["old.eml", "c", "c:email:3"], ["book.tif", "d", "d:tiff:3"],
    ] as const) {
      assert.equal(store.getFile(path)?.status, "pending");
      assert.equal(store.fileContentKey(digest, path), expected);
    }
  } finally { store.close(); }
});

test("a schema 13 upgrade replaces partial cached results and preserves healthy search rows", async t => {
  const { root, folder } = await sandbox(t);
  const path = "Long links.md";
  const { createHash } = await import("node:crypto");
  const body = "a".repeat(8192) + " recovered phrase";
  await writeFile(join(root, path), body);
  const info = await stat(join(root, path));
  const digest = createHash("sha256").update(body).digest("hex");
  const seed = ConnectedFolderIndexStore.open(root)!;
  const key = seed.fileContentKey(digest, path);
  seed.putContent(key, "markdown", [{ ordinal: 0, text: "obsolete", location: {} }], true);
  seed.putFile({ path, sha256: digest, size: info.size, mtimeMs: info.mtimeMs, status: "indexed", indexedAt: "old" });
  const healthy = "Healthy.md";
  await writeFile(join(root, healthy), "previously searchable");
  const healthyInfo = await stat(join(root, healthy));
  const good = createHash("sha256").update("previously searchable").digest("hex");
  seed.putContent(seed.fileContentKey(good, healthy), "markdown", [{ ordinal: 0, text: "previously searchable", location: {} }], false);
  seed.putFile({ path: healthy, sha256: good, size: healthyInfo.size, mtimeMs: healthyInfo.mtimeMs, status: "indexed", indexedAt: "old" });
  const chunk = seed.chunksToEmbed("original", 2).find(c => c.text === "previously searchable")!;
  seed.putVector(chunk.chunkId, "original", new Float32Array([1, 0]));
  seed.setMeta("passFinished", "none");
  seed.close();
  const db = new DatabaseSync(connectedFolderIndexFile(root));
  t.after(() => db.close());
  const savedVector = () => db.prepare("SELECT chunk_id,hex(encoded) AS bytes FROM vectors WHERE embedder='original'").all();
  const before = savedVector();
  db.exec("ALTER TABLE files DROP COLUMN identity; PRAGMA user_version = 13");
  const upgraded = ConnectedFolderIndexStore.open(root)!;
  assert.equal(upgraded.getFile(path)?.status, "pending");
  assert.equal(upgraded.lexical("obsolete", 1).length, 0);
  assert.deepEqual(savedVector(), before);
  upgraded.close();
  const index = indexWith(folder, new IndexReader());
  t.after(() => index.close());
  await index.sync(folder);
  assert.deepEqual(savedVector(), before);
  assert.equal(db.prepare("SELECT indexed_at FROM files WHERE path=?").get(healthy)!.indexed_at, "old");
  assert.ok((await index.recall(folder, "recovered phrase")).hits.some(hit => hit.source === "file" && hit.path === path));
  assert.equal(db.prepare("SELECT count(*) AS n FROM chunk_text WHERE chunk_text MATCH 'obsolete'").get()!.n, 0);
  assert.equal(index.status(folder).partlyIndexed, 0);
  const first = db.prepare("SELECT indexed_at FROM files WHERE path=?").get(path);
  await index.sync(folder);
  assert.deepEqual(db.prepare("SELECT indexed_at FROM files WHERE path=?").get(path), first);
});

test("the offline picture label reader recognizes a tilted sign and leaves a plain graphic empty", async () => {
  const { createCanvas, GlobalFonts } = await import("@napi-rs/canvas");
  // Give every host the same source lettering for the rotated sign.
  const font = await readFile(new URL("../node_modules/pdfjs-dist/standard_fonts/LiberationSans-Bold.ttf", import.meta.url));
  GlobalFonts.register(font, "Index Reader Fixture");
  const { pictureLabels } = await import("../src/local/index/picture-labels.js");
  const canvas = createCanvas(360, 220);
  const ctx = canvas.getContext("2d");
  ctx.fillStyle = "#15385b";
  ctx.fillRect(0, 0, 360, 220);
  ctx.fillStyle = "#fff";
  ctx.fillRect(20, 20, 18, 18);
  assert.equal((await pictureLabels(canvas)).text, "");
  ctx.translate(65, 130);
  ctx.rotate(-0.13);
  ctx.font = '31px "Index Reader Fixture"';
  ctx.fillText("MAPLE GARDEN", 0, 0);
  assert.match((await pictureLabels(canvas)).text, /maple\s*garden/i);
});

test("a mixed PDF keeps native text, reads a scanned body and a screenshot, and deduplicates an existing text layer", async t => {
  const { PDFDocument } = await import("pdf-lib");
  const { createCanvas } = await import("@napi-rs/canvas");
  const pdf = await PDFDocument.create();
  const canvas = createCanvas(1100, 360);
  const ctx = canvas.getContext("2d");
  ctx.fillStyle = "white"; ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = "black"; ctx.font = "48px sans-serif"; ctx.fillText("ORCHARD HARVEST REPORT", 40, 140);
  const image = await pdf.embedPng(canvas.toBuffer("image/png"));
  for (const caption of ["Page 1", "A report with a screenshot and selectable column headings", "ORCHARD HARVEST REPORT"]) {
    const page = pdf.addPage([550, 350]);
    page.drawImage(image, { x: 0, y: 120, width: 550, height: 180 });
    page.drawText(caption, { x: 15, y: 40, size: 14, opacity: caption.startsWith("ORCHARD") ? 0 : 1 });
  }
  const bytes = await pdf.save();
  const reader = new IndexReader();
  t.after(() => reader.close());
  const native = await reader.read(bytes, undefined, { format: "pdf", ocr: false });
  assert.ok(native.outcome === "read");
  assert.deepEqual(native.pages.slice(0, 2), ["Page 1", "A report with a screenshot and selectable column headings"]);
  const combined = await reader.read(bytes, undefined, { format: "pdf" });
  assert.ok(combined.outcome === "read" && !combined.truncated);
  for (const [i, text] of combined.pages.entries()) {
    assert.ok(text.includes(native.pages[i]!));
    assert.equal(text.match(/ORCHARD HARVEST REPORT/gi)?.length, 1, "one copy of the words with the right page");
  }
});

test("a schema 14 upgrade rechecks mixed PDF pages and binary exports, reusing only identical PDF passage vectors", async t => {
  const { root, folder } = await sandbox(t);
  await writeFile(join(root, "mixed.pdf"), pdf(["First unchanged paragraph", "New visible text on the second page"]));
  await writeFile(join(root, "export.csv"), Buffer.from("\uFEFFwinter sales", "utf16le"));
  const { createHash } = await import("node:crypto");
  const store = ConnectedFolderIndexStore.open(root)!;
  const file = connectedFolderIndexFile(root);
  const raw = new DatabaseSync(file);
  t.after(() => raw.close());
  const digest = createHash("sha256").update(await readFile(join(root, "mixed.pdf"))).digest("hex");
  const old = digest + ":pdf:ocr3";
  store.putContent(old, "pdf", ["First unchanged paragraph", "Page 2"].map((text, i) => ({ text, ordinal: i, location: { page: i + 1 } })), false);
  for (const chunk of store.chunksToEmbed("old-model", 2)) store.putVector(chunk.chunkId, "old-model", new Float32Array([1, 0]));
  for (const [path, key, status] of [["mixed.pdf", old, "indexed"], ["export.csv", null, "binary"]] as const) {
    const info = await stat(join(root, path));
    raw.prepare("INSERT INTO files(path,sha256,size,mtime_ms,status) VALUES (?,?,?,?,?)").run(path, key, info.size, info.mtimeMs, status);
  }
  raw.exec("ALTER TABLE files DROP COLUMN identity; PRAGMA user_version = 14");
  store.close();
  const index = indexWith(folder, new IndexReader());
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal((await index.recall(folder, "winter sales")).hits[0]?.source, "file");
  assert.ok((await index.recall(folder, "visible text")).hits.some(hit => hit.source === "file" && hit.location.page === 2));
  const vectors = raw.prepare("SELECT k.ordinal FROM chunks k JOIN vectors v ON k.id=v.chunk_id WHERE v.embedder='old-model'").all();
  assert.deepEqual(vectors.map(v => v.ordinal), [0]);
});

test("an identical PDF reuses completed passages for its reading mode", async (t) => {
  const { root, folder } = await sandbox(t);
  const reader = scripted([{ outcome: "read", pages: ["Shared orchard report."], truncated: true }]);
  const index = indexWith(folder, reader);
  t.after(() => index.close());
  for (const path of ["original.pdf", "copy.pdf"]) {
    await writeFile(join(root, path), "identical document bytes");
    await index.sync(folder);
  }
  assert.equal(reader.reads, 1);
  const result = await index.recall(folder, "orchard", { exact: true });
  const hit = result.hits[0];
  assert.ok(hit?.source === "file");
  assert.deepEqual([hit.path, ...hit.duplicates ?? []].sort(), ["copy.pdf", "original.pdf"]);
  assert.equal(result.coverage.partlyIndexed, 2);
  await index.configure(folder, { pictures: false });
  await index.sync(folder);
  assert.equal(reader.reads, 2, "the text-only extraction has a separate content key");
  assert.equal(index.status(folder).partlyIndexed, 0);
});
