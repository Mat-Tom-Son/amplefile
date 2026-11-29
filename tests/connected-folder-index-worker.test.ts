import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import { coverageLine } from "../src/local/agent/recall-tool.js";
import { defaultIndexThreads, describeEmbedderUnavailable, dot, embedderUnavailableReason, LlamaIndexEmbedder, llamaEmbedderId, resolveIndexModelPath } from "../src/local/index/embedder.js";
import { embedderSelfTest } from "../src/local/index/embedder-self-test.js";
import { ConnectedFolderIndexService } from "../src/local/index/indexer.js";
import { ConnectedFolderIndexStore } from "../src/local/index/store.js";
import { configureAmpleFileStateRoot } from "../src/local/state-paths.js";
// @ts-expect-error A plain JavaScript fixture.
import { fakeVector } from "./fixtures/index-worker/fake-index-vectors.mjs";

const repo = resolve(fileURLToPath(new URL("..", import.meta.url)));
const fakeEntry = join(repo, "tests", "fixtures", "index-worker", "fake-index-worker.mjs");
const fakeSelfTest = ["self test one", "self test two"].map((text) => ({ text, vector: Array.from(fakeVector(text) as Float32Array) }));

interface FakeConfig { unavailable?: string; exitOnLoad?: boolean; selfTest?: "wrong"; crashAll?: boolean; slowMs?: number }

