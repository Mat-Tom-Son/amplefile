import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import test from "node:test";
import { appendMessage, readConversation } from "../src/local/agent/chat-store.js";
import { boundedLiveTurnPresentation } from "../src/local/agent/turn-live-presentation.js";
import { parseAssistantPresentation } from "../src/local/agent/turn-presentation.js";
import { maxLiveTurnPresentationBytes } from "../src/shared/chat-presentation.js";
import { startLocalApi } from "../src/local/server.js";
import { AmpleFileTurnStore } from "../src/local/agent/turn-store.js";
import { startFakeEngineChats, type SendFrame } from "./support/engine.js";

test("live snapshots bound encoded bytes, preserve the active row and explicitly omit unavailable metadata", () => {
  const input = { text: "\u0000".repeat(500_000), workTrail: Array.from({ length: 100 }, (_, index) => ({
    id: `thinking:${index}`, kind: "thinking" as const, text: "\u0001".repeat(32_000), order: index,
    phase: index === 99 ? "streaming" as const : "complete" as const, ...(index === 99 ? { startedAt: 123 } : { durationMs: 1000 }),
  })), truncated: false };
  const result = boundedLiveTurnPresentation(input);
  assert.ok(Buffer.byteLength(JSON.stringify(result)) <= maxLiveTurnPresentationBytes);
  assert.equal(result.truncated, true); assert.equal(result.textTruncated, true);
  assert.equal(result.workTrail.at(-1)?.id, "thinking:99"); assert.equal(result.workTrail.at(-1)?.startedAt, 123);
  assert.equal(input.text.length, 500_000); assert.equal(input.workTrail.length, 100);
});

test("malformed new chronology metadata is discarded without inventing order for legacy text", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-order-validation-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const content = "First.\n\nLast.";
  const legacy = { version: 1, segments: [{ start: 0, end: 6, kind: "progress" }, { start: 8, end: 13, kind: "final" }], truncated: false };
  assert.deepEqual(parseAssistantPresentation(legacy, content), legacy);
  for (const order of [-1, 1.5, Infinity]) assert.equal(parseAssistantPresentation({ ...legacy, segments: legacy.segments.map((segment) => ({ ...segment, order })) }, content), undefined);
  assert.equal(parseAssistantPresentation({ ...legacy, segments: legacy.segments.map((segment) => ({ ...segment, order: 1 })) }, content), undefined);
  await appendMessage(root, "legacy", { id: "legacy", role: "assistant", content, createdAt: "now", workTrail: [{ kind: "tool", text: "Read a file", toolName: "read", phase: "complete" }] });
  assert.equal((await readConversation(root, "legacy"))[0]?.workTrail?.[0]?.order, undefined);
});

