/**
 * The index worker process (docs/index-and-recall.md): loads the embedding
 * model with llama.cpp and answers embedding requests, one at a time.
 *
 * It runs as an Electron utility process in the packaged app and as a forked
 * Node child in tests and the development API (index-worker-process.ts). The
 * host owns every decision: when to start it, the self-test of what it
 * answers, timeouts, and when to end it. This side only:
 *
 * - checks the model file against its pinned SHA-256 (skipped when the host
 *   says it already verified this very file in this run of the app);
 * - loads llama.cpp from the prebuilt binary only (`build: "never"`; nothing
 *   is ever compiled or downloaded), offloading to the GPU where the binary
 *   supports it and falling back to the CPU when that load fails;
 * - truncates each text to the model's context (llama.cpp does not, and
 *   past it aborts the whole process);
 * - exits when the host's end goes away, so it never outlives the app.
 *
 * Messages, host to worker:
 *   { type: "load", modelPath, sha256, verified?: { size, mtimeMs }, threads, gpu }
 *   { type: "embed", id, texts: string[] }
 * Worker to host:
 *   { type: "ready", gpu, threads, verified: { size, mtimeMs } }
 *   { type: "unavailable", reason, detail?, facts? }
 *   { type: "embedded", id, vectors: Array<number[] | null> }
 *   { type: "failed", id, detail?, facts? }
 * A `detail` is one of this file's fixed sentences; `facts` are only safe
 * facts of an error (failure-facts.ts), never a library's message, which can
 * quote the text it failed on or a path.
 */

import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { stat } from "node:fs/promises";
import { setPriority } from "node:os";
import { pipeline } from "node:stream/promises";
import { Worker } from "node:worker_threads";

import { errorFacts, type FailureFacts } from "./failure-facts.js";

type Message = Record<string, unknown>;

interface ParentPort {
  postMessage(message: unknown): void;
  on(event: "message", listener: (event: { data: unknown }) => void): void;
}

const parentPort = (process as unknown as { parentPort?: ParentPort }).parentPort;
const send = (message: Message): void => {
  if (parentPort) parentPort.postMessage(message);
  else if (process.connected) process.send?.(message);
};

/** Texts per request and characters per text; the host never sends more. */
const maxTexts = 64;
const maxCharacters = 8_000;
/** Room under the context for the model's own start and end tokens. */
const contextMargin = 4;

interface Loaded {
  model: { tokenize(text: string, specialTokens?: boolean): number[] };
  context: { getEmbeddingFor(input: number[]): Promise<{ vector: readonly number[] }>; dispose(): Promise<void> };
  contextSize: number;
}

let loaded: Loaded | null = null;
let busy: Promise<void> = Promise.resolve();

/** Only safe facts of an error (failure-facts.ts): a library's message can quote the text it failed on, or a path. */
function facts(error: unknown): FailureFacts {
  return errorFacts(error);
}

async function sha256Of(path: string): Promise<string> {
  const hash = createHash("sha256");
  await pipeline(createReadStream(path), hash);
  return hash.digest("hex");
}

