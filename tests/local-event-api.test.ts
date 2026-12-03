import assert from "node:assert/strict";
import test from "node:test";
import { mkdtemp, mkdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startLocalApi } from "../src/local/server.js";

test("multiplex transport retains renderer session/origin authorization and rejects arbitrary routes before streaming", async () => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-multiplex-auth-"));
  const agentDir = join(root, "agent"); await mkdir(agentDir);
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "connected-folders"), loadEnv: false,
    appMode: "desktop", sessionToken: "synthetic-renderer-session", piRuntimeProvider: { async resolveRuntime() { return { agentDir }; } },
  });
  const body = JSON.stringify({ subscriptions: [{ id: "control", path: "/api/amplefile-agent/control-events" }] });
  const controller = new AbortController();
  try {
    assert.equal((await fetch(`${api.origin}/api/events`, { method: "POST", headers: { "content-type": "application/json" }, body })).status, 401);
    const headers = { "content-type": "application/json", "x-amplefile-session": "synthetic-renderer-session" };
    assert.equal((await fetch(`${api.origin}/api/events`, { method: "POST", headers: { ...headers, origin: "https://untrusted.invalid" }, body })).status, 403);
    for (const path of ["/api/requests/private/answer", "https://example.invalid/", "/api/amplefile-agent/control-events?token=anything"]) {
      const response = await fetch(`${api.origin}/api/events`, { method: "POST", headers, body: JSON.stringify({ subscriptions: [{ id: "arbitrary", path }] }) });
      assert.equal(response.status, 400);
      assert.doesNotMatch(response.headers.get("content-type") ?? "", /event-stream/);
    }
    const oversized = await fetch(`${api.origin}/api/events`, { method: "POST", headers, body: JSON.stringify({ subscriptions: [], padding: "x".repeat(70_000) }) });
    assert.equal(oversized.status, 413);
    const response = await fetch(`${api.origin}/api/events`, { method: "POST", headers, body, signal: controller.signal });
    assert.equal(response.status, 200);
    const reader = response.body!.getReader();
    const frames = frameReader(reader);
    assert.match(await frames.next(), /^\{"connection":\{"id":"[0-9a-f-]{36}"\}\}$/, "the connection names itself first");
    const control = await frames.until((frame) => /"type":"reset"/.test(frame));
    assert.match(control, /"subscriptionId":"control"/);
    controller.abort(); await reader.cancel().catch(() => undefined); reader.releaseLock();
  } finally { controller.abort(); await api.close(); await rm(root, { recursive: true, force: true }); }
});

test("subscriptions are added to and removed from an open connection without reopening the others", { timeout: 20_000 }, async () => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-multiplex-update-"));
  const agentDir = join(root, "agent"); await mkdir(agentDir);
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "connected-folders"), loadEnv: false,
    appMode: "desktop", sessionToken: "synthetic-renderer-session", piRuntimeProvider: { async resolveRuntime() { return { agentDir }; } },
  });
  const headers = { "content-type": "application/json", "x-amplefile-session": "synthetic-renderer-session" };
  const controller = new AbortController();
  try {
    const response = await fetch(`${api.origin}/api/events`, { method: "POST", headers, signal: controller.signal,
      body: JSON.stringify({ subscriptions: [{ id: "control", path: "/api/amplefile-agent/control-events" }] }) });
    const reader = response.body!.getReader();
    const frames = frameReader(reader);
    const connectionId = (JSON.parse(await frames.next()) as { connection: { id: string } }).connection.id;
    await frames.until((frame) => frame === '{"subscriptionId":"control","ready":true}');
    const update = (body: unknown, init: { session?: boolean; id?: string } = {}) => fetch(`${api.origin}/api/events/${init.id ?? connectionId}/subscriptions`, {
      method: "POST", headers: init.session === false ? { "content-type": "application/json" } : headers, body: JSON.stringify(body),
    });

    assert.equal((await update({ add: [{ id: "transfers", path: "/api/file-transfer/events" }] }, { session: false })).status, 401);
    assert.equal((await update({ add: [{ id: "transfers", path: "/api/requests/private/answer" }] })).status, 400, "only the exact stream routes");
    assert.equal((await update({ add: [], remove: [] })).status, 400, "a change changes something");
    assert.equal((await update({ add: [{ id: "transfers", path: "/api/file-transfer/events" }] }, { id: "00000000-0000-4000-8000-000000000000" })).status, 404);
    assert.equal((await update({ add: [{ id: "control", path: "/api/amplefile-agent/control-events" }] })).status, 400, "an open id cannot be opened twice");

    assert.equal((await update({ add: [{ id: "transfers", path: "/api/file-transfer/events" }] })).status, 204);
    await frames.until((frame) => frame === '{"subscriptionId":"transfers","ready":true}');
    assert.equal((await update({ remove: ["transfers"] })).status, 204);
    await frames.until((frame) => frame === '{"subscriptionId":"transfers","closed":true}');
    assert.equal((await update({ remove: ["transfers"] })).status, 204, "removing what is already gone is no change to refuse");
    // A marker added last: everything the server sent for the changes above arrived before its ready.
    assert.equal((await update({ add: [{ id: "marker", path: "/api/volumes/events" }] })).status, 204);
    await frames.until((frame) => frame === '{"subscriptionId":"marker","ready":true}');
    const forControl = frames.seen.filter((frame) => frame.includes('"subscriptionId":"control"'));
    assert.equal(forControl.filter((frame) => frame.includes('"ready":true')).length, 1, "the open subscription is not sent ready again");
    assert.equal(forControl.filter((frame) => frame.includes('"type":"reset"')).length, 1, "nor reopened");
    controller.abort(); await reader.cancel().catch(() => undefined); reader.releaseLock();
    // A closed connection takes no more changes.
    for (let attempt = 0; attempt < 50; attempt++) {
      if ((await update({ remove: ["control"] })).status === 404) break;
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    assert.equal((await update({ remove: ["control"] })).status, 404);
  } finally { controller.abort(); await api.close(); await rm(root, { recursive: true, force: true }); }
});

function frameReader(reader: ReadableStreamDefaultReader<Uint8Array>) {
  const decoder = new TextDecoder();
  const seen: string[] = [];
  let buffer = "";
  let offset = 0;
  const read = async () => {
    const { value, done } = await reader.read();
    if (done) throw new Error("The event stream ended.");
    buffer += decoder.decode(value, { stream: true });
    let boundary = buffer.indexOf("\n\n");
    while (boundary >= 0) {
      const data = buffer.slice(0, boundary).split("\n").filter((line) => line.startsWith("data: ")).map((line) => line.slice(6)).join("\n");
      if (data) seen.push(data);
      buffer = buffer.slice(boundary + 2);
      boundary = buffer.indexOf("\n\n");
    }
  };
  return {
    seen,
    /** The next frame not yet handed out. */
    async next() {
      while (offset >= seen.length) await read();
      return seen[offset++]!;
    },
    async until(match: (frame: string) => boolean) {
      for (;;) {
        const frame = await this.next();
        if (match(frame)) return frame;
      }
    },
  };
}
