import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { startFakeEngineChats } from "./support/engine.js";
import { appendMessage, readConversation, type ChatMessage } from "../src/local/agent/chat-store.js";
import { parseAssistantPresentation } from "../src/local/agent/turn-presentation.js";
import { AmpleFileTurnStore } from "../src/local/agent/turn-store.js";
import { startLocalApi } from "../src/local/server.js";
import { maxAssistantPresentationSegments, maxChatToolEditDiffBytes, maxTurnToolEditDiffBytes, type AssistantPresentation } from "../src/shared/chat-presentation.js";

test("the local API persists a turn's edit evidence and its successful or interrupted segment metadata", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-presentation-"));
  // The first turn says what it will do, changes a file, and says it did; the second is still writing when it is stopped.
  const chats = await startFakeEngineChats((_messageId, send, turn) => {
    if (turn.text.includes("Hold the reply")) {
      send("turn-item.updated", { id: "held", type: "assistant_message", text: "The partial reply is still in progress.", streaming: true });
      return;
    }
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "I will update notes.txt.", streaming: false });
    send("turn-item.updated", { id: "f1", type: "file_change", status: "inProgress", fileName: "notes.txt" });
    send("turn-item.updated", { id: "f1", type: "file_change", status: "completed", fileName: "notes.txt", diffStr: "-red\n+blue" });
    send("turn-item.updated", { id: "m2", type: "assistant_message", text: "Updated notes.txt.", streaming: false });
    send("run.updated", { status: "completed" }, false);
  });
  const stateRoot = join(root, "state");
  const turnStore = await AmpleFileTurnStore.create({ stateRoot });
  const options = { port: 0, stateBase: stateRoot, connectedFolderBase: join(root, "connected-folders"), loadEnv: false, engine: chats.engine, turnStore };
  let api = await startLocalApi(options);
  t.after(async () => { await api.close(); await chats.close(); await rm(root, { recursive: true, force: true, maxRetries: 5 }); });
  const created = await json(api.origin, "/api/connected-folders", { name: "Presentation Connected Folder" });
  await writeFile(join(created.connectedFolder.connectedFolderRoot, "notes.txt"), "before\n");
  const conversation = await json(api.origin, `/api/connected-folders/${created.connectedFolder.id}/conversations`, {});
  const base = `/api/connected-folders/${created.connectedFolder.id}/conversations/${conversation.conversation.id}`;
  const accepted = await json(api.origin, `${base}/messages`, { content: "Update notes.txt.", requestId: "request-presentation", userMessageId: "message-presentation" });
  await until(() => turnStore.get(accepted.taskId)?.status === "succeeded");
  const completed = (await json(api.origin, base)).messages.find((message: ChatMessage) => message.role === "assistant") as ChatMessage;
  assert.equal(completed.content, "I will update notes.txt.\n\nUpdated notes.txt.");
  assert.deepEqual(completed.assistantPresentation?.segments.map((segment) => segment.kind), ["progress", "final"]);
  assert.equal(completed.workTrail?.find((entry) => entry.toolName === "edit")?.edit?.path, "notes.txt");
  assert.match(completed.workTrail?.find((entry) => entry.toolName === "edit")?.edit?.diff ?? "", /\+blue/);
  await until(async () => !(await api.kernel.getTasks({ kind: "renderer" })).tasks.some((task) => task.id === accepted.taskId));

  const held = await json(api.origin, `${base}/messages`, { content: "Hold the reply open.", requestId: "request-held", userMessageId: "message-held" });
  await until(() => turnStore.get(held.taskId)?.assistantText === "The partial reply is still in progress.");
  await json(api.origin, `${base}/abort`, {});
  await until(() => turnStore.get(held.taskId)?.status === "aborted");
  const stopped = (await json(api.origin, base)).messages.find((message: ChatMessage) => message.role === "assistant" && message.turnId === held.taskId) as ChatMessage;
  assert.equal(stopped.content, "The partial reply is still in progress.");
  assert.equal(stopped.interruption?.reason, "cancelled");
  assert.equal(stopped.interruption?.partialResponse, true, "the saved text is the harness's own reply so far");
  assert.deepEqual(stopped.assistantPresentation?.segments.map((segment) => segment.kind), ["progress"]);
  await api.close();
  api = await startLocalApi(options);
  const reopened = (await json(api.origin, base)).messages as ChatMessage[];
  assert.deepEqual(reopened.find((message) => message.id === completed.id), completed);
  assert.deepEqual(reopened.find((message) => message.id === stopped.id), stopped);
});