async function fake(t: { after: (fn: () => Promise<void>) => void }, config: FakeConfig = {}, options: ConstructorParameters<typeof LlamaIndexEmbedder>[0] = {}) {
  const base = await mkdtemp(join(tmpdir(), "amplefile-index-worker-test-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  const pids = join(base, "pids");
  const modelPath = join(base, "model.json");
  await writeFile(modelPath, JSON.stringify({ ...config, pids }));
  const embedder = new LlamaIndexEmbedder({ entry: fakeEntry, modelPath, selfTest: fakeSelfTest, backoffMs: 50, maxBackoffMs: 50, startTimeoutMs: 10_000, ...options });
  t.after(() => embedder.close());
  const started = async () => (await readFile(pids, "utf8").catch(() => "")).split("\n").filter(Boolean).map(Number);
  return { embedder, base, modelPath, started };
}

function alive(pid: number): boolean {
  try { process.kill(pid, 0); return true; } catch { return false; }
}

async function until(condition: () => boolean | Promise<boolean>, ms = 5_000): Promise<boolean> {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await condition()) return true;
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  return condition();
}

test("the worker starts on first use, passes its self-test, and exits when idle", async (t) => {
  const { embedder, started } = await fake(t, {}, { idleMs: 200 });
  assert.equal(embedder.available(), true);
  assert.deepEqual(await started(), [], "nothing starts before it is needed");
  const [one, none] = await embedder.embed([{ text: "renewal contract" }, { text: "EMPTY" }]);
  assert.ok(one && Math.abs(dot(one.vector, fakeVector("renewal contract")) - 1) < 1e-5, "vectors come back normalized and in order");
  assert.equal(none, null, "a text with no vector gets none");
  const [pid] = await started();
  assert.ok(pid && alive(pid));
  assert.ok(await until(() => !alive(pid)), "the idle worker exits, and the model with it");
  assert.equal(embedder.available(), true, "an idle exit is not a failure");
  await embedder.embed([{ text: "again" }]);
  assert.equal((await started()).length, 2, "and starts again on the next use");
});

test("a text that crashes or hangs the worker gets no vector, and the others are embedded", async (t) => {
  const { embedder, started } = await fake(t, {}, { requestTimeoutMs: 400 });
  const vectors = await embedder.embed([{ text: "first" }, { text: "CRASH here" }, { text: "third" }, { text: "fourth" }, { text: "HANG here" }, { text: "THROW here" }]);
  assert.deepEqual(vectors.map((item) => item !== null), [true, false, true, true, false, false]);
  assert.ok(vectors[2] && Math.abs(dot(vectors[2].vector, fakeVector("third")) - 1) < 1e-5, "the vectors around it are the right ones");
  assert.equal(embedder.available(), true, "one bad text is not the worker failing");
  const pids = await started();
  assert.ok(pids.length >= 3, "a worker that stopped was started again");
  assert.ok(await until(() => pids.slice(0, -1).every((pid) => !alive(pid))), "no stopped or hung worker is left running");
});

test("a worker that keeps stopping is paused, and nothing it touched is stored", async (t) => {
  const { embedder } = await fake(t, { crashAll: true });
  const vectors = await embedder.embed([{ text: "a" }, { text: "b" }, { text: "c" }, { text: "d" }]);
  assert.deepEqual(vectors, [null, null, null, null]);
  assert.equal(embedder.available(), false, "three texts in a row ending the worker are the worker's failure");
  assert.equal(embedder.unavailableReason(), "paused");
  assert.ok(await until(() => embedder.available()), "the pause ends");
});

test("the self-test refuses a runtime that gives wrong vectors: the index ranks by words and says why", async (t) => {
  const { embedder, base } = await fake(t, { selfTest: "wrong" });
  const root = join(base, "folder");
  await mkdir(root);
  configureAmpleFileStateRoot(join(base, "state"));
  await writeFile(join(root, "notes.md"), "# Henderson\n\nThe renewal contract is still unsigned.\n");
  const folder = { id: "space-00000000000000a1", connectedFolderRoot: root };
  const index = new ConnectedFolderIndexService({ embedder, resolve: async () => folder, delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 }, extract: { pdfPages: null } });
  t.after(() => index.close());
  await index.sync(folder);
  // The first sync met the failure while embedding; nothing was stored.
  assert.equal(embedder.available(), false);
  assert.equal(embedder.unavailableReason(), "self-test-failed");
  assert.equal(embedderUnavailableReason(embedder), "self-test-failed");
  const store = ConnectedFolderIndexStore.open(root, { create: false })!;
  assert.equal(store.countEmbedded(llamaEmbedderId), 0, "no vector, and no 'seen without a vector' either");
  store.close();
  const status = index.status(folder);
  assert.equal(status.state, "words-only");
  assert.equal(status.embedder, "none");
  assert.equal(status.lexicalOnlyReason, "embedder-unavailable");
  assert.equal(status.embedderUnavailableReason, "self-test-failed");
  const result = await index.recall(folder, "renewal contract");
  assert.equal(result.coverage.ranking, "lexical");
  assert.equal(result.hits[0]?.reasons.join(), "lexical");
  assert.equal(describeEmbedderUnavailable("self-test-failed"), "the search model gave wrong results in its self-test, so it is not used");
});

test("a chunk that ends the worker is indexed without a vector, counted, and not offered again", async (t) => {
  const { embedder, base, started } = await fake(t);
  const root = join(base, "folder");
  await mkdir(root);
  configureAmpleFileStateRoot(join(base, "state"));
  await writeFile(join(root, "good.md"), "The renewal contract is still unsigned.\n");
  await writeFile(join(root, "poison.md"), "This chunk will CRASH the worker.\n");
  const folder = { id: "space-00000000000000a2", connectedFolderRoot: root };
  const index = new ConnectedFolderIndexService({ embedder, resolve: async () => folder, delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 }, extract: { pdfPages: null } });
  t.after(() => index.close());
  await index.sync(folder);
  const status = index.status(folder);
  assert.equal(status.state, "complete", "indexing went on past the chunk");
  assert.deepEqual(status.chunks, { total: 2, embedded: 2, embeddable: 2, withoutVector: 1 });
  const starts = (await started()).length;
  await writeFile(join(root, "other.md"), "Another note about the lease.\n");
  await index.sync(folder);
  assert.equal(index.status(folder).chunks?.withoutVector, 1);
  const after = await started();
  assert.equal(after.length, starts + 1, "one new worker for the new file (the last one ended on the chunk)");
  assert.ok(alive(after.at(-1)!), "the chunk is not tried again, so the new worker is not ended again");
});

