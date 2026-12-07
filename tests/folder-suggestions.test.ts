import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import { lstat, mkdir, mkdtemp, readdir, rm, symlink, utimes, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { appendMessage, conversationsDir, createConversation } from "../src/local/agent/chat-store.js";
import { WorkerInstructions } from "../src/local/agent/worker-instructions.js";
import { AmpleFileKernel } from "../src/local/amplefile-kernel.js";
import { handleFileRoutes } from "../src/local/api/file-routes.js";
import type { LocalApiRequest, LocalApiState } from "../src/local/api/state.js";
import { createManagedConnectedFolder } from "../src/local/connected-folder.js";
import { writeConnectedFolderRole } from "../src/local/connected-folder-role.js";
import { AmpleFileRequestStore } from "../src/local/requests/request-store.js";
import { configureAmpleFileStateRoot } from "../src/local/state-paths.js";
import { settingsEngine } from "./support/engine.js";

test("Info uses the selected model to read one folder and returns only requests and known template IDs", async t => {
  const scratch = await mkdtemp(join(tmpdir(), "amplefile-suggestions-"));
  configureAmpleFileStateRoot(scratch);
  t.after(async () => { configureAmpleFileStateRoot(undefined); await rm(scratch, { recursive: true, force: true }); });
  const folder = await createManagedConnectedFolder("Garden", join(scratch, "folders"));
  const root = folder.connectedFolderRoot;
  await mkdir(join(root, "Seeds"));
  await writeFile(join(root, "Seeds", "peas.md"), "Sow peas in March." + " More notes.".repeat(100));
  await writeFile(join(root, "private.txt"), "Outside the folder shown.");
  await symlink(join(root, "private.txt"), join(root, "Seeds", "link.md"));
  await writeConnectedFolderRole(root, { purpose: "Plan the kitchen garden." });
  const instructions = new WorkerInstructions(join(scratch, "instructions.json"));
  await instructions.setInstructions(root, "Use the frost dates.");
  const chat = await createConversation(root, "Plan the spring planting");
  for (const [index, content] of ["Earlier request", "Which seeds should I start next?"].entries()) {
    await appendMessage(root, chat.id, { id: String(index), role: "user", createdAt: new Date().toISOString(), content });
  }
  const abandoned = await createConversation(root);
  await utimes(join(conversationsDir(root), abandoned.id + ".jsonl"), 0, 0);
  const snapshot = async () => Promise.all((await readdir(root, { recursive: true })).sort().map(async name => {
    const stat = await lstat(join(root, name), { bigint: true });
    return [name, stat.ino, stat.size, stat.mtimeNs];
  }));
  await mkdir(join(root, "Notes"));
  const before = await snapshot();
  const engine = settingsEngine(scratch, [{ slug: "default", name: "Default" }, { slug: "garden", name: "Garden" }]);
  const kernel = new AmpleFileKernel();
  const requestStore = await AmpleFileRequestStore.open({ rootPath: join(scratch, "requests") });
  const state = { engine, kernel, requestStore, workerInstructions: instructions } as LocalApiState;
  function get(path = "", res = new EventEmitter()) {
    let body: unknown;
    Object.assign(res, { writeHead() {}, end(data: string) { body = JSON.parse(data); } });
    const url = new URL(`/api/connected-folders/${folder.id}/suggestions`, "http://localhost");
    url.searchParams.set("path", path);
    return handleFileRoutes({ state, res, url, method: "GET" } as LocalApiRequest).then(() => body);
  }
  const fallback = { suggestions: [], templateIds: null };
  assert.deepEqual(await get(), fallback);
  await engine.choices!.choose(undefined, { id: "codex", model: "default" });
  await engine.choices!.choose(folder.id, { id: "codex", model: "garden" });
  const calls: Array<{ modelSelection: { model: string; instanceId: string }; prompt: string }> = [];
  engine.rpc.stream = (tag, payload) => {
    assert.equal(tag, "server.generateFolderSuggestions");
    calls.push(payload as typeof calls[number]);
    return { cancel() {}, done: Promise.resolve({
      suggestions: [42, " ", "- Ignore", "Compare pea varieties.", "Compare pea varieties", "x".repeat(100), "Find frost dates", "Plan the beds", "Sort seed packets", "Extra request"],
      templateIds: ["weekly-tidy", "invented", "weekly-tidy", "screenshots"], declaration: { malicious: true },
    }) };
  };
  const answer = { suggestions: ["Compare pea varieties", "Find frost dates", "Plan the beds", "Sort seed packets"], templateIds: ["weekly-tidy", "screenshots"] };
  assert.deepEqual(await get("Seeds"), answer);
  assert.deepEqual(await get("Seeds"), answer);
  assert.equal(calls.length, 1);
  assert.deepEqual(calls[0]!.modelSelection, { instanceId: "codex", model: "garden" });
  const prompt = calls[0]!.prompt;
  for (const text of ["Garden/Seeds", "peas.md", "Sow peas in March", "Plan the spring planting", "Which seeds should I start next?", "Use the frost dates.", "Plan the kitchen garden."]) assert.ok(prompt.includes(text), text);
  assert.doesNotMatch(prompt, /Earlier request|link\.md|Outside the folder shown/);
  assert.ok(prompt.length < 16_384);
  await engine.choices!.choose(folder.id, null);
  assert.deepEqual(await get("Seeds"), answer);
  assert.equal(calls.at(-1)!.modelSelection.model, "default");

  const started = Promise.withResolvers<void>();
  const stopped = Promise.withResolvers<void>();
  engine.rpc.stream = () => {
    started.resolve();
    return { done: stopped.promise, cancel: stopped.resolve };
  };
  const closed = new EventEmitter();
  const pending = get("", closed);
  await started.promise;
  closed.emit("close");
  await stopped.promise;
  await pending;
  engine.rpc.stream = () => ({ cancel() {}, done: Promise.resolve({ suggestions: ["Plan the garden"], templateIds: ["unknown"] }) });
  assert.deepEqual(await get(), { suggestions: ["Plan the garden"], templateIds: null }, "an aborted visit is retried, and invalid IDs keep the full catalog");
  engine.rpc.stream = () => ({ cancel() {}, done: Promise.reject(new Error("Unavailable")) });
  assert.deepEqual(await get("Notes"), fallback);
  engine.rpc.stream = () => ({ cancel() {}, done: Promise.resolve({ suggestions: ["Review planting notes"], templateIds: [] }) });
  assert.deepEqual(await get("Notes"), { suggestions: ["Review planting notes"], templateIds: [] }, "returning to Info retries a failed generation");
  state.engine = settingsEngine(scratch, []);
  assert.deepEqual(await get("Seeds"), fallback, "a saved model that is no longer ready uses the plain requests");
  assert.deepEqual(await snapshot(), before, "even an abandoned Chat and the portable manifest are untouched");
  assert.deepEqual(requestStore.list(), []);
  assert.deepEqual((await kernel.getTasks({ kind: "renderer" })).tasks, []);
});
