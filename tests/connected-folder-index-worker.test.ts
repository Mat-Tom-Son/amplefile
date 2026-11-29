import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

import { chatsCoverageLine } from "../src/local/agent/amplefile-agent-recall-tool.js";
import { appendMessage, createConversation } from "../src/local/agent/chat-store.js";
import { coverageLine } from "../src/local/agent/recall-tool.js";
import { defaultIndexThreads, defaultUseGpu, describeEmbedderUnavailable, dot, embeddedVector, embedderUnavailableReason, isEmbedMiss, LlamaIndexEmbedder, llamaEmbedderId, resolveIndexModelPath, type EmbedResult } from "../src/local/index/embedder.js";
import { embedderSelfTest, embedderSelfTestMinimumCosine } from "../src/local/index/embedder-self-test.js";
import { indexRuntimeSupport } from "../src/local/index/index-runtime.js";
import { nodeIndexWorkerLauncher } from "../src/local/index/index-worker-process.js";
import { ConnectedFolderIndexService } from "../src/local/index/indexer.js";
import { ConnectedFolderIndexStore } from "../src/local/index/store.js";
import { configureAmpleFileStateRoot } from "../src/local/state-paths.js";
// @ts-expect-error A plain JavaScript fixture.
import { fakeVector } from "./fixtures/index-worker/fake-index-vectors.mjs";

const repo = resolve(fileURLToPath(new URL("..", import.meta.url)));
const fakeEntry = join(repo, "tests", "fixtures", "index-worker", "fake-index-worker.mjs");
const fakeSelfTest = ["self test one", "self test two"].map((text) => ({ text, vector: Array.from(fakeVector(text) as Float32Array) }));

interface FakeConfig { unavailable?: string; exitOnLoad?: boolean; selfTest?: "wrong" | "wrong-on-gpu" | "throw"; wrongAbove?: number; crashAll?: boolean; ignoreTerm?: boolean; slowMs?: number }