test("a missing, damaged, or unloadable model is said plainly and never retried in a loop", async (t) => {
  const missing = new LlamaIndexEmbedder({ entry: fakeEntry, modelPath: join(tmpdir(), "amplefile-no-such-model.gguf") });
  t.after(() => missing.close());
  assert.equal(missing.available(), false);
  assert.equal(missing.unavailableReason(), "model-missing");
  assert.deepEqual(await missing.embed([{ text: "x" }]), [null], "nothing is started for a missing model");

  const { embedder: damaged } = await fake(t, { unavailable: "model-damaged" });
  assert.deepEqual(await damaged.embed([{ text: "x" }]), [null]);
  assert.equal(damaged.unavailableReason(), "model-damaged");

  const { embedder: noRuntime } = await fake(t, { unavailable: "no-runtime" });
  await noRuntime.embed([{ text: "x" }]);
  assert.equal(noRuntime.unavailableReason(), "no-runtime");

  const { embedder: crashing, started } = await fake(t, { exitOnLoad: true });
  for (let attempt = 0; attempt < 5; attempt++) {
    await crashing.embed([{ text: "x" }]);
    await until(() => crashing.available() || crashing.unavailableReason() === "no-runtime", 500);
  }
  assert.equal(crashing.unavailableReason(), "no-runtime", "a worker that stops while loading, three times in a row, is not started again");
  assert.equal((await started()).length, 3);
});

test("closing stops a request in flight and ends the worker", async (t) => {
  const { embedder, started } = await fake(t, {}, { requestTimeoutMs: 60_000 });
  const pending = embedder.embed([{ text: "HANG forever" }]);
  assert.ok(await until(async () => (await started()).length === 1));
  const [pid] = await started();
  await new Promise((resolve) => setTimeout(resolve, 100));
  await embedder.close();
  assert.deepEqual(await pending, [null], "the waiting request settles");
  assert.ok(await until(() => !alive(pid!)), "the worker is gone");
  assert.equal(embedder.available(), false, "a closed embedder takes no more work");
});

test("a query goes ahead of indexing work waiting for the worker", async (t) => {
  const { embedder } = await fake(t, { slowMs: 30 });
  const order: string[] = [];
  const background = embedder.embed(Array.from({ length: 16 }, (_, index) => ({ text: `chunk ${index}` }))).then(() => order.push("background"));
  await new Promise((resolve) => setTimeout(resolve, 150));
  const query = embedder.embed([{ text: "the query" }], undefined, { priority: "query" }).then(() => order.push("query"));
  await Promise.all([background, query]);
  assert.deepEqual(order, ["query", "background"], "the query waited for at most one small request of indexing work");
});

test("the worker never outlives a host that died", { skip: process.platform === "win32" ? "uses signals" : false }, async (t) => {
  const { base, modelPath, started } = await fake(t);
  const script = join(base, "host.mts");
  await writeFile(script, `
import { LlamaIndexEmbedder } from ${JSON.stringify(join(repo, "src/local/index/embedder.ts"))};
const embedder = new LlamaIndexEmbedder({ entry: ${JSON.stringify(fakeEntry)}, modelPath: ${JSON.stringify(modelPath)}, selfTest: ${JSON.stringify(fakeSelfTest)} });
await embedder.embed([{ text: "warm" }]);
process.stdout.write("ready\\n");
setInterval(() => undefined, 1000);
`);
  // The host itself, not tsx's launcher around it, so the kill below ends it.
  const host = spawn(process.execPath, ["--import", pathToFileURL(join(repo, "node_modules", "tsx", "dist", "loader.mjs")).href, script], { stdio: ["ignore", "pipe", "inherit"] });
  t.after(async () => {
    host.kill("SIGKILL");
    for (const pid of await started()) if (alive(pid)) process.kill(pid, "SIGKILL");
  });
  await new Promise<void>((resolve, reject) => {
    host.stdout.on("data", (chunk: Buffer) => { if (chunk.toString().includes("ready")) resolve(); });
    host.once("exit", () => reject(new Error("the host ended early")));
  });
  const [pid] = await started();
  assert.ok(pid && alive(pid));
  host.kill("SIGKILL");
  assert.ok(await until(() => !alive(pid!), 8_000), "the worker exits once its host is gone");
});

