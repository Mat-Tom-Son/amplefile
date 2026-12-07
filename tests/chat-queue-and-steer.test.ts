import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { startLocalApi, type LocalApiHandle } from "../src/local/server.js";
import { reply as says, startFakeEngineChats } from "./support/engine.js";

/**
 * Queue and steer from every window: a Chat's queued message is
 * held by the app, so every window shows it and it is sent when the turn ends
 * (never after a Stop); and the AmpleFile Agent's running turn takes a
 * steering message from the menu-bar panel.
 */

interface Harness {
  api: LocalApiHandle;
  /** What each turn sent the harness, in order. */
  requests: string[];
  /** Every message handed to a turn already running. */
  steered(): string[];
  /** Queue a reply; a held reply waits for `release()`. */
  reply(text: string, options?: { held?: boolean }): void;
  release(): void;
}

async function startHarness(t: { after: (fn: () => unknown) => void }, finishBeforeSteer?: string): Promise<Harness> {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-queue-steer-"));
  const replies: Array<{ text: string; held: boolean }> = [];
  let releaseHeld: (() => void) | null = null;
  const requests: string[] = [];
  const chats = await startFakeEngineChats((messageId, send, turn) => {
    requests.push(turn.text);
    const next = replies.shift() ?? { text: "Done.", held: false };
    const finish = () => says(next.text)(messageId, send, turn);
    if (next.held) releaseHeld = finish; else finish();
  }, { title: null, refuse: (_tag, payload) => {
    if (payload?.dispatchMode?.type === "steer_active" && payload.text === finishBeforeSteer) {
      releaseHeld?.();
      releaseHeld = null;
    }
  } });
  const api = await startLocalApi({ port: 0, stateBase: join(sandbox, "state"), connectedFolderBase: join(sandbox, "content"), loadEnv: false, engine: chats.engine });
  t.after(async () => {
    releaseHeld?.();
    await api.close().catch(() => undefined);
    await chats.close();
    await rm(sandbox, { recursive: true, force: true });
  });
  return {
    api,
    requests,
    steered: () => chats.calls
      .filter((call) => call.payload?.type === "message.dispatch" && call.payload.dispatchMode?.type !== "start_immediately")
      .map((call) => String(call.payload.text)),
    reply: (text, options = {}) => { replies.push({ text, held: options.held === true }); },
    release: () => {
      const release = releaseHeld;
      releaseHeld = null;
      release?.();
    },
  };
}

async function waitFor(predicate: () => boolean | Promise<boolean>, label: string, timeoutMs = 20_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!(await predicate())) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

async function call(api: LocalApiHandle, path: string, init: { method: string; body?: unknown }): Promise<{ status: number; body: any }> {
  const response = await fetch(new URL(path, api.origin), {
    method: init.method,
    headers: init.body === undefined ? {} : { "content-type": "application/json" },
    ...(init.body === undefined ? {} : { body: JSON.stringify(init.body) }),
  });
  return { status: response.status, body: await response.json().catch(() => null) };
}

async function transcript(api: LocalApiHandle, connectedFolderId: string, conversationId: string): Promise<Array<{ role: string; content: string; delivery?: string; interruption?: { message: string } }>> {
  return (await call(api, `/api/connected-folders/${connectedFolderId}/conversations/${conversationId}`, { method: "GET" })).body.messages;
}

test("a queued message is held by the app, replaced as it grows, and sent when the turn ends", { timeout: 60_000 }, async (t) => {
  const h = await startHarness(t);
  h.reply("First answer.", { held: true });
  h.reply("Second answer.");
  const { connectedFolder } = await h.api.actFacade.createConnectedFolder({ name: "Queue" });
  const sent = await h.api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content: "Start." });
  await waitFor(() => h.requests.length === 1, "the held turn");
  const queuePath = `/api/connected-folders/${connectedFolder.id}/conversations/${sent.conversationId}/queue`;

  const first = await call(h.api, queuePath, { method: "PUT", body: { content: "Then this.", expectedRevision: 0 } });
  assert.equal(first.status, 200);
  const grown = await call(h.api, queuePath, { method: "PUT", body: { content: "Then this.\nAnd that.", expectedRevision: first.body.revision } });
  assert.equal(grown.body.queued.content, "Then this.\nAnd that.", "the window's latest draft replaces the app's copy");
  assert.ok(grown.body.revision > first.body.revision, "every queue change gets a higher number");

  for (const method of ["PUT", "DELETE"]) {
    const stale = await call(h.api, queuePath, { method, body: { expectedRevision: first.body.revision, content: "Stale draft" } });
    assert.equal(stale.status, 409);
    assert.deepEqual([stale.body.code, stale.body.revision, stale.body.queued.content], ["queue_conflict", grown.body.revision, grown.body.queued.content]);
  }
  h.release();
  await waitFor(async () => (await transcript(h.api, connectedFolder.id, sent.conversationId)).some((message) => message.role === "assistant" && message.content === "Second answer."), "the queued message's turn");
  const messages = await transcript(h.api, connectedFolder.id, sent.conversationId);
  assert.deepEqual(messages.filter((message) => message.role === "user").map((message) => message.content), ["Start.", "Then this.\nAnd that."]);
  assert.match(h.requests.at(-1)!, /Then this\.\nAnd that\./);

  const idle = await h.api.actFacade.createConversation({ connectedFolder: connectedFolder.id });
  const idlePath = `/api/connected-folders/${connectedFolder.id}/conversations/${idle.conversation.id}/queue`;
  assert.equal((await call(h.api, idlePath, { method: "PUT", body: { content: "Now.", expectedRevision: 0 } })).status, 409, "an idle Chat sends instead");
  assert.equal((await call(h.api, idlePath, { method: "DELETE", body: { expectedRevision: 0 } })).body.queued, null, "an idle Chat holds nothing");
});