test("reconnect snapshots restore live steps and edit evidence without replay or a second turn", { timeout: 20_000 }, async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-live-reconnect-"));
  let held: SendFrame | undefined;
  const chats = await startFakeEngineChats((_messageId, send) => {
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "I will update notes.txt.", streaming: false });
    send("turn-item.updated", { id: "live-edit", type: "file_change", status: "completed", changes: [{ path: "notes.txt", operation: "update" }], diffStr: "-before\n+after" });
    send("turn-item.updated", { id: "r1", type: "reasoning", text: "Checking the changed file.", streaming: true });
    held = send;
  });
  const turnStore = await AmpleFileTurnStore.create({ stateRoot: join(root, "state") });
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "folders"), loadEnv: false, turnStore, engine: chats.engine });
  t.after(async () => { await api.close(); await chats.close(); await rm(root, { recursive: true, force: true }); });
  const created = await json(api.origin, "/api/connected-folders", { name: "Reconnect" });
  const conversation = await json(api.origin, `/api/connected-folders/${created.connectedFolder.id}/conversations`, {});
  const base = `/api/connected-folders/${created.connectedFolder.id}/conversations/${conversation.conversation.id}`;
  const accepted = await json(api.origin, `${base}/messages`, { content: "Update and check notes.txt.", requestId: "reconnect-request", userMessageId: "reconnect-user" });
  await until(() => !!held);
  const first = await snapshot(api.origin + base + "/events", "0");
  const second = await snapshot(api.origin + base + "/events", "99999999");
  assert.equal(first.turnId, accepted.taskId); assert.equal(second.turnId, accepted.taskId);
  assert.equal(second.running, true);
  assert.equal(second.presentation.text, second.text);
  const edit = second.presentation.workTrail.find((entry: any) => entry.id === "tool:live-edit");
  assert.equal(edit.phase, "complete"); assert.equal(edit.editDetail.path, "notes.txt"); assert.equal(edit.edit, undefined, "the diff is read on request, not carried in the snapshot");
  const detail = await json(api.origin, `${base}?${edit.editDetail.query}`); assert.match(detail.edit.diff, /\+after/);
  assert.equal(first.presentation.workTrail.find((entry: any) => entry.id === edit.id).order, edit.order);
  const thought = second.presentation.workTrail.find((entry: any) => entry.kind === "thinking");
  assert.ok(thought, "reasoning remains active in the reconnect snapshot");
  assert.ok(thought.startedAt);
  assert.equal(first.presentation.workTrail.find((entry: any) => entry.id === thought.id).startedAt, thought.startedAt);
  assert.ok(thought.order > edit.order);
  assert.equal(chats.calls.filter((call) => call.tag === "orchestration.launchThread").length, 1, "reconnect never starts another turn");
  held!("turn-item.updated", { id: "r1", type: "reasoning", text: "Checking the changed file.", streaming: false, status: "completed" });
  held!("turn-item.updated", { id: "m2", type: "assistant_message", text: "The file is updated.", streaming: false, phase: "final_answer" });
  held!("run.updated", { status: "completed" }, false);
  await until(() => turnStore.get(accepted.taskId)?.status === "succeeded");
  const saved = (await json(api.origin, base)).messages.find((message: any) => message.turnId === accepted.taskId && message.role === "assistant");
  assert.deepEqual(saved.assistantPresentation.segments.map((segment: any) => segment.kind), ["progress", "final"]);
  assert.ok(saved.assistantPresentation.segments.at(-1).order > thought.order);
  assert.equal(saved.workTrail.find((entry: any) => entry.toolName === "edit").order, edit.order);
});

async function json(origin: string, path: string, body?: Record<string, unknown>): Promise<any> {
  const response = await fetch(origin + path, body === undefined ? undefined : { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  const text = await response.text(); assert.equal(response.ok, true, text); return JSON.parse(text);
}
async function until(predicate: () => boolean): Promise<void> {
  for (let attempt = 0; attempt < 1000; attempt++) { if (predicate()) return; await delay(10); }
  throw new Error("Fixture did not reach its expected state.");
}
async function snapshot(url: string, cursor: string): Promise<any> {
  const controller = new AbortController();
  const response = await fetch(url, { headers: { "last-event-id": cursor }, signal: controller.signal });
  const reader = response.body!.getReader(); let text = "";
  try {
    for (;;) {
      const { value, done } = await reader.read(); if (done) throw new Error("Stream ended before snapshot");
      text += new TextDecoder().decode(value);
      const frames = text.split("\n\n").filter((frame) => frame.startsWith("data:") || frame.includes("\ndata:"));
      for (const frame of frames) {
        const line = frame.split("\n").find((line) => line.startsWith("data:"));
        if (!line) continue;
        let event; try { event = JSON.parse(line.slice(5)); } catch { continue; }
        assert.notEqual(event.type, "assistant_delta", "reconnect must not replay old deltas");
        assert.notEqual(event.type, "tool", "reconnect must not replay old tool events");
        if (event.type === "turn_snapshot") return event;
      }
    }
  } finally { controller.abort(); await reader.cancel().catch(() => undefined); }
}