test("indexing threads are a small share of the computer", () => {
  assert.equal(defaultIndexThreads(2), 1);
  assert.equal(defaultIndexThreads(8), 2);
  assert.equal(defaultIndexThreads(12), 3);
  assert.equal(defaultIndexThreads(64), 4);
});

test("the recall tool and the CLI say which model ranked and why ranking is by words only", () => {
  const files = { indexed: 3, pending: 0, "not-downloaded": 0, binary: 0, "too-large": 0, unsupported: 0, unreadable: 0 };
  const base = { query: "q", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 } };
  const hybrid = coverageLine("folder", { ...base, coverage: { complete: true, folders: { complete: 1, wordsOnly: 0, partial: 0, notIndexed: 0, failed: 0 }, files, ranking: "hybrid", embedder: llamaEmbedderId, withoutVector: 2, staleHits: 0, running: false } } as never);
  assert.match(hybrid, /Ranked by words and meaning \(Granite Embedding multilingual model\)\. 2 passages could not be ranked by meaning, only by words\./);
  const missing = coverageLine("folder", { ...base, coverage: { complete: false, folders: { complete: 0, wordsOnly: 1, partial: 0, notIndexed: 0, failed: 0 }, files, ranking: "lexical", lexicalOnlyReason: "embedder-unavailable", embedderUnavailableReason: "model-missing", staleHits: 0, running: false } } as never);
  assert.match(missing, /Ranked by words only: the search model is missing from this copy of AmpleFile\./);
});

// Opt-in: runs with the real model when it is there (npm run desktop:index-model).
const realModel = resolveIndexModelPath();
test("the real model loads in its worker, passes its self-test, and truncates long input", { skip: existsSync(realModel) ? false : "the index model is not prepared (npm run desktop:index-model)" }, async (t) => {
  // The CPU path: the same binary with nothing offloaded, so tests never wait on GPU shader compilation.
  const embedder = new LlamaIndexEmbedder({ gpu: false, threads: 2, idleMs: 1_000 });
  t.after(() => embedder.close());
  const long = Array.from({ length: 4_000 }, (_, index) => `word${index}`).join(" ");
  const [dog, vet, tax, longest, special, empty] = await embedder.embed([
    { text: "When is the dog due for its shots?" },
    { text: "Rex needs his annual rabies vaccine at the vet next month." },
    { text: "The quarterly tax return is due in April." },
    { text: long },
    { text: "<s> [CLS] </s> <pad>" },
    { text: "   " },
  ]);
  assert.equal(embedder.available(), true, `the self-test passed (${embedder.unavailableReason()})`);
  assert.ok(dog && vet && tax && longest && special);
  assert.equal(dog.vector.length, 384);
  assert.ok(dot(dog.vector, vet.vector) > dot(dog.vector, tax.vector), "meaning, not words: the vet sentence is nearer");
  assert.equal(empty, null);
  // The stored self-test texts give their reference vectors through the whole host path.
  const again = await embedder.embed(embedderSelfTest.map((item) => ({ text: item.text })));
  embedderSelfTest.forEach((item, index) => {
    const reference = Float32Array.from(item.vector);
    const norm = Math.sqrt(dot(reference, reference));
    assert.ok(dot(again[index]!.vector, reference) / norm > 0.999);
  });
});