test("Stop holds the queued message for the person, and no later turn sends it", { timeout: 60_000 }, async (t) => {
  const h = await startHarness(t);
  h.reply("Never finished.", { held: true });
  h.reply("Answer to the unrelated message.");
  const { connectedFolder } = await h.api.actFacade.createConnectedFolder({ name: "Stopped" });
  const sent = await h.api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content: "Start." });
  await waitFor(() => h.requests.length === 1, "the held turn");
  const queuePath = `/api/connected-folders/${connectedFolder.id}/conversations/${sent.conversationId}/queue`;
  await call(h.api, queuePath, { method: "PUT", body: { content: "Not after a stop.", expectedRevision: 0 } });
  const chatPath = `/api/connected-folders/${connectedFolder.id}/conversations/${sent.conversationId}`;
  assert.equal((await call(h.api, chatPath, { method: "DELETE" })).status, 409, "the active Chat refuses deletion");

  assert.equal((await call(h.api, `/api/connected-folders/${connectedFolder.id}/conversations/${sent.conversationId}/abort`, { method: "POST" })).status, 200);
  await waitFor(async () => (await h.api.actFacade.turnStatus({ connectedFolder: connectedFolder.id, taskId: sent.taskId })).task.state === "aborted", "the stop");
  await new Promise((resolve) => setTimeout(resolve, 200));
  const stopped = await transcript(h.api, connectedFolder.id, sent.conversationId);
  const reply = stopped.find(message => message.role === "assistant")!;
  assert.ok(reply.interruption);
  assert.equal(reply.content, reply.interruption.message);
  const afterStop = stopped.filter(message => message.role === "user");
  assert.deepEqual(afterStop.map((message) => message.content), ["Start."], "nothing was sent after the stop");

  // The Stop came from another surface, so no window took the draft back. A
  // later, unrelated turn ending must not send it either.
  const unrelated = await h.api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, conversationId: sent.conversationId, content: "Something else." });
  await waitFor(async () => (await h.api.actFacade.turnStatus({ connectedFolder: connectedFolder.id, taskId: unrelated.taskId })).task.state === "succeeded", "the unrelated turn");
  await new Promise((resolve) => setTimeout(resolve, 200));
  const users = (await transcript(h.api, connectedFolder.id, sent.conversationId)).filter((message) => message.role === "user");
  assert.deepEqual(users.map((message) => message.content), ["Start.", "Something else."], "the held message never ran");
  const held = await call(h.api, queuePath, { method: "DELETE", body: { expectedRevision: 0 } });
  assert.equal(held.body.queued.held, true);
  assert.deepEqual((await call(h.api, queuePath, { method: "DELETE", body: { expectedRevision: held.body.revision } })).body.queued?.content, "Not after a stop.", "Cancel hands it back");
});

test("a queued message keeps the Workers it addresses with @", { timeout: 60_000 }, async (t) => {
  const h = await startHarness(t);
  h.reply("First.", { held: true });
  h.reply("Asked the Worker.");
  const { connectedFolder } = await h.api.actFacade.createConnectedFolder({ name: "Home" });
  const { connectedFolder: research } = await h.api.actFacade.createConnectedFolder({ name: "Research" });
  const sent = await h.api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content: "Start." });
  await waitFor(() => h.requests.length === 1, "the held turn");
  const queued = await call(h.api, `/api/connected-folders/${connectedFolder.id}/conversations/${sent.conversationId}/queue`, {
    method: "PUT",
    body: { expectedRevision: 0, content: "Then ask @Research for sources.", addressedConnectedFolderIds: [research.id] },
  });
  assert.equal(queued.status, 200);
  h.release();
  await waitFor(() => h.requests.length === 2, "the queued turn");
  assert.ok(h.requests[1]!.includes(research.id), "the addressed Worker's id reaches the model with the message");
});

