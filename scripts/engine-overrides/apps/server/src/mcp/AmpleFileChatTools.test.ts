import assert from "node:assert/strict";
import { createServer } from "node:http";
import test from "node:test";
import { EnvironmentId, OrchestratorMcpFailure, ProviderInstanceId, ThreadId } from "@t3tools/contracts";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import { NodeHttpServer } from "@effect/platform-node";
import { HttpBody, HttpClient, HttpRouter } from "effect/http";
import * as ServerSettings from "../serverSettings.ts";
import * as ServerConfig from "../config.ts";
import { McpSessionRegistry } from "./McpSessionRegistry.ts";
import { Toolkit } from "effect/ai";
import { hostTools, localChildren } from "./AmpleFileChatTools.ts";
import { layerMcpTransport, layerToolSearch, toolkitRegistration } from "./McpHttpServer.ts";
import type { McpThreadInvocationScope } from "./McpInvocationContext.ts";
import * as McpToolAccess from "./McpToolAccess.ts";
import { liveThreadsLayer } from "./McpToolAccess.testkit.ts";
import { OrchestratorToolkit } from "./toolkits/orchestrator/tools.ts";
import { OrchestratorMcpService } from "./OrchestratorMcpService.ts";

test("a Claude MCP session discovers host and delegation tools and passes the exact Codex model to delegation", async t => {
  const server = createServer(async (req, res) => {
    assert.equal(req.headers["x-amplefile-thread"], "parent");
    assert.equal(req.headers.authorization, "Bearer test");
    let body = "";
    for await (const chunk of req) body += chunk;
    const { method, params } = JSON.parse(body);
    res.end(JSON.stringify({ result: method === "tools/list" ? {
      tools: [{ name: "recall", description: "Find local files", inputSchema: { type: "object" } }],
    } : { content: [{ type: "text", text: params.arguments.query }] } }));
  });
  await new Promise<void>(done => server.listen(0, "127.0.0.1", done));
  t.after(() => { server.closeAllConnections(); server.close(); });
  const address = server.address();
  assert.ok(address && typeof address !== "string");
  const globals = globalThis as { amplefileHostTools?: { url: string; token: string } };
  globals.amplefileHostTools = { url: "http://127.0.0.1:" + address.port, token: "test" };
  t.after(() => { delete globals.amplefileHostTools; });
  const caller: McpThreadInvocationScope = {
    thread: { threadId: ThreadId.make("parent"), providerInstanceId: ProviderInstanceId.make("claudeAgent"), providerSessionId: "claude" },
    client: undefined, environmentId: EnvironmentId.make("local"), capabilities: new Set(["orchestration"]), issuedAt: 1, requestNamespace: "test",
  };
  const { delegate_task, orchestrator_capabilities, task_status, schedule_task } = OrchestratorToolkit.tools;
  const kit = Toolkit.make(delegate_task, orchestrator_capabilities, task_status, schedule_task);
  const calls: unknown[] = [];
  const record = McpToolAccess.reads((args: unknown) => Effect.sync(() => calls.push(args)).pipe(
    Effect.andThen(Effect.fail(new OrchestratorMcpFailure({ code: "thread_not_found", message: "Recorded" })))));
  const registrations = layerMcpTransport(Layer.mergeAll(hostTools, localChildren, layerToolSearch, toolkitRegistration(kit,
    McpToolAccess.toLayer(kit, { delegate_task: record, orchestrator_capabilities: record, task_status: record, schedule_task: record })))).pipe(
    Layer.provide(liveThreadsLayer), Layer.provide(Layer.mock(OrchestratorMcpService)({})),
    Layer.provide(Layer.mock(McpSessionRegistry)({ resolve: () => Effect.succeed(caller) })),
    Layer.provide(ServerSettings.layerTest()), Layer.provide(ServerConfig.layerTest(process.cwd(), { prefix: "amplefile-mcp-test-" })),
  );
  await Effect.runPromise(Effect.gen(function* () {
    yield* HttpRouter.serve(registrations, { disableListenLog: true, disableLogger: true }).pipe(Layer.build);
    const client = yield* HttpClient.HttpClient;
    const headers: Record<string, string> = { authorization: "Bearer probe", accept: "application/json, text/event-stream" };
    const post = (method: string, params: object) => client.post("/mcp", {
      headers, body: HttpBody.text(JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }), "application/json"),
    });
    const init = yield* post("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "probe", version: "1" } });
    headers["mcp-session-id"] = init.headers["mcp-session-id"]!;
    headers["mcp-protocol-version"] = "2025-06-18";
    const rpc = (method: string, params: object) => post(method, params).pipe(Effect.flatMap(response => response.text), Effect.map(text => {
      const reply = text.split("\n").filter(line => line.startsWith("data: ") || line.startsWith("{"))
        .map(line => JSON.parse(line.replace(/^data: /, ""))).find(message => message.id === 1);
      assert.ok(reply?.result, text);
      return reply.result;
    }));
    const { tools } = yield* rpc("tools/list", {});
    assert.deepEqual(tools.map((tool: {name: string}) => tool.name).sort(), ["delegate_task", "orchestrator_capabilities", "recall", "task_status"]);
    assert.equal(tools.find((tool: {name: string}) => tool.name === "delegate_task").inputSchema.properties.isolation, undefined);
    const args = { task: "Review", target: { providerInstanceId: "codex", model: "gpt-6.2-astra" } };
    yield* rpc("tools/call", { name: "delegate_task", arguments: args });
    assert.deepEqual(calls, [args]);
    const reply = yield* rpc("tools/call", { name: "recall", arguments: { query: "quotes" } });
    assert.deepEqual(reply.content, [{ type: "text", text: "quotes" }]);
    headers["amplefile_engine-tool-exposure"] = "deferred-proxy";
    const listing = yield* rpc("tools/list", {});
    assert.ok(listing.tools.some((tool: {name: string}) => tool.name === "tool_call"));
    const proxy = yield* rpc("tools/call", { name: "tool_call", arguments: { name: "recall", arguments: { query: "files" } } });
    assert.deepEqual(proxy.content, [{ type: "text", text: "files" }]);
  }).pipe(Effect.scoped, Effect.provide(NodeHttpServer.layerTest)));
});