async function load(message: Message): Promise<void> {
  const modelPath = String(message.modelPath ?? "");
  const info = await stat(modelPath).catch(() => null);
  if (!info?.isFile()) { send({ type: "unavailable", reason: "model-missing", detail: "The model file is missing." }); return; }
  const verified = message.verified as { size?: number; mtimeMs?: number } | undefined;
  const alreadyVerified = verified?.size === info.size && verified?.mtimeMs === info.mtimeMs;
  if (!alreadyVerified && await sha256Of(modelPath).catch(() => "") !== message.sha256) {
    send({ type: "unavailable", reason: "model-damaged", detail: "The model file does not match its pinned checksum." });
    return;
  }
  const threads = Math.max(1, Math.min(16, Math.trunc(Number(message.threads) || 1)));
  let llamaModule: typeof import("node-llama-cpp");
  try {
    llamaModule = await import("node-llama-cpp");
  } catch (error) {
    send({ type: "unavailable", reason: "no-runtime", facts: facts(error) });
    return;
  }
  let llama: Awaited<ReturnType<typeof llamaModule.getLlama>>;
  try {
    // Prebuilt binaries only: never compile, never download. Asking for no GPU
    // on Apple silicon would start a source build, so the CPU path loads the
    // same binary and offloads no layers instead.
    llama = await llamaModule.getLlama({
      gpu: "auto", build: "never", usePrebuiltBinaries: true, skipDownload: true,
      progressLogs: false, logLevel: llamaModule.LlamaLogLevel.error, maxThreads: threads,
    });
  } catch (error) {
    send({ type: "unavailable", reason: "no-runtime", facts: facts(error) });
    return;
  }
  const useGpu = message.gpu !== false && llama.gpu !== false;
  let model: Awaited<ReturnType<typeof llama.loadModel>>;
  try {
    model = await llama.loadModel({ modelPath, gpuLayers: useGpu ? "auto" : 0 });
  } catch (error) {
    if (!useGpu) { send({ type: "unavailable", reason: "load-failed", facts: facts(error) }); return; }
    try { model = await llama.loadModel({ modelPath, gpuLayers: 0 }); }
    catch (cpuError) { send({ type: "unavailable", reason: "load-failed", facts: facts(cpuError) }); return; }
  }
  const contextSize = Math.min(512, model.trainContextSize || 512);
  const context = await model.createEmbeddingContext({ contextSize, threads });
  loaded = { model: model as unknown as Loaded["model"], context: context as unknown as Loaded["context"], contextSize };
  send({ type: "ready", gpu: useGpu && model.gpuLayers > 0 ? llama.gpu : false, threads, verified: { size: info.size, mtimeMs: info.mtimeMs } });
}

async function embed(message: Message): Promise<void> {
  const id = message.id;
  if (!loaded) { send({ type: "failed", id, detail: "The model is not loaded." }); return; }
  const texts = Array.isArray(message.texts) ? message.texts.slice(0, maxTexts) : [];
  const vectors: Array<number[] | null> = [];
  try {
    for (const text of texts) {
      // Text is tokenized as plain text: a document that happens to contain a
      // special token's spelling is read as words, not as that token.
      let tokens = typeof text === "string" ? loaded.model.tokenize(text.slice(0, maxCharacters), false) : [];
      if (tokens.length > loaded.contextSize - contextMargin) tokens = tokens.slice(0, loaded.contextSize - contextMargin);
      if (!tokens.length) { vectors.push(null); continue; }
      const { vector } = await loaded.context.getEmbeddingFor(tokens);
      vectors.push(vector.length ? Array.from(vector) : null);
    }
  } catch (error) {
    send({ type: "failed", id, facts: facts(error) });
    return;
  }
  send({ type: "embedded", id, vectors });
}

function handle(message: unknown): void {
  if (!message || typeof message !== "object") return;
  const value = message as Message;
  busy = busy.then(async () => {
    if (value.type === "load" && !loaded) await load(value).catch((error: unknown) => send({ type: "unavailable", reason: "load-failed", facts: facts(error) }));
    else if (value.type === "embed") await embed(value);
  });
}

if (parentPort) {
  parentPort.on("message", (event) => handle(event.data));
} else {
  process.on("message", handle);
  // The host's end of the channel closed: it quit or died. Never linger.
  process.on("disconnect", () => process.exit(0));
}

// Belt and braces for a host that died without closing the channel (or a
// utility process whose parent went away): a changed parent means it is gone.
// Watched from a thread of its own, so a call into llama.cpp that never
// returns cannot keep this process alive after its parent.
try {
  const watchdog = new Worker(`
const { workerData } = require("node:worker_threads");
setInterval(() => { if (process.ppid !== workerData.parent) process.kill(process.pid, "SIGKILL"); }, 1000);`, { eval: true, workerData: { parent: process.ppid }, resourceLimits: { maxOldGenerationSizeMb: 16, maxYoungGenerationSizeMb: 4 } });
  watchdog.unref();
  watchdog.on("error", () => undefined);
} catch {
  const parent = process.ppid;
  setInterval(() => { if (process.ppid !== parent) process.exit(0); }, 2_000).unref();
}

// Indexing is background work: below the app and the person's other work.
try { setPriority(0, 10); } catch { /* Not permitted here; run at normal priority. */ }
