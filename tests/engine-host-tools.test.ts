import assert from "node:assert/strict";
import test from "node:test";

import { startHostToolServer, type HostToolServer } from "../src/local/engine/host-tools.js";

async function ask(server: HostToolServer, thread: string, method: string, params: unknown = {}, token = server.token) {
  const response = await fetch(server.url, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${token}`, "x-amplefile-thread": thread },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  });
  return { status: response.status, body: response.status === 200 ? await response.json() as any : undefined };
}

const echo = {
  name: "echo", label: "Echo", description: "Says it back.",
  parameters: { type: "object", properties: { text: { type: "string" } }, required: ["text"] },
  async execute(_id: string, params: { text: string }, _signal: unknown, _update: unknown, context: { cwd: string }) {
    if (params.text === "refuse") throw new Error("Not while the turn is stopped.");
    return { content: [{ type: "text" as const, text: `${params.text} in ${context.cwd}` }], details: {} };
  },
} as any;

test("a Chat's harness lists and calls that Chat's tools, in that Chat's folder", async () => {
  const server = await startHostToolServer();
  try {
    server.offer("thread-a", { cwd: "/folder-a", tools: [echo] });
    assert.equal((await ask(server, "thread-a", "initialize", { protocolVersion: "2025-03-26" })).body.result.protocolVersion, "2025-03-26");
    assert.deepEqual((await ask(server, "thread-a", "tools/list")).body.result.tools, [{ name: "echo", description: "Says it back.", inputSchema: echo.parameters }]);
    assert.deepEqual((await ask(server, "thread-a", "tools/call", { name: "echo", arguments: { text: "hi" } })).body.result, { content: [{ type: "text", text: "hi in /folder-a" }] });
  } finally {
    await server.close();
  }
});

test("a tool's refusal reaches the model as the tool's answer", async () => {
  const server = await startHostToolServer();
  try {
    server.offer("thread-a", { cwd: "/folder-a", tools: [echo] });
    assert.deepEqual((await ask(server, "thread-a", "tools/call", { name: "echo", arguments: { text: "refuse" } })).body.result, { content: [{ type: "text", text: "Not while the turn is stopped." }], isError: true });
    assert.equal((await ask(server, "thread-a", "tools/call", { name: "missing" })).body.result.isError, true);
  } finally {
    await server.close();
  }
});

test("another Chat, a withdrawn Chat and a caller without the token get nothing", async () => {
  const server = await startHostToolServer();
  try {
    const withdraw = server.offer("thread-a", { cwd: "/folder-a", tools: [echo] });
    assert.deepEqual((await ask(server, "thread-b", "tools/list")).body.result.tools, []);
    assert.equal((await ask(server, "thread-a", "tools/list", {}, "wrong")).status, 401);
    withdraw();
    assert.deepEqual((await ask(server, "thread-a", "tools/list")).body.result.tools, []);
    assert.equal((await ask(server, "thread-a", "tools/call", { name: "echo", arguments: { text: "hi" } })).body.result.isError, true);
  } finally {
    await server.close();
  }
});
