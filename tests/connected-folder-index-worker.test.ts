import { optedInSearch, turnOnFolderSearch } from "./support/search-preferences.js";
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
import { defaultIndexThreads, defaultUseGpu, describeEmbedderUnavailable, dot, embeddedVector, embedderUnavailableReason, isEmbedMiss, LlamaIndexEmbedder, llamaEmbedderId, resolveIndexModelPath, type ConnectedFolderIndexEmbedder, type EmbedResult } from "../src/local/index/embedder.js";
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

interface FakeConfig { detail?: string; cpuFallback?: boolean; unavailable?: string; exitOnLoad?: boolean; selfTest?: "wrong" | "wrong-on-gpu" | "throw"; wrongAbove?: number; crashAll?: boolean; ignoreTerm?: boolean; slowMs?: number }

async function fake(t: { after: (fn: () => Promise<void>) => void }, config: FakeConfig = {}, options: ConstructorParameters<typeof LlamaIndexEmbedder>[0] = {}) {
  const base = await mkdtemp(join(tmpdir(), "amplefile-index-worker-test-"));
  t.after(() => rm(base, { recursive: true, force: true }));
  const pids = join(base, "pids");
  const modelPath = join(base, "model.json");
  await writeFile(modelPath, JSON.stringify({ ...config, pids }));
  const embedder = new LlamaIndexEmbedder({ entry: fakeEntry, modelPath, selfTest: fakeSelfTest, gpu: false, startTimeoutMs: 10_000, runtimeSupport: { tooOld: false, requirement: null }, ...options });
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
const quietIndex = (embedder: LlamaIndexEmbedder, folder: { id: string; connectedFolderRoot: string }) => new ConnectedFolderIndexService({ preferences: optedInSearch([folder.id]), embedder, resolve: async () => folder, delays: { shownMs: 60_000, changedMs: 60_000, turnMs: 60_000, retryMs: 60_000 }, extract: { pdf: null } });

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

test("an idle helper that exits clears its pending shutdown timer", async (t) => {
  const idleMs = 91_000;
  const set = t.mock.method(globalThis, "setTimeout");
  const clear = t.mock.method(globalThis, "clearTimeout");
  const { embedder, started } = await fake(t, {}, { idleMs });
  await embedder.embed([{ text: "answered" }]);
  const timer = set.mock.calls.find((call) => call.arguments[1] === idleMs)?.result;
  assert.ok(timer, "answering the last request armed idle shutdown");
  const [pid] = await started();
  assert.ok(pid);
  process.kill(pid, "SIGTERM");
  assert.ok(await until(() => !embedder.loaded()));
  assert.ok(clear.mock.calls.some((call) => call.arguments[0] === timer), "the exited helper has no pending idle wake-up");
});

test("a new helper repeats the self-test and reuses calibration and the verified model identity", async (t) => {
  const loads: unknown[] = [];
  const startup: unknown[] = [];
  const { embedder } = await fake(t, {}, { idleMs: 30, launcher: (entry) => {
    const child = nodeIndexWorkerLauncher(entry);
    return { ...child, send: (raw) => {
      const message = raw as { type: string; id?: unknown; verified?: unknown };
      if (message.type === "load") loads.push(message.verified);
      if (typeof message.id === "string") startup.push(message.id);
      child.send(raw);
    } };
  } });
  assert.ok(has((await embedder.embed([{ text: "first" }]))[0]));
  const anchors = embedder.calibration();
  assert.ok(anchors?.length);
  assert.ok(await until(() => !embedder.loaded()));
  assert.ok(has((await embedder.embed([{ text: "second" }]))[0]));
  assert.equal(embedder.calibration(), anchors);
  assert.deepEqual(loads, [undefined, { size: 1, mtimeMs: 1 }]);
  assert.deepEqual(startup, ["self-test", "calibration", "self-test"]);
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

test("an ambiguous batch is isolated once and a failed singleton is never repeated in the same call", async (t) => {
  const { embedder, started } = await fake(t, { crashAll: true });
  const results = await embedder.embed(["a", "b", "c", "d", "e"].map((text) => ({ text })));
  assert.deepEqual(results.map(missOf), Array(5).fill("ended-worker"));
  assert.equal((await started()).length, 6, "one ambiguous batch, its four singles, then the final singleton");
  assert.equal(embedder.available(), true);
});

test("later ordinary passes reach healthy chunks behind a run of helper endings", async (t) => {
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
  assert.equal(store.countVectors(llamaEmbedderId), 0, "the bound stopped the first pass");
  for (let pass = 0; pass < 5; pass++) await index.sync(folder);
  assert.equal(store.countVectors(llamaEmbedderId), 6);
  assert.equal(index.status(folder).chunks?.withoutVector, 20);
  assert.equal(embedder.available(), true);
});

test("a malformed answer ends its request and a fresh helper answers the next one", async (t) => {
  const { embedder, base } = await fake(t);
  const folder = await folderWith(base, { "a.md": "Text that comes back as NAN from the GPU.\n", "b.md": "A healthy note.\n" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  const results = await embedder.embed([{ text: "fine" }, { text: "NAN" }]);
  assert.ok(has(results[0]), "the healthy sibling succeeds when isolated");
  assert.equal(missOf(results[1]), "ended-worker");
  assert.equal(embedder.unavailableReason(), null);
  assert.match(embedder.lastFailure() ?? "", /malformed/);
  assert.ok(has((await embedder.embed([{ text: "healthy" }]))[0]));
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

test("a wrong CPU self-test leaves the index words-only for the run", async (t) => {
  const { embedder, base, started } = await fake(t, { selfTest: "wrong" });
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
  assert.equal(index.status(folder).scheduled, false);
  assert.equal((await started()).length, 1);
});

test("the self-test holds a full-length text, so a fault only on full-length input is caught at start", async (t) => {
  const longest = Math.max(...embedderSelfTest.map((item) => item.text.length));
  assert.ok(longest > 2_000, "one stored text fills the context (505 tokens)");
  const asFake = (items: typeof embedderSelfTest) => items.map((item) => ({ text: item.text, vector: Array.from(fakeVector(item.text) as Float32Array) }));
  const shorter = embedderSelfTest.filter((item) => item.text.length < longest);
  const { embedder: without } = await fake(t, { wrongAbove: 2_000 }, { selfTest: asFake(shorter) });
  await without.embed([{ text: "renewal contract" }]);
  assert.equal(without.available(), true, "the shorter texts alone miss the fault");
  const { embedder } = await fake(t, { wrongAbove: 2_000 }, { selfTest: asFake(embedderSelfTest) });
  const [result] = await embedder.embed([{ text: "renewal contract" }]);
  assert.equal(has(result), false);
  assert.equal(embedder.unavailableReason(), "self-test-failed", "the full-length text catches it");
});

test("wrong vectors on the GPU are tried once on the CPU, which then serves the run", async (t) => {
  const { embedder, starts } = await fake(t, { selfTest: "wrong-on-gpu" }, { gpu: true, idleMs: 30 });
  const [result] = await embedder.embed([{ text: "a" }]);
  assert.ok(has(result), "the CPU passed and answered");
  assert.deepEqual((await starts()).map((start) => start.mode), ["gpu", "cpu"]);
  assert.equal(embedder.lastFailure(), "start: gpu-self-test-failed");
  assert.ok(await until(() => !embedder.loaded()));
  assert.ok(has((await embedder.embed([{ text: "after idle" }]))[0]));
  assert.deepEqual((await starts()).map((start) => start.mode), ["gpu", "cpu", "cpu"]);
  await embedder.close();
});

test("two consecutive failed starts decide availability, and a good start resets the count", async (t) => {
  const { embedder, modelPath, started, base } = await fake(t, { selfTest: "throw" }, { idleMs: 30 });
  const config = JSON.parse(await readFile(modelPath, "utf8"));
  const attempt = async () => (await embedder.embed([{ text: "query" }], undefined, { priority: "query" }))[0];
  assert.equal(missOf(await attempt()), "not-attempted");
  assert.equal(embedder.unavailableReason(), null);
  await writeFile(modelPath, JSON.stringify({ pids: config.pids }));
  assert.ok(has(await attempt()));
  assert.ok(await until(() => !embedder.loaded()));
  await writeFile(modelPath, JSON.stringify({ pids: config.pids, exitOnLoad: true }));
  assert.equal(missOf(await attempt()), "not-attempted");
  assert.equal(embedder.unavailableReason(), null);
  assert.equal(missOf(await attempt()), "not-attempted");
  assert.equal(embedder.unavailableReason(), "no-runtime");
  const folder = await folderWith(base, { "note.md": "renewal contract" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  const result = await index.recall(folder, "renewal");
  assert.equal(result.coverage.ranking, "lexical");
  assert.equal(result.coverage.embedderUnavailableReason, "no-runtime");
  assert.equal(result.hits.length, 1);
  assert.equal(index.status(folder).scheduled, false);
  assert.equal((await started()).length, 4);
});

test("turning Search off and on keeps the helper's startup verdict until the app reopens", async (t) => {
  const cleanup: Array<() => Promise<void>> = [];
  t.after(async () => { for (const finish of cleanup.reverse()) await finish(); });
  const { embedder, modelPath, base, started } = await fake({ after: fn => { cleanup.push(fn); } }, { unavailable: "no-runtime" });
  const { startLocalApi } = await import("../src/local/server.js");
  const options = { port: 0, stateBase: join(base, "state"), connectedFolderBase: join(base, "folders"), loadEnv: false,
    createIndexHelpers: (previous: ConnectedFolderIndexEmbedder = embedder) => ({ embedder: previous, extract: { pdf: null } }) };
  const api = await startLocalApi(options);
  cleanup.push(() => api.close());
  const root = join(base, "notes");
  await mkdir(root);
  await writeFile(join(root, "memo.md"), "renewal contract");
  const { connectedFolder } = await api.actFacade.registerConnectedFolder({ connectedFolderRoot: root });
  await turnOnFolderSearch(api.origin, connectedFolder.id);
  const search = () => api.actFacade.search({ connectedFolder: connectedFolder.id, query: "renewal", ranked: true });
  assert.equal((await search()).ranked?.coverage.embedderUnavailableReason, "no-runtime");
  const config = JSON.parse(await readFile(modelPath, "utf8"));
  await writeFile(modelPath, JSON.stringify({ pids: config.pids }));
  for (const enabled of [false, true]) {
    const result = await fetch(api.origin + "/api/settings/search", {
      method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ enabled }),
    });
    assert.equal(result.status, 200);
  }
  assert.equal((await search()).ranked?.coverage.embedderUnavailableReason, "no-runtime");
  assert.equal((await started()).length, 1);
});

test("a launcher that throws counts once per start and logs only its fixed code", async (t) => {
  const warn = t.mock.method(console, "warn", () => {});
  let starts = 0;
  const { embedder } = await fake(t, {}, { launcher: () => { starts++; throw new Error("private-launcher-message"); } });
  for (let i = 0; i < 3; i++) await embedder.embed([{ text: "x" }]);
  assert.equal(starts, 2);
  assert.equal(embedder.unavailableReason(), "no-runtime");
  assert.deepEqual(warn.mock.calls.map((call) => call.arguments), [["AmpleFile's index worker: start: load-failed"]]);
});

test("a query that discovers a final start failure reports words-only coverage in that answer", async (t) => {
  const { embedder, modelPath, base } = await fake(t, {}, { idleMs: 30 });
  const folder = await folderWith(base, { "memo.md": "renewal contract" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(index.status(folder).ranking, "hybrid");
  assert.ok(await until(() => !embedder.loaded()));
  await writeFile(modelPath, JSON.stringify({ selfTest: "wrong" }));
  const result = await index.recall(folder, "renewal", { refresh: "background" });
  assert.equal(result.hits[0]?.reasons.join(), "lexical");
  assert.equal(result.coverage.embedderUnavailableReason, "self-test-failed");
  assert.equal(result.coverage.state, "words-only");
  assert.equal(result.coverage.vectors, "none");
});

test("a missing model, checksum mismatch or absent runtime is final for this run", async (t) => {
  const now = Date.now;
  let later = 0;
  t.mock.method(Date, "now", () => now() + later);
  for (const reason of ["model-missing", "model-damaged", "no-runtime"] as const) {
    const { embedder, modelPath, started } = await fake(t, { unavailable: reason });
    await embedder.embed([{ text: "x" }]);
    later += 7 * 24 * 60 * 60_000;
    assert.equal(embedder.unavailableReason(), reason);
    const config = JSON.parse(await readFile(modelPath, "utf8"));
    await writeFile(modelPath, JSON.stringify({ pids: config.pids }));
    assert.equal(missOf((await embedder.embed([{ text: "x" }]))[0]), "not-attempted");
    assert.equal((await started()).length, 1);
    assert.equal(embedder.lastFailure(), `start: ${reason}`);
  }
  const { embedder, modelPath, started } = await fake(t);
  const config = await readFile(modelPath);
  await rm(modelPath);
  assert.equal(embedder.unavailableReason(), "model-missing");
  await writeFile(modelPath, config);
  await embedder.embed([{ text: "x" }]);
  assert.deepEqual(await started(), []);
});

test("helper messages and document text never enter logs or embedderDetail", async (t) => {
  const warn = t.mock.method(console, "warn", () => {});
  const secret = "THROW private document contents";
  const { embedder, modelPath, base } = await fake(t, { unavailable: secret, detail: secret });
  const folder = await folderWith(base, { "note.md": secret });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(index.status(folder).embedderDetail, "start: load-failed");
  await writeFile(modelPath, JSON.stringify({ selfTest: "throw", detail: secret }));
  await index.sync(folder);
  assert.equal(index.status(folder).embedderDetail, "start: self-test-error");
  const fresh = (await fake(t)).embedder;
  const next = quietIndex(fresh, folder);
  t.after(() => next.close());
  await next.sync(folder);
  assert.equal(next.status(folder).embedderDetail, "request: failed");
  assert.deepEqual(warn.mock.calls.map((call) => call.arguments[0]), [
    "AmpleFile's index worker: start: load-failed", "AmpleFile's index worker: start: self-test-error", "AmpleFile's index worker: request: failed",
  ]);
});

test("the acknowledged CPU backend controls status and the self-test verdict after a GPU request", async (t) => {
  const { embedder, starts, base } = await fake(t, { cpuFallback: true }, { gpu: true, idleMs: 30 });
  const folder = await folderWith(base, { "note.md": "ordinary prose" });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.deepEqual((await starts()).map((start) => start.mode), ["gpu"]);
  assert.equal(index.status(folder).embedderMode, "cpu");
  assert.ok(await until(() => !embedder.loaded()));
  assert.equal(index.status(folder).embedderMode, "cpu");
  const bad = await fake(t, { cpuFallback: true, selfTest: "wrong" }, { gpu: true });
  await bad.embedder.embed([{ text: "x" }]);
  assert.equal(bad.embedder.unavailableReason(), "self-test-failed");
  assert.equal((await bad.started()).length, 1, "the wrong self-test already ran on the CPU");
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
  assert.deepEqual(status.chunks, { total: 1, embedded: 1, embeddable: 1, withVector: 1, withoutVector: 0 }, "the Chat's text is embedded with schema 7's storage");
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
  assert.deepEqual(status.chunks, { total: 3, embedded: 2, embeddable: 3, withVector: 2, withoutVector: 0 }, "the first ending leaves the passage pending");
  assert.equal(status.state, "partial");
  await index.sync(folder);
  status = index.status(folder);
  assert.deepEqual(status.chunks, { total: 3, embedded: 3, embeddable: 3, withVector: 2, withoutVector: 1 }, "the confirming try records it without a vector");
  assert.deepEqual([status.wordsComplete, status.vectors, status.complete, status.state], [true, "partial", false, "partial"]);
  const store = ConnectedFolderIndexStore.open(folder.connectedFolderRoot, { create: false })!;
  t.after(() => store.close());
  assert.deepEqual(store.chunksToEmbed(llamaEmbedderId, 10), []);
  assert.equal(store.chunksToEmbed("another-model", 10).length, 3, "a new model may try every passage");
  assert.equal(index.status(folder).scheduled, false);
  await writeFile(join(folder.connectedFolderRoot, "a-poison.md"), "Safe replacement text.");
  await index.sync(folder);
  assert.equal(index.status(folder).chunks?.withoutVector, 0, "new bytes get a new try");
});

test("nine consecutive solo helper endings leave the rest for an ordinary pass", async (t) => {
  const { base, embedder } = await fake(t);
  const folder = await folderWith(base, Object.fromEntries(Array.from({ length: 12 }, (_, i) => [`${i}.md`, `Passage ${i}`])));
  const tried: string[] = [];
  embedder.embed = async (inputs) => inputs.map(({ text }) => { tried.push(text); return { miss: "ended-worker" }; });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  await index.sync(folder);
  assert.equal(new Set(tried).size, 9);
  assert.equal(tried.length, 9);
  assert.equal(index.status(folder).scheduled, false);
  await index.sync(folder);
  assert.equal(index.status(folder).chunks?.withoutVector, 9);
  await index.sync(folder);
  await index.sync(folder);
  assert.equal(index.status(folder).chunks?.withoutVector, 12);
  assert.equal(tried.length, 24);
  const status = index.status(folder);
  assert.equal(status.running, false);
  assert.equal(status.scheduled, false);
  const line = chatsCoverageLine(0, status);
  assert.match(line, /Some text can only be found by its exact words/);
  assert.doesNotMatch(line, /being prepared|catching up/);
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
  await index.sync(folder);
  assert.deepEqual(index.status(folder).chunks, { total: 1, embedded: 1, embeddable: 1, withVector: 1, withoutVector: 0 });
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

test("indexing threads are a small share of the computer, and the GPU is preferred on either power source", () => {
  assert.equal(defaultIndexThreads(2), 1);
  assert.equal(defaultIndexThreads(8), 2);
  assert.equal(defaultIndexThreads(12), 3);
  assert.equal(defaultIndexThreads(64), 4);
  assert.equal(defaultUseGpu(), true);
});

test("the recall tool and the CLI say which model ranked and why ranking is by words only", () => {
  const files = { indexed: 3, pending: 0, "not-downloaded": 0, binary: 0, "too-large": 0, unsupported: 0, unreadable: 0 };
  const base = { query: "q", groups: [], notIndexed: [], searched: 1, withoutHits: 1, failed: [], leftOut: { workingCopies: 0, beyondLimit: 0 } };
  const folders = { complete: 1, wordsOnly: 0, partial: 0, notIndexed: 0, failed: 0 };
  const hybrid = coverageLine("folder", { ...base, coverage: { complete: true, folders, files, ranking: "hybrid", embedder: llamaEmbedderId, withoutVector: 2, staleHits: 0, running: false } } as never);
  assert.match(hybrid, /Smart Search matched words and meaning\. Some text can only be found by its exact words\./);
  assert.equal(describeEmbedderUnavailable("paused"), "the search model was unavailable for this search", "older coverage remains readable");
  const missing = coverageLine("folder", { ...base, coverage: { complete: false, folders, files, ranking: "lexical", lexicalOnlyReason: "embedder-unavailable", embedderUnavailableReason: "model-missing", staleHits: 0, running: false } } as never);
  assert.match(missing, /Smart Search matched words only\./);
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

test("an unavailable model charges no passage and schedules no pass", async (t) => {
  const { embedder, base, modelPath } = await fake(t);
  const folder = await folderWith(base, { "note.md": "A CRASH passage." });
  const index = quietIndex(embedder, folder);
  t.after(() => index.close());
  const model = await readFile(modelPath);
  await rm(modelPath);
  await index.sync(folder);
  assert.equal(index.status(folder).scheduled, false);
  // A fresh runtime with the same id tries the passage twice.
  await writeFile(modelPath, model);
  const fresh = (await fake(t)).embedder;
  const next = quietIndex(fresh, folder);
  t.after(() => next.close());
  await next.sync(folder);
  assert.equal(next.status(folder).chunks?.embedded, 0);
  await next.sync(folder);
  assert.equal(next.status(folder).chunks?.withoutVector, 1);
});