test("the AmpleFile Agent's running turn takes a steering message from the panel", { timeout: 60_000 }, async (t) => {
  const h = await startHarness(t);
  h.reply("Working on it.", { held: true });
  h.reply("Adjusted.");
  const panel = await call(h.api, "/api/amplefile-agent/messages", { method: "POST", body: { content: "Plan my week.", newConversation: true } });
  assert.equal(panel.status, 202);
  await waitFor(() => h.requests.length === 1, "the held agent turn");

  const steered = await call(h.api, "/api/amplefile-agent/messages", {
    method: "POST",
    body: { content: "Leave Friday free.", delivery: "steer", conversationId: panel.body.conversationId, turnId: panel.body.taskId, requestId: "steer-panel-1" },
  });
  assert.equal(steered.status, 202);
  assert.equal(steered.body.delivery, "steer");
  assert.equal((await call(h.api, "/api/amplefile-agent/messages", {
    method: "POST",
    body: { content: "No.", delivery: "steer" },
  })).status, 400, "steering names the running Chat");
  await waitFor(() => h.steered().length === 1, "the steering message");
  assert.match(h.steered()[0]!, /Leave Friday free\./, "the message reached the running turn");
  assert.equal(h.requests.length, 1, "it started no turn of its own");
});

test("two simultaneous retries of one steer reach the turn once", { timeout: 60_000 }, async (t) => {
  const h = await startHarness(t);
  h.reply("Working.", { held: true });
  h.reply("Another turn.", { held: true });
  const { connectedFolder } = await h.api.actFacade.createConnectedFolder({ name: "Retry" });
  const sent = await h.api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content: "Start." });
  await waitFor(() => h.requests.length === 1, "the held turn");
  const path = `/api/connected-folders/${connectedFolder.id}/conversations/${sent.conversationId}/messages`;
  const body = { content: "Only once, please.", delivery: "steer", turnId: sent.taskId, requestId: "steer-retry-1", userMessageId: "message-steer-retry-1" };
  const [first, second] = await Promise.all([call(h.api, path, { method: "POST", body }), call(h.api, path, { method: "POST", body })]);
  assert.deepEqual([first.status, second.status], [202, 202]);
  assert.deepEqual([first.body.replayed, second.body.replayed].sort(), [false, true]);
  const steers = (await transcript(h.api, connectedFolder.id, sent.conversationId)).filter((message) => message.delivery === "steer");
  assert.equal(steers.length, 1);
  await waitFor(() => h.steered().length > 0, "the steering message");
  h.release();
  await waitFor(async () => (await h.api.actFacade.turnStatus({ connectedFolder: connectedFolder.id, taskId: sent.taskId })).task.state === "succeeded", "the steered turn to finish");
  const replay = await call(h.api, path, { method: "POST", body });
  assert.equal(replay.status, 202);
  assert.equal(replay.body.replayed, true);
  assert.equal(replay.body.taskId, sent.taskId);

  await h.api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, conversationId: sent.conversationId, content: "Something new." });
  await waitFor(() => h.requests.length === 2, "the next turn");
  assert.equal((await call(h.api, path, { method: "POST", body })).body.taskId, sent.taskId);
  const late = await call(h.api, path, { method: "POST", body: { ...body, requestId: "late", content: "For the earlier turn." } });
  assert.equal(late.status, 409);
  assert.equal(late.body.code, "turn_settled");
  assert.deepEqual(h.steered(), ["Only once, please."]);
});

test("a refused slash or late steer leaves no message or untracked turn", async t => {
  const h = await startHarness(t, "Too late.");
  h.reply("Finished.", { held: true });
  const { connectedFolder } = await h.api.actFacade.createConnectedFolder({ name: "Strict steer" });
  const sent = await h.api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content: "Start." });
  const path = `/api/connected-folders/${connectedFolder.id}/conversations/${sent.conversationId}/messages`;
  await waitFor(() => h.requests.length === 1, "the held turn");
  const steer = (content: string) => call(h.api, path, { method: "POST", body: { content, turnId: sent.taskId, requestId: content === "/compact" ? "slash" : "late", delivery: "steer" } });
  const slash = await steer("/compact");
  assert.deepEqual([slash.status, slash.body.code], [409, "steer_unavailable"]);
  // The Engine completes the run between the API's admission check and Engine dispatch.
  const late = await steer("Too late.");
  assert.deepEqual([late.status, late.body.code], [409, "turn_settled"]);
  await waitFor(async () => (await transcript(h.api, connectedFolder.id, sent.conversationId)).some(m => m.content === "Finished."), "the finished reply");
  assert.deepEqual((await transcript(h.api, connectedFolder.id, sent.conversationId)).filter(m => m.role === "user" || m.role === "assistant").map(m => m.content), ["Start.", "Finished."]);
  assert.equal(h.requests.length, 1);
});
