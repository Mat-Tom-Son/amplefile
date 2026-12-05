// A real harness, run by the AmpleFile Engine, using the built-in browser the
// person sees: the Chat's tool server hands the harness the same browser tools
// the native Worker has, backed by the desktop host in real Electron.
//
// The page is served from a loopback server and the browser session is an
// in-memory partition. The turn itself spends real model usage on whichever
// harness is signed in (AMPLEFILE_ENGINE_HARNESS / AMPLEFILE_ENGINE_MODEL pick one).
//
// Run after `npm run engine:build` and `npm run desktop:compile`:
//   electron scripts/engine-browser-electron-smoke.mjs
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdtemp, mkdir, readFile, realpath, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { app, BrowserWindow } from "electron";

import { BuiltInBrowser } from "../dist/desktop/desktop/src/built-in-browser.js";
import { startEngineChats } from "../dist/desktop/src/local/engine/engine-chats.js";
import { EngineConversationClient } from "../dist/desktop/src/local/engine/engine-conversation-client.js";

const repo = resolve(fileURLToPath(new URL("..", import.meta.url)));
const server = createServer((_request, response) => {
  response.writeHead(200, { "content-type": "text/html" });
  response.end("<!doctype html><title>Order desk</title><h1>Order desk</h1><p>Today's collection code is <b>QUINCE-4471</b>.</p>");
});

app.on("window-all-closed", () => {});
const watchdog = setTimeout(() => { console.error("engine browser smoke timed out"); app.exit(3); }, 240_000);
app.whenReady().then(run).then(() => {
  clearTimeout(watchdog);
  console.log("engine browser smoke passed");
  app.exit(0);
}).catch((error) => {
  console.error(error);
  app.exit(1);
});

async function run() {
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const scratch = await realpath(await mkdtemp(join(tmpdir(), "amplefile-engine-browser-")));
  const folder = join(scratch, "folder");
  await mkdir(folder);
  const window = new BrowserWindow({ show: true, x: -4000, y: -4000, width: 1200, height: 800, focusable: false, skipTaskbar: true });
  const browser = new BuiltInBrowser({
    windows: () => [window],
    workerWindow: () => window,
    send: () => undefined,
    openExternal: async () => undefined,
    downloadsPath: () => scratch,
    sitePermissionsPath: join(scratch, "site-permissions.json"),
    historyPath: join(scratch, "history.json"),
    userAgentProduct: "AmpleFile/9.9.9",
    partition: `engine-browser-smoke-${randomUUID()}`,
  });
  // Electron's own binary is not a plain Node; the engine runs under the Node on this Mac.
  const nodePath = execFileSync("/usr/bin/env", ["node", "-p", "process.execPath"], { encoding: "utf8" }).trim();
  const { entry } = JSON.parse(await readFile(join(repo, "out", "engine", "build.json"), "utf8"));
  const engine = await startEngineChats({
    entry, home: join(scratch, "engine"), nodePath, piBinaryPath: join(repo, "node_modules", ".bin", "pi"),
    ...(process.env.AMPLEFILE_ENGINE_HARNESS ? { harness: process.env.AMPLEFILE_ENGINE_HARNESS } : {}),
    ...(process.env.AMPLEFILE_ENGINE_MODEL ? { model: process.env.AMPLEFILE_ENGINE_MODEL } : {}),
  });
  console.log(`Harness: ${engine.chats.harness.id} with ${engine.chats.harness.model}`);
  const client = new EngineConversationClient("browser-chat", folder, engine.chats, { browser: browser.toolHost, browserOwner: "folder/browser-chat" });
  const tools = [];
  client.on("event", (event) => { if (event.type === "tool" && event.phase === "complete") tools.push(event.toolName); });
  try {
    const reply = await client.prompt(`Use your browser_open tool to open http://127.0.0.1:${server.address().port}/ in AmpleFile's built-in browser, read the page with your browser tools, and tell me today's collection code. Do not use curl or any other way to fetch it.`, { connectedFolderTurn: { taskId: "task-1" } });
    assert.match(reply, /QUINCE-4471/, "the harness read the page");
    assert.ok(tools.includes("browser_open"), `the Chat showed the browser step under its own name (saw: ${tools.join(", ")})`);
    assert.ok((await browser.toolHost.tabs()).some((tab) => tab.title === "Order desk"), "the page is open in the browser the person sees");
  } finally {
    await client.stop();
    await engine.stop();
    server.close();
    await rm(scratch, { recursive: true, force: true });
  }
}