async function fake(t: { after: (fn: () => Promise<void>) => void }, config: FakeConfig = {}, options: ConstructorParameters<typeof LlamaIndexEmbedder>[0] = {}) {
  const base = await mkdtemp(join(tmpdir(), "amplefile-index-worker-test-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  const pids = join(base, "pids");
  const modelPath = join(base, "model.json");
  await writeFile(modelPath, JSON.stringify({ ...config, pids }));
  const embedder = new LlamaIndexEmbedder({ entry: fakeEntry, modelPath, selfTest: fakeSelfTest, gpu: false, backoffMs: 50, maxBackoffMs: 50, startTimeoutMs: 10_000, runtimeSupport: { tooOld: false, requirement: null }, ...options });
  t.after(() => embedder.close());
  const starts = async () => (await readFile(pids, "utf8").catch(() => "")).split("\n").filter(Boolean).map((line) => ({ pid: Number(line.split(" ")[0]), mode: line.split(" ")[1] }));
  const started = async () => (await starts()).map((start) => start.pid);
  return { embedder, base, modelPath, started, starts };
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

const has = (result: EmbedResult | undefined) => embeddedVector(result) !== null;
const missOf = (result: EmbedResult | undefined) => isEmbedMiss(result) ? result.miss : null;
const quietIndex = (embedder: LlamaIndexEmbedder, folder: { id: string; connectedFolderRoot: string }) => new ConnectedFolderIndexService({ embedder, resolve: async () => folder, delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 }, extract: { pdf: null } });

async function folderWith(base: string, files: Record<string, string>) {
  const root = join(base, "folder");
  await mkdir(root);
  configureAmpleFileStateRoot(join(base, "state"));
  for (const [name, text] of Object.entries(files)) await writeFile(join(root, name), text);
  return { id: "space-00000000000000a1", connectedFolderRoot: root };
}

test("the worker starts on first use, passes its self-test, and exits when idle", async (t) => {
  const { embedder, started } = await fake(t, {}, { idleMs: 200 });
  assert.equal(embedder.available(), true);
  assert.deepEqual(await started(), [], "nothing starts before it is needed");
  const [one, none] = await embedder.embed([{ text: "renewal contract" }, { text: "EMPTY" }]);
  assert.ok(Math.abs(dot(embeddedVector(one)!, fakeVector("renewal contract")) - 1) < 1e-5, "vectors come back normalized and in order");
  assert.equal(none, null, "only the worker's explicit none is a text without a vector");
  const [pid] = await started();
  assert.ok(pid && alive(pid));
  assert.ok(await until(() => !alive(pid)), "the idle worker exits, and the model with it");
  assert.equal(embedder.available(), true, "an idle exit is not a failure");
  await embedder.embed([{ text: "again" }]);
  assert.equal((await started()).length, 2, "and starts again on the next use");
});

test("a text that crashes, hangs, or throws in the worker is reported as such, and the others are embedded", async (t) => {
  const { embedder, started } = await fake(t, {}, { requestTimeoutMs: 400 });
  const results = await embedder.embed([{ text: "first" }, { text: "CRASH here" }, { text: "third" }, { text: "fourth" }, { text: "HANG here" }, { text: "THROW here" }]);
  assert.deepEqual(results.map((result) => has(result) ? "vector" : missOf(result)), ["vector", "ended-worker", "vector", "vector", "ended-worker", "ended-worker"]);
  assert.ok(Math.abs(dot(embeddedVector(results[2])!, fakeVector("third")) - 1) < 1e-5, "the vectors around it are the right ones");
  assert.equal(embedder.available(), true, "a bad text is not the worker failing");
  const pids = await started();
  assert.ok(pids.length >= 3, "a worker that stopped was started again");
  assert.ok(await until(() => pids.slice(0, -1).every((pid) => !alive(pid))), "no stopped or hung worker is left running");
});

test("a call stops after three texts end the worker, and nothing is paused for it", async (t) => {
  const { embedder } = await fake(t, { crashAll: true }, { maxBackoffMs: 60_000, backoffMs: 60_000 });
  const results = await embedder.embed([{ text: "a" }, { text: "b" }, { text: "c" }, { text: "d" }, { text: "e" }]);
  assert.deepEqual(results.map(missOf), ["ended-worker", "ended-worker", "ended-worker", "not-attempted", "not-attempted"]);
  assert.equal(embedder.acceptsBackgroundWork(), true, "another folder's indexing is not held up");
  assert.equal(embedder.available(), true, "nor are queries");
});

test("a run of bad chunks at the head of a folder does not hold back the healthy chunks behind it", async (t) => {
  const { embedder, base } = await fake(t);
  const files: Record<string, string> = {};
  for (let index = 0; index < 20; index++) files[`a${String(index).padStart(2, "0")}.md`] = `Unusual text number ${index} will CRASH the worker.\n`;
  for (let index = 0; index < 6; index++) files[`z${index}.md`] = `Healthy note number ${index} about the lease renewal.\n`;
  const folder = await folderWith(base, files);
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  const store = ConnectedFolderIndexStore.open(folder.connectedFolderRoot, { create: false })!;
  t.after(() => store.close());
  assert.equal(store.countVectors(llamaEmbedderId), 6, "every healthy chunk is embedded in the first pass");
  assert.equal(embedder.acceptsBackgroundWork(), true);
});

test("a non-finite or zero vector is a worker failure, never a text without a vector", async (t) => {
  const { embedder, base } = await fake(t);
  const folder = await folderWith(base, { "a.md": "Text that comes back as NAN from the GPU.\n", "b.md": "A healthy note.\n" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  const results = await embedder.embed([{ text: "fine" }, { text: "NAN" }]);
  assert.deepEqual(results.map(missOf), ["not-attempted", "not-attempted"], "the whole malformed answer is dropped");
  assert.equal(embedder.unavailableReason(), "paused");
  assert.match(embedder.lastFailure() ?? "", /malformed/);
  await until(() => embedder.available());
  await index.sync(folder);
  const store = ConnectedFolderIndexStore.open(folder.connectedFolderRoot, { create: false })!;
  t.after(() => store.close());
  assert.equal(store.countEmbedded(llamaEmbedderId) - store.countVectors(llamaEmbedderId), 0, "nothing is recorded as having no vector");
});

test("a query waits only a couple of seconds, then search answers by words and says so", async (t) => {
  const { embedder, base } = await fake(t, {}, { requestTimeoutMs: 20_000, queryBudgetMs: 300, queryStartBudgetMs: 300 });
  const folder = await folderWith(base, { "lease.md": "The lease renewal is due in March.\n" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  // Indexing work hangs in the worker; a query behind it must not wait for it.
  void embedder.embed([{ text: "HANG in indexing" }]);
  await new Promise((resolve) => setTimeout(resolve, 100));
  const started = Date.now();
  const result = await index.recall(folder, "lease renewal", { refresh: "background" });
  assert.ok(Date.now() - started < 2_000, `answered in ${Date.now() - started} ms`);
  assert.equal(result.coverage.ranking, "lexical");
  assert.equal(result.coverage.lexicalOnlyReason, "embedder-not-ready");
  assert.equal(result.hits[0]?.source === "file" && result.hits[0].path, "lease.md", "the words still find it");
});

test("the self-test refuses wrong vectors on the CPU: the index ranks by words, says why, and tries again later", async (t) => {
  const { embedder, base } = await fake(t, { selfTest: "wrong" }, { slowRetryMs: [400] });
  const folder = await folderWith(base, { "notes.md": "# Henderson\n\nThe renewal contract is still unsigned.\n" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(embedder.unavailableReason(), "self-test-failed");
  assert.equal(embedderUnavailableReason(embedder), "self-test-failed");
  const store = ConnectedFolderIndexStore.open(folder.connectedFolderRoot, { create: false })!;
  assert.equal(store.countEmbedded(llamaEmbedderId), 0, "no vector, and no 'seen without a vector' either");
  store.close();
  const status = index.status(folder);
  assert.equal(status.state, "words-only");
  assert.equal(status.embedderUnavailableReason, "self-test-failed");
  assert.match(status.embedderDetail ?? "", /self-test/, "the status keeps a trace of why");
  const result = await index.recall(folder, "renewal contract");
  assert.equal(result.hits[0]?.reasons.join(), "lexical");
  assert.ok(await until(() => embedder.available(), 2_000), "the verdict is tried again on the slow schedule");
});

test("the self-test holds a full-length text, so a fault only on full-length input is caught at start", async (t) => {
  const longest = Math.max(...embedderSelfTest.map((item) => item.text.length));
  assert.ok(longest > 2_000, "one stored text fills the context (505 tokens)");
  const asFake = (items: typeof embedderSelfTest) => items.map((item) => ({ text: item.text, vector: Array.from(fakeVector(item.text) as Float32Array) }));
  const shorter = embedderSelfTest.filter((item) => item.text.length < longest);
  const { embedder: without } = await fake(t, { wrongAbove: 2_000 }, { selfTest: asFake(shorter), slowRetryMs: [60_000] });
  await without.embed([{ text: "renewal contract" }]);
  assert.equal(without.available(), true, "the shorter texts alone miss the fault");
  const { embedder } = await fake(t, { wrongAbove: 2_000 }, { selfTest: asFake(embedderSelfTest), slowRetryMs: [60_000] });
  const [result] = await embedder.embed([{ text: "renewal contract" }]);
  assert.equal(has(result), false);
  assert.equal(embedder.unavailableReason(), "self-test-failed", "the full-length text catches it");
});

test("wrong vectors on the GPU are tried once on the CPU, which then serves the run", async (t) => {
  const { embedder, starts } = await fake(t, { selfTest: "wrong-on-gpu" }, { gpu: true });
  const [result] = await embedder.embed([{ text: "a" }]);
  assert.ok(has(result), "the CPU passed and answered");
  assert.deepEqual((await starts()).map((start) => start.mode), ["gpu", "cpu"]);
  assert.match(embedder.lastFailure() ?? "", /CPU/);
  await embedder.close();
});

test("a self-test that throws is a load failure with a pause, not a verdict", async (t) => {
  const { embedder } = await fake(t, { selfTest: "throw" });
  assert.deepEqual((await embedder.embed([{ text: "a" }])).map(missOf), ["not-attempted"]);
  assert.equal(embedder.unavailableReason(), "paused");
  assert.match(embedder.lastFailure() ?? "", /allocation/, "the worker's own detail is kept");
});

test("a missing, damaged, or unloadable model is said plainly and tried again only slowly", async (t) => {
  const missing = new LlamaIndexEmbedder({ entry: fakeEntry, modelPath: join(tmpdir(), "amplefile-no-such-model.gguf"), runtimeSupport: { tooOld: false, requirement: null } });
  t.after(() => missing.close());
  assert.equal(missing.unavailableReason(), "model-missing");
  assert.deepEqual((await missing.embed([{ text: "x" }])).map(missOf), ["not-attempted"], "nothing is started for a missing model");

  const { embedder: damaged } = await fake(t, { unavailable: "model-damaged" });
  await damaged.embed([{ text: "x" }]);
  assert.equal(damaged.unavailableReason(), "model-damaged");

  const { embedder: noRuntime } = await fake(t, { unavailable: "no-runtime" }, { slowRetryMs: [300] });
  await noRuntime.embed([{ text: "x" }]);
  assert.equal(noRuntime.unavailableReason(), "no-runtime");
  assert.match(noRuntime.lastFailure() ?? "", /fake detail/);
  assert.ok(await until(() => noRuntime.available(), 2_000), "and is tried again later in the run");

  const { embedder: crashing, started } = await fake(t, { exitOnLoad: true }, { slowRetryMs: [60_000] });
  for (let attempt = 0; attempt < 5; attempt++) {
    await crashing.embed([{ text: "x" }]);
    await until(() => crashing.available() || crashing.unavailableReason() === "no-runtime", 500);
  }
  assert.equal(crashing.unavailableReason(), "no-runtime", "a worker that stops while loading three times in a row is held back");
  assert.equal((await started()).length, 3);
});

test("a system older than the prebuilt binaries support never starts the worker", async (t) => {
  const { embedder, base, started } = await fake(t, {}, { runtimeSupport: { tooOld: true, requirement: "macOS 14.0 or later" } });
  assert.equal(embedder.unavailableReason(), "system-too-old");
  const folder = await folderWith(base, { "a.md": "Some prose.\n" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.deepEqual(await started(), []);
  const status = index.status(folder);
  assert.equal(status.embedderUnavailableReason, "system-too-old");
  assert.equal(status.embedderRequirement, "macOS 14.0 or later");
  assert.equal(describeEmbedderUnavailable("system-too-old", status.embedderRequirement), "ranking by meaning needs macOS 14.0 or later");
  // The check itself: macOS 13 is too old for binaries that need 14; 14 and 15 are not; Linux has no recorded floor yet.
  assert.equal(indexRuntimeSupport("darwin", "arm64", "13.6").tooOld, true);
  assert.equal(indexRuntimeSupport("darwin", "arm64", "14.0").tooOld, false);
  assert.equal(indexRuntimeSupport("darwin", "arm64", "15.2").requirement, "macOS 14.0 or later");
  assert.equal(indexRuntimeSupport("linux", "x64", "6.1").tooOld, false);
});

test("a platform with no prebuilt binary is refused up front, and the status says which mode the worker runs in", async (t) => {
  assert.deepEqual(indexRuntimeSupport("freebsd", "x64", null), { tooOld: false, unsupported: true, requirement: null });
  const { embedder: unsupported, started } = await fake(t, {}, { runtimeSupport: { tooOld: false, unsupported: true, requirement: null } });
  assert.equal(unsupported.unavailableReason(), "platform-unsupported");
  assert.deepEqual((await unsupported.embed([{ text: "x" }])).map(missOf), ["not-attempted"]);
  assert.deepEqual(await started(), [], "nothing is tried");
  assert.equal(describeEmbedderUnavailable("platform-unsupported"), "ranking by meaning has no build for this kind of computer");
  const { embedder, base } = await fake(t, {}, { gpu: true, idleMs: 100 });
  assert.equal(embedder.mode(), null);
  const folder = await folderWith(base, { "a.md": "Some prose.\n" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(index.status(folder).embedderMode, "gpu");
  assert.ok(await until(() => embedder.mode() === "gpu"), "the last mode is kept while no worker runs");
});

test("a Chats-only scope (the AmpleFile Agent's) embeds through the worker, and words-only is said plainly", async (t) => {
  const { embedder, base } = await fake(t);
  const root = join(base, "agent");
  await mkdir(root);
  configureAmpleFileStateRoot(join(base, "state"));
  const conversation = await createConversation(root, "Henderson follow-up");
  await appendMessage(root, conversation.id, { id: "m1", role: "assistant", content: "The Henderson renewal contract is still unsigned.", createdAt: new Date().toISOString() });
  const scope = { id: "space-00000000000000a7", connectedFolderRoot: root, chatsOnly: true };
  const index = quietIndex(embedder, scope);
  t.after(() => index.close());
  await index.sync(scope);
  const status = index.status(scope);
  assert.deepEqual(status.files && Object.values(status.files).reduce((sum, value) => sum + value, 0), 0, "no file is walked");
  assert.deepEqual(status.chunks, { total: 1, embedded: 1, embeddable: 1, withoutVector: 0 }, "the Chat's text is embedded with schema 7's storage");
  const result = await index.recall(scope, "renewal contract", { kinds: ["chats"], refresh: "background" });
  assert.equal(result.coverage.ranking, "hybrid");
  assert.equal(result.hits[0]?.source, "chat");
  // With no embedder, the Agent's own-Chats line says words only, and why.
  const line = chatsCoverageLine(1, { ...status, ranking: "lexical", lexicalOnlyReason: "embedder-unavailable", embedderUnavailableReason: "system-too-old", embedderRequirement: "macOS 14.0 or later" } as never);
  assert.match(line, /Ranked by words only: ranking by meaning needs macOS 14\.0 or later\./);
});

test("a stopped worker whose exit is never reported does not stop embedding", async (t) => {
  const { embedder } = await fake(t, {}, {
    idleMs: 50, exitWaitMs: 100,
    // A launcher whose processes never report their exit.
    launcher: (entry) => { const real = nodeIndexWorkerLauncher(entry); return { ...real, onExit: () => undefined }; },
  });
  assert.ok(embeddedVector((await embedder.embed([{ text: "a" }]))[0]));
  await new Promise((resolve) => setTimeout(resolve, 150));
  const started = Date.now();
  assert.ok(embeddedVector((await embedder.embed([{ text: "b" }]))[0]), "a new worker starts after the bounded wait");
  assert.ok(Date.now() - started < 3_000);
  await embedder.close();
});

test("a chunk that ends the worker in two passes is kept without a vector, and the chunks behind it are embedded", async (t) => {
  const { embedder, base } = await fake(t);
  const folder = await folderWith(base, { "a-poison.md": "This chunk will CRASH the worker.\n", "b-good.md": "The renewal contract is still unsigned.\n", "c-good.md": "Another note about the lease.\n" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  let status = index.status(folder);
  assert.deepEqual(status.chunks, { total: 3, embedded: 2, embeddable: 3, withoutVector: 0 }, "one strike only holds the chunk back; the rest are embedded");
  assert.equal(status.state, "partial");
  await index.sync(folder);
  status = index.status(folder);
  assert.deepEqual(status.chunks, { total: 3, embedded: 3, embeddable: 3, withoutVector: 1 }, "a second pass's strike records it without a vector");
  assert.equal(status.state, "complete");
  const store = ConnectedFolderIndexStore.open(folder.connectedFolderRoot, { create: false })!;
  t.after(() => store.close());
  assert.equal(store.chunksToEmbed(llamaEmbedderId, 10, 99).length, 0, "not offered again before its slow retry");
  assert.equal(store.chunksToEmbed(llamaEmbedderId, 10, 99, Date.now() + 7 * 60 * 60_000).length, 1, "offered again once its slow retry is due");
});

test("a folder whose text only ends the worker waits longer each pass, and holds back no other folder", async (t) => {
  const { embedder, base, started } = await fake(t);
  const files: Record<string, string> = {};
  for (let index = 0; index < 12; index++) files[`a${index}.md`] = `Unusual text number ${index} will CRASH the worker.\n`;
  const bad = await folderWith(base, files);
  const goodRoot = join(base, "good");
  await mkdir(goodRoot);
  await writeFile(join(goodRoot, "lease.md"), "A note about the lease renewal.\n");
  const good = { id: "space-00000000000000a2", connectedFolderRoot: goodRoot };
  const index = new ConnectedFolderIndexService({ embedder, resolve: async (id) => id === good.id ? good : bad, delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 }, extract: { pdf: null } });
  t.after(() => index.close());
  const meta = (key: string) => {
    const store = ConnectedFolderIndexStore.open(bad.connectedFolderRoot, { create: false })!;
    try { return Number(store.getMeta(key) ?? 0); } finally { store.close(); }
  };
  const expire = () => {
    const store = ConnectedFolderIndexStore.open(bad.connectedFolderRoot, { create: false })!;
    store.setMeta("embedHoldUntil", "0");
    store.close();
  };
  let before = Date.now();
  await index.sync(bad);
  const firstStarts = (await started()).length;
  assert.ok(firstStarts > 1, "the pass tried the folder's text");
  assert.equal(meta("embedHoldPasses"), 1);
  assert.ok(Math.abs(meta("embedHoldUntil") - before - 60_000) < 5_000, "the first wait is a minute");
  await index.sync(bad);
  assert.equal((await started()).length, firstStarts, "a pass inside the wait starts no worker");
  await index.sync(good);
  assert.equal(index.status(good).chunks?.embedded, 1, "another folder embeds while this one waits");
  assert.equal((await embedder.embed([{ text: "a query" }], undefined, { priority: "query" })).filter(has).length, 1, "and queries are answered");
  expire();
  before = Date.now();
  await index.sync(bad);
  assert.equal(meta("embedHoldPasses"), 2);
  assert.ok(Math.abs(meta("embedHoldUntil") - before - 120_000) < 5_000, "the next wait is twice as long");
  await writeFile(join(bad.connectedFolderRoot, "z-good.md"), "A healthy note about the renewal.\n");
  expire();
  await index.sync(bad);
  assert.equal(meta("embedHoldPasses"), 0, "a vector made ends the waiting");
  assert.equal(index.status(bad).chunks?.embedded, 13);
});

test("a healthy chunk whose worker died for other reasons is tried again next pass", async (t) => {
  const { embedder, base, modelPath } = await fake(t);
  const folder = await folderWith(base, { "a.md": "A note about the lease renewal.\n" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  // The first pass's worker dies on everything (memory pressure, say); the next is healthy.
  await writeFile(modelPath, JSON.stringify({ crashAll: true }));
  await index.sync(folder);
  assert.equal(index.status(folder).chunks?.embedded, 0);
  await writeFile(modelPath, JSON.stringify({}));
  // The folder waits a minute after a pass that made no vector; the minute passes.
  const store = ConnectedFolderIndexStore.open(folder.connectedFolderRoot, { create: false })!;
  store.setMeta("embedHoldUntil", "0");
  store.close();
  await index.sync(folder);
  assert.deepEqual(index.status(folder).chunks, { total: 1, embedded: 1, embeddable: 1, withoutVector: 0 });
});

test("closing stops a request in flight and ends the worker", async (t) => {
  const { embedder, started } = await fake(t, {}, { requestTimeoutMs: 60_000 });
  const pending = embedder.embed([{ text: "HANG forever" }]);
  assert.ok(await until(async () => (await started()).length === 1));
  const [pid] = await started();
  await new Promise((resolve) => setTimeout(resolve, 100));
  await embedder.close();
  assert.deepEqual((await pending).map(missOf), ["not-attempted"], "the waiting request settles");
  assert.equal(alive(pid!), false, "the worker is gone by the time close returns");
  assert.equal(embedder.available(), false, "a closed embedder takes no more work");
});

test("a worker that ignores SIGTERM is killed before another starts", async (t) => {
  const { embedder, started } = await fake(t, { ignoreTerm: true }, { idleMs: 100, exitWaitMs: 300 });
  await embedder.embed([{ text: "a" }]);
  const [first] = await started();
  await new Promise((resolve) => setTimeout(resolve, 150));
  await embedder.embed([{ text: "b" }]);
  const pids = await started();
  assert.equal(pids.length, 2);
  assert.equal(alive(first!), false, "the first was gone before the second started");
});

test("a query goes ahead of indexing work waiting for the worker", async (t) => {
  const { embedder } = await fake(t, { slowMs: 30 });
  const order: string[] = [];
  const background = embedder.embed(Array.from({ length: 16 }, (_, index) => ({ text: `chunk ${index}` }))).then(() => order.push("background"));
  await new Promise((resolve) => setTimeout(resolve, 150));
  const query = embedder.embed([{ text: "the query" }], undefined, { priority: "query" }).then((results) => { assert.ok(has(results[0])); order.push("query"); });
  await Promise.all([background, query]);
  assert.deepEqual(order, ["query", "background"], "the query waited for at most one small request of indexing work");
  // A query of many texts goes in requests of the usual size, never one the worker would cut short.
  const many = await embedder.embed(Array.from({ length: 21 }, (_, index) => ({ text: `query ${index}` })), undefined, { priority: "query" });
  assert.equal(many.filter(has).length, 21);
  assert.equal(embedder.available(), true);
});

test("the worker never outlives a host that died", { skip: process.platform === "win32" ? "uses signals" : false }, async (t) => {
  const { base, modelPath, started } = await fake(t);
  const script = join(base, "host.mts");
  await writeFile(script, `
import { LlamaIndexEmbedder } from ${JSON.stringify(join(repo, "src/local/index/embedder.ts"))};
const embedder = new LlamaIndexEmbedder({ entry: ${JSON.stringify(fakeEntry)}, modelPath: ${JSON.stringify(modelPath)}, selfTest: ${JSON.stringify(fakeSelfTest)}, gpu: false, runtimeSupport: { tooOld: false, requirement: null } });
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

test("indexing threads are a small share of the computer, and the GPU needs memory and mains power", () => {
  assert.equal(defaultIndexThreads(2), 1);
  assert.equal(defaultIndexThreads(8), 2);
  assert.equal(defaultIndexThreads(12), 3);
  assert.equal(defaultIndexThreads(64), 4);
  const gib = 1024 ** 3;
  assert.equal(defaultUseGpu({ memoryBytes: 8 * gib }), false);
  assert.equal(defaultUseGpu({ memoryBytes: 16 * gib }), true);
  assert.equal(defaultUseGpu({ memoryBytes: 32 * gib, onBattery: true }), false);
});

test("the recall tool and the CLI say which model ranked and why ranking is by words only", () => {
  const files = { indexed: 3, pending: 0, "not-downloaded": 0, binary: 0, "too-large": 0, unsupported: 0, unreadable: 0 };
  const base = { query: "q", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 } };
  const folders = { complete: 1, wordsOnly: 0, partial: 0, notIndexed: 0, failed: 0 };
  const hybrid = coverageLine("folder", { ...base, coverage: { complete: true, folders, files, ranking: "hybrid", embedder: llamaEmbedderId, withoutVector: 2, staleHits: 0, running: false } } as never);
  assert.match(hybrid, /Ranked by words and meaning \(Granite Embedding multilingual model\)\. 2 passages could not be ranked by meaning, only by words\./);
  const missing = coverageLine("folder", { ...base, coverage: { complete: false, folders, files, ranking: "lexical", lexicalOnlyReason: "embedder-unavailable", embedderUnavailableReason: "model-missing", staleHits: 0, running: false } } as never);
  assert.match(missing, /Ranked by words only: the search model is missing from this copy of AmpleFile\./);
  const old = coverageLine("folder", { ...base, coverage: { complete: false, folders, files, ranking: "lexical", lexicalOnlyReason: "embedder-unavailable", embedderUnavailableReason: "system-too-old", embedderRequirement: "macOS 14.0 or later", staleHits: 0, running: false } } as never);
  assert.match(old, /Ranked by words only: ranking by meaning needs macOS 14\.0 or later\./);
  const slow = coverageLine("folder", { ...base, coverage: { complete: true, folders, files, ranking: "lexical", lexicalOnlyReason: "embedder-not-ready", staleHits: 0, running: false } } as never);
  assert.match(slow, /Ranked by words only: ranking by meaning was not ready in time; search again in a moment\./);
});

// Opt-in: the real model, only when it is prepared (npm run desktop:index-model); a fresh checkout skips this.
const realModel = resolveIndexModelPath();
test("the real model loads in its worker, passes its self-test, and truncates long input (real model; runs only after npm run desktop:index-model)", { skip: existsSync(realModel) ? false : "the index model is not prepared (npm run desktop:index-model)" }, async (t) => {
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
  assert.equal(embedder.available(), true, `the self-test passed (${embedder.unavailableReason()}: ${embedder.lastFailure()})`);
  assert.ok(has(dog) && has(vet) && has(tax) && has(longest) && has(special));
  assert.equal(embeddedVector(dog)!.length, 384);
  assert.ok(dot(embeddedVector(dog)!, embeddedVector(vet)!) > dot(embeddedVector(dog)!, embeddedVector(tax)!), "meaning, not words: the vet sentence is nearer");
  assert.equal(empty, null);
  // The stored self-test texts give their reference vectors through the whole host path.
  const again = await embedder.embed(embedderSelfTest.map((item) => ({ text: item.text })));
  embedderSelfTest.forEach((item, index) => {
    const reference = Float32Array.from(item.vector);
    const norm = Math.sqrt(dot(reference, reference));
    assert.ok(dot(embeddedVector(again[index])!, reference) / norm > embedderSelfTestMinimumCosine);
  });
});

test("a query that times out before its worker answers still unloads the idle model", async (t) => {
  const { embedder, started } = await fake(t, { slowMs: 250 }, { queryStartBudgetMs: 20, idleMs: 40, calibrationTexts: [] });
  assert.equal(missOf((await embedder.embed([{ text: "renewal" }], undefined, { priority: "query" }))[0]), "not-ready");
  assert.ok(await until(async () => (await started()).length === 1));
  const [pid] = await started();
  assert.ok(await until(() => !alive(pid!), 4_000), "the late answer starts idle shutdown");
});

test("an overdue content retry waits for an ordinary trigger when the model is unavailable", async (t) => {
  const { embedder, base, modelPath } = await fake(t);
  const folder = await folderWith(base, { "note.md": "A renewal contract." });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await rm(modelPath);
  await index.sync(folder);
  const store = ConnectedFolderIndexStore.open(folder.connectedFolderRoot)!;
  const [chunk] = store.chunksToEmbed(embedder.id, 1, 1);
  store.strikeChunk(chunk!.chunkId, embedder.id, 1, 0);
  store.strikeChunk(chunk!.chunkId, embedder.id, 2, 0);
  store.close();
  await index.sync(folder);
  assert.equal(index.status(folder).scheduled, false, "there is no one-second retry to repeat");
});
