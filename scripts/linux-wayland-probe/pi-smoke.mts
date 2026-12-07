/** AmpleFile Engine, external Pi, host tools and portal/input acceptance on the private GNOME fixture.
 * The loopback provider scripts tool calls; it is not real-model acceptance. */
import assert from "node:assert/strict";
import { spawn, execFile } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { promisify } from "node:util";
import { installFixturePi, configureFixtureModel } from "../linux-smoke-pi.mjs";
import { createComputerControl } from "../../src/local/computer-control/index.js";
import { createConversation } from "../../src/local/agent/chat-store.js";
import { startDevEngineChats } from "../../src/local/engine/dev-engine.js";
import { EngineConversationClient } from "../../src/local/engine/engine-conversation-client.js";
import { ComputerSessionService } from "../../src/local/agent/computer-session.js";
import { NativeWaylandTransport } from "../../src/local/agent/wayland-transport.js";

assert.equal(process.env.AMPLEFILE_ISOLATED_GNOME_TEST, "1");
assert.equal(process.env.XDG_RUNTIME_DIR, "/tmp/amplefile-runtime");
assert.ok(existsSync("/run/.containerenv") || existsSync("/.dockerenv"));
assert.equal(existsSync("/tmp/amplefile-input-fixture"), false, "Use a fresh isolated input fixture");
const run = promisify(execFile);
const ui = (command: string) => run("python3", ["/work/scripts/linux-wayland-probe/portal-test-ui.py", command], { timeout: 20_000 });
await ui("desktop-ready");
const root = await mkdtemp("/tmp/amplefile-wayland-pi-");
const connectedFolderRoot = join(root, "folder"), agentDir = join(root, "pi"), stateRoot = join(root, "state");
await Promise.all([connectedFolderRoot, agentDir, stateRoot].map(path => mkdir(path, { mode: 0o700 })));
const fixture = spawn("python3", ["/work/scripts/linux-wayland-probe/input-fixture.py"], { stdio: "ignore" });
async function until(check: () => Promise<boolean>, ms = 10_000) {
  const end = Date.now() + ms;
  while (!await check()) { assert.ok(Date.now() < end, "Native fixture did not settle"); await delay(25); }
}
const events = async () => JSON.parse(await readFile("/tmp/amplefile-input-fixture/events.json", "utf8"));
await until(async () => existsSync("/tmp/amplefile-input-fixture/events.json") && (await events()).mapped);
const service = new ComputerSessionService({ launch: () => NativeWaylandTransport.launch("/work/out/included-tools/wayland-helper/amplefile-wayland") });
const conversationId = `chat-${randomUUID()}`;
await createConversation(connectedFolderRoot, "Private desktop acceptance", conversationId);
const failures: Error[] = [];
const semanticText = "café / cafe\u0301 — Grüße; 日本語; 你好; العربية; हिन्दी; 👩🏽‍💻";
let phase: "semantic" | "visual" = "semantic";
let semanticRoot: string | undefined;
let requests = 0, imageRequests = 0;
const searches = new Set<string>();
const server = createServer(async (request, response) => {
  try {
    let bytes = "";
    for await (const chunk of request) { bytes += chunk; assert.ok(bytes.length < 40 * 1024 * 1024); }
    const payload = JSON.parse(bytes);
    const names = new Set<string>(payload.tools.map((tool: any) => tool.function.name));
    assert.ok(++requests <= (phase === "semantic" ? 8 : 4), "Unexpected Pi model loop");
    if (bytes.includes("data:image/png;base64,")) imageRequests++;
    const results = payload.messages.filter((message: any) => message.role === "tool" && message.name !== "tool_search");
    const last = JSON.stringify(results.at(-1)?.content ?? "");
    let tool: { name: string; arguments: object } | undefined;
    if (phase === "semantic") {
      const content = results.at(-1)?.content;
      const text = typeof content === "string" ? content : (content || []).filter((item: any) => item.type === "text").map((item: any) => item.text).join("\n");
      if (requests === 1) tool = { name: "find_roots", arguments: { pid: fixture.pid, kind: "window" } };
      if (requests === 2) {
        semanticRoot = text.match(/@r\d+/)?.[0]; assert.ok(semanticRoot, text);
        tool = { name: "observe_ui", arguments: { root: semanticRoot, mode: "semantic" } };
      }
      if ([3, 5, 7].includes(requests)) {
        const stateId = text.match(/stateId ([a-f0-9-]{36})/)?.[1]; assert.ok(stateId, text);
        const label = requests === 5 ? "Save fixture" : "Native input test text";
        const ref = text.split("\n").find((line: string) => line.includes(label))?.match(/@e\d+/)?.[0];
        assert.ok(ref, text);
        tool = { name: "act_ui", arguments: { stateId, actions: requests === 5
          ? [{ action: "press", ref }] : [{ action: "setText", ref, text: requests === 3 ? semanticText : "" }] } };
      }
      if ([4, 6].includes(requests)) tool = { name: "observe_ui", arguments: { root: semanticRoot, mode: "semantic" } };
    }
    if (phase === "visual" && requests === 1) tool = { name: "find_roots", arguments: { kind: "shared_screen" } };
    if (phase === "visual" && requests === 2) {
      const ref = last.match(/@r-shared-[a-f0-9-]{36}/)?.[0]; assert.ok(ref, "Pi did not receive a shared-screen root");
      tool = { name: "observe_ui", arguments: { root: ref, mode: "visual" } };
    }
    if (phase === "visual" && requests === 3) {
      const stateId = last.match(/@shared-[a-f0-9-]{36}/)?.[0]; assert.ok(stateId, "Pi did not receive an observation");
      assert.ok(bytes.includes("data:image/png;base64,"), "Actual image must reach Pi's provider transport");
      tool = { name: "act_ui", arguments: { stateId, actions: [
        { action: "click", x: 500, y: 160 }, { action: "typeText", text: "Pi controlled this shared Wayland screen." },
        { action: "scroll", scrollY: 120 }, { action: "keypress", keys: ["Ctrl", "s"] },
      ] } };
    }
    if (phase === "visual" && requests === 4) assert.match(last, /Input sent; verify/);
    if (tool) {
      const nativeName = `mcp__amplefile-engine__${tool.name}`;
      if (names.has(nativeName)) {
        const instructions = payload.messages.filter((item: any) => item.role === "user").map((item: any) => typeof item.content === "string" ? item.content : item.content.map((part: any) => part.text ?? "").join(" ")).join("\n");
        const offeredCall = [...instructions.matchAll(/Start amplefileCall at "([a-f0-9-]+)000001"/g)].at(-1);
        assert.ok(offeredCall, "The accepted turn must carry a host tool call identity.");
        tool = { name: nativeName, arguments: { ...tool.arguments, amplefileCall: offeredCall[1] + String(requests).padStart(6, "0") } };
      } else {
        assert.ok(names.has("tool_search") && !searches.has(nativeName), `Pi cannot discover ${nativeName} among ${[...names].join(", ")}`);
        searches.add(nativeName);
        tool = { name: "tool_search", arguments: { query: nativeName } };
        --requests;
      }
    }
    response.writeHead(200, { "content-type": "text/event-stream", connection: "close" });
    const send = (delta: object, reason: string | null) => response.write(`data: ${JSON.stringify({
      id: `fixture-${requests}`, object: "chat.completion.chunk", created: 1, model: "wayland-fixture",
      choices: [{ index: 0, delta, finish_reason: reason }],
    })}\n\n`);
    if (tool) {
      send({ role: "assistant", tool_calls: [{ index: 0, id: `tool-${phase}-${requests}`, type: "function",
        function: { name: tool.name, arguments: JSON.stringify(tool.arguments) } }] }, null);
      send({}, "tool_calls");
    } else { send({ role: "assistant", content: phase === "semantic" ? "Semantic fixture completed." : "Shared-screen fixture completed." }, null); send({}, "stop"); }
    response.end("data: [DONE]\n\n");
  } catch (error) { console.error(error); failures.push(error as Error); response.writeHead(500); response.end("Fixture rejected unexpected tool behavior"); }
});
await new Promise<void>(resolve => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as { port: number }).port;
const engineHome = join(stateRoot, "engine");
await installFixturePi(engineHome);
process.env.PI_CODING_AGENT_DIR = agentDir;
process.env.AMPLEFILE_ENGINE_HARNESS = "pi";
process.env.AMPLEFILE_ENGINE_MODEL = await configureFixtureModel(agentDir, {
  provider: "wayland-fixture", model: "wayland-fixture", baseUrl: `http://127.0.0.1:${port}/v1`, input: ["text", "image"],
});
const engine = await startDevEngineChats(engineHome);
const computer = createComputerControl({ helperAppPath: "/work/out/included-tools/computer-helper/linux-bridge", stateRoot, computerSession: service });
const client = new EngineConversationClient(conversationId, connectedFolderRoot, engine.chats, {
  connectedFolderId: "amplefile-agent", computer,
});
try {
  const semanticResponse = await client.prompt("Edit and save the disposable editor using its exact accessibility controls.", { ampleFileAgentTaskId: `task-${randomUUID()}` });
  assert.deepEqual(failures, []); assert.equal(requests, 8); assert.equal(imageRequests, 0);
  assert.equal(semanticResponse, "Semantic fixture completed.");
  await until(async () => (await events()).saved);
  assert.equal(await readFile("/tmp/amplefile-input-fixture/saved.txt", "utf8"), semanticText);
  await until(async () => (await events()).text === "");
  const semanticEvents = await events();
  assert.equal(semanticEvents.text, "", "The semantic reset prepares the independent physical-input test");
  assert.equal(semanticEvents.clicks, 0); assert.deepEqual(semanticEvents.presses, []); assert.deepEqual(semanticEvents.releases, []);
  assert.equal(service.status().state, "idle", "Semantic text entry does not open a portal or acquire the physical seat");
  console.log("PASS AmpleFile Engine semantic tools through external Pi → owned AT-SPI editor → exact multilingual saved bytes, including combining accents and emoji; no portal or physical input. Provider responses are scripted.");
  phase = "visual"; searches.clear(); requests = 0;
  const sharing = service.start();
  await Promise.all([sharing, ui("choose-input")]);
  const accepted = `task-${randomUUID()}`;
  const response = await client.prompt("Complete the isolated Wayland native acceptance fixture.", { ampleFileAgentTaskId: accepted });
  assert.deepEqual(failures, []); assert.equal(requests, 4); assert.ok(imageRequests >= 2);
  assert.equal(response, "Shared-screen fixture completed.");
  await until(async () => await readFile("/tmp/amplefile-input-fixture/saved.txt", "utf8") === "Pi controlled this shared Wayland screen.");
  assert.equal(await readFile("/tmp/amplefile-input-fixture/saved.txt", "utf8"), "Pi controlled this shared Wayland screen.");
  assert.equal((await events()).clicks, 1);
  assert.equal(service.status().state, "active"); assert.equal(service.status().controlInUse, false, "Turn completion releases the native seat");
  await client.stop();
  assert.equal(service.status().state, "active", "Idle Chat disposal preserves app-wide sharing");
  assert.equal(service.status().controlInUse, false);
  await service.stop();
  assert.equal(service.status().state, "idle", "Explicit Stop ends app-wide sharing");
  console.log("PASS AmpleFile Engine → external Pi → AmpleFile host tools → host accepted-turn lease → native portal → PipeWire image → provider request → libei input → exact saved bytes → turn release → idle Chat teardown preserves sharing → explicit Stop. Provider responses are scripted.");
} finally {
  await client.stop().catch(() => {}); await computer.shutdown(); await engine.stop();
  await new Promise<void>(resolve => server.close(() => resolve()));
  fixture.kill("SIGTERM");
  await new Promise<void>(resolve => { if (fixture.exitCode !== null) resolve(); else fixture.once("exit", () => resolve()); });
  for (const error of failures) console.error(error.message);
}