test("portable metadata rejects malformed ranges and unsafe edit paths, bounds diffs and strips raw extras", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-presentation-store-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const content = "Progress.\n\nDone.";
  const valid: AssistantPresentation = { version: 1, segments: [{ start: 0, end: 9, kind: "progress" }, { start: 11, end: content.length, kind: "final" }], truncated: false };
  assert.deepEqual(parseAssistantPresentation(valid, content), valid);
  for (const bad of [
    { ...valid, segments: [{ start: 1, end: content.length, kind: "final" }] },
    { ...valid, segments: [{ start: 0, end: content.length + 1, kind: "final" }] },
    { ...valid, segments: [{ start: 0, end: 9, kind: "final" }, { start: 11, end: content.length, kind: "progress" }] },
    { ...valid, segments: [{ start: 0, end: 9, kind: "progress" }] },
  ]) assert.equal(parseAssistantPresentation(bad, content), undefined);
  const tooMany = Array.from({ length: maxAssistantPresentationSegments + 1 }, () => "a");
  const everySegment = tooMany.map((_, index) => ({ start: index * 3, end: index * 3 + 1, kind: "progress" as const }));
  assert.equal(parseAssistantPresentation({ version: 1, segments: everySegment, truncated: false }, tooMany.join("\n\n")), undefined, "more segments than the limit are refused");
  const bounded: AssistantPresentation = { version: 1, segments: everySegment.slice(0, maxAssistantPresentationSegments), truncated: true };
  assert.deepEqual(parseAssistantPresentation(bounded, tooMany.join("\n\n")), bounded);
  // An edit as a turn records it: its diff already cut to the per-edit limit.
  const edit = { path: "notes.txt", diff: "é".repeat(maxChatToolEditDiffBytes / 2), firstChangedLine: 3, truncated: true };
  assert.equal(Buffer.byteLength(edit.diff), maxChatToolEditDiffBytes);
  const trail = Array.from({ length: 5 }, () => ({ kind: "tool" as const, text: "Edit finished", toolName: "edit", phase: "complete" as const,
    edit: { ...edit, patch: "private absolute headers", unrelated: "secret" }, raw: "should not persist" }));
  await appendMessage(root, "bounded", { id: "reply", role: "assistant", content, createdAt: "now", workTrail: trail, assistantPresentation: valid });
  const saved = (await readConversation(root, "bounded"))[0]!;
  assert.equal(saved.workTrail?.reduce((bytes, entry) => bytes + Buffer.byteLength(entry.edit?.diff ?? ""), 0), maxTurnToolEditDiffBytes);
  const disk = await readFile(join(root, ".amplefile", "conversations", "bounded.jsonl"), "utf8");
  assert.doesNotMatch(disk, /should not persist|private absolute headers|unrelated/);

  for (const path of ["../secret", "/private/secret", "C:/secret", "folder\\secret", ".AMPLEFILE/private", ".pi/private", ".work-fold/private"]) {
    await appendMessage(root, "unsafe", { id: path, role: "assistant", content, createdAt: "now", workTrail: [{ ...trail[0]!, edit: { ...edit, path } }] });
  }
  assert.ok((await readConversation(root, "unsafe")).every((message) => !message.workTrail?.[0]?.edit));
  await appendMessage(root, "legacy", { id: "legacy", role: "assistant", content: "Old plain reply.", createdAt: "now" });
  assert.equal((await readConversation(root, "legacy"))[0]?.assistantPresentation, undefined);
});

async function json(origin: string, path: string, body?: Record<string, unknown>): Promise<any> {
  const response = await fetch(`${origin}${path}`, body === undefined ? undefined : { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  const text = await response.text();
  assert.equal(response.ok, true, text);
  return JSON.parse(text);
}

async function until(predicate: () => boolean | Promise<boolean>, timeoutMs = 10_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!await predicate()) {
    if (Date.now() >= deadline) throw new Error("Timed out waiting for the turn to persist.");
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
}
