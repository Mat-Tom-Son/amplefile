import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { lstat, mkdir, mkdtemp, readFile, readdir, realpath, rm, writeFile } from "node:fs/promises";
import { createServer, request as httpRequest } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { parseArgs, promisify } from "node:util";
import { fileURLToPath, pathToFileURL } from "node:url";

import { installFixturePi, configureFixtureModel } from "./linux-smoke-pi.mjs";

const fixtureSchema = "amplefile.linux-installed-fixture.v1";
const provider = "linux-installed-fixture", model = "fixture-model";
const note = "The installed Linux app copied this file through its authenticated CLI.\n";
const workerNote = "Pi's native write tool created this file in the installed Linux app.\n";
const markerName = "fixture.json";
// CPU-only model acceptance includes Pi's complete installed tool catalog. Its
// prefill can exceed ordinary network-idle defaults; never retry accepted work.
const liveRequestTimeoutMs = 30 * 60_000;
const liveTurnTimeoutMs = 40 * 60_000;

// A picture-only page exercises the packaged reader, OCR data and native
// canvas. Hybrid ranking on its recognized text also exercises the shipped
// embedding model in an Electron utility process under the production fuses.
async function verifySmartSearch(command, folder, connectedFolderId) {
  const { PDFDocument } = await import("pdf-lib");
  const { createCanvas } = await import("@napi-rs/canvas");
  const pdf = await PDFDocument.create();
  const canvas = createCanvas(900, 220);
  const context = canvas.getContext("2d");
  context.fillStyle = "white";
  context.fillRect(0, 0, canvas.width, canvas.height);
  context.fillStyle = "black";
  context.font = "46px sans-serif";
  context.fillText("ORCHARD HARVEST REPORT", 30, 120);
  const page = pdf.addPage([450, 110]);
  page.drawImage(await pdf.embedPng(canvas.toBuffer("image/png")), { x: 0, y: 0, width: 450, height: 110 });
  await writeFile(join(folder, "Scanned page.pdf"), await pdf.save());

  const deadline = Date.now() + 120_000;
  let ranked;
  do {
    const result = await command("search", "--connected-folder", connectedFolderId, "--ranked", "--scope", "files", "--query", "orchard harvest");
    ranked = result.data.ranked;
    const hit = ranked?.hits.find(item => item.path === "Scanned page.pdf" && /orchard harvest/i.test(item.excerpt));
    if (hit && ranked.coverage.ranking === "hybrid") {
      console.log("PASS packaged Smart Search: recognized a scanned PDF and ranked it with the local embedding model.");
      return;
    }
    if (ranked?.coverage.embedderUnavailableReason) break;
    await delay(1500);
  } while (Date.now() < deadline);
  assert.fail(`Packaged Smart Search did not return the scanned text with hybrid ranking: ${JSON.stringify(ranked)}`);
}

// Verification must never initialize a missing profile and turn data loss green.
export async function prepareFixture(root, phase) {
  assert.ok(["seed", "verify"].includes(phase), "Invalid fixture phase");
  root = resolve(root);
  const stat = await lstat(root).catch(error => { if (error.code !== "ENOENT") throw error; return null; });
  assert.ok(!stat?.isSymbolicLink(), "Fixture root must not be a symlink");
  if (!stat) {
    assert.equal(phase, "seed", "Retained fixture is missing");
    await mkdir(root, { recursive: true, mode: 0o700 });
  }
  assert.equal(await realpath(root), root, "Fixture path must not contain symlink ancestors");
  if (phase === "seed") {
    assert.deepEqual(await readdir(root), [], "Seed requires an empty disposable directory");
    const fixture = { schema: fixtureSchema, nonce: randomUUID(), complete: false };
    await writeFile(join(root, markerName), JSON.stringify(fixture), { flag: "wx", mode: 0o600 });
    await mkdir(join(root, "Linux test folder"));
    await mkdir(join(root, "pi"));
    return fixture;
  }
  const fixture = JSON.parse(await readFile(join(root, markerName), "utf8"));
  assert.equal(fixture.schema, fixtureSchema, "Unrecognized fixture directory");
  assert.equal(fixture.complete, true, "Seed did not finish successfully");
  for (const directory of ["state", "pi", "Linux test folder"]) {
    assert.ok((await lstat(join(root, directory))).isDirectory(), `Retained ${directory} must exist`);
    assert.equal(await realpath(join(root, directory)), join(root, directory), "Fixture directories must not be symlinks");
  }
  // Retained 0.4.x fixtures use the pre-migration field; the app itself migrates its owned stores.
  fixture.connectedFolderId ??= fixture.spaceId;
  return fixture;
}

function shellQuote(text) { return "'" + text.replaceAll("'", "'\\''") + "'"; }

async function startProvider(nonce, live, { expectedCli, state }) {
  let calls = 0, workerCheckpoint; const observations = [];
  const requests = new Set();
  const server = createServer(async (request, response) => {
    try {
      assert.equal(request.method, "POST");
      assert.equal(request.url, "/v1/chat/completions");
      assert.ok(++calls <= 20, "Unexpected fixture model loop");
      let body = "";
      for await (const chunk of request) {
        body += chunk; assert.ok(body.length <= 4 * 1024 * 1024, "Fixture request too large");
      }
      const payload = JSON.parse(body);
      assert.equal(payload.model, live?.model ?? model);
      const lastUser = payload.messages.findLastIndex(message => message.role === "user" && JSON.stringify(message.content).includes("LINUX_SMOKE_"));
      // Engine title generation uses the same provider with tools disabled.
      if (!live && !payload.tools?.length) {
        response.writeHead(200, { "content-type": "text/event-stream", connection: "close" });
        const choice = { index: 0, delta: { role: "assistant", content: "Linux persistence fixture" }, finish_reason: "stop" };
        response.end(`data: ${JSON.stringify({ id: "title", object: "chat.completion.chunk", model, choices: [choice] })}\n\ndata: [DONE]\n\n`);
        return;
      }
      if (payload.tools?.length) assert.ok(lastUser >= 0, "Expected a synthetic test prompt");
      observations.push({ tools: payload.tools?.map(tool => tool.function?.name), roles: payload.messages.map(message => message.role), marker: JSON.stringify(payload.messages[lastUser]?.content || "").includes(`LINUX_SMOKE_WRITE_${nonce}`) });
      const wantsWrite = JSON.stringify(payload.messages[lastUser]?.content || "").includes(`LINUX_SMOKE_WRITE_${nonce}`);
      const replies = payload.messages.slice(lastUser + 1).filter(message => message.role === "tool");
      if (live) {
        const abort = new AbortController(); requests.add(abort);
        const timeout = setTimeout(() => abort.abort(), liveRequestTimeoutMs);
        response.once("close", () => abort.abort());
        try {
          const upstream = await new Promise((resolve, reject) => {
            const proxy = httpRequest(`${live.url}/chat/completions`, {
              method: "POST", headers: { "content-type": "application/json" }, signal: abort.signal,
            }, resolve);
            proxy.once("error", reject);
            proxy.end(body);
          });
          assert.equal(upstream.statusCode, 200, `Local model returned HTTP ${upstream.statusCode}`);
          response.writeHead(200, { "content-type": "text/event-stream", connection: "close" });
          let bytes = 0;
          for await (const chunk of upstream) {
            bytes += chunk.length; assert.ok(bytes <= 2 * 1024 * 1024, "Local model response exceeded test bound");
            response.write(chunk);
          }
          response.end();
        } finally { clearTimeout(timeout); requests.delete(abort); }
        return;
      }
      response.writeHead(200, { "content-type": "text/event-stream", connection: "close" });
      const send = (delta, reason) => response.write(`data: ${JSON.stringify({
        id: `fixture-${calls}`, object: "chat.completion.chunk", created: 1, model,
        choices: [{ index: 0, delta, finish_reason: reason }],
      })}\n\n`);
      let tool;
      if (replies.length === 0) {
        assert.ok(payload.tools?.some(tool => tool.function?.name === "bash"), "Pi must expose its native shell tool");
        assert.ok(payload.tools.some(tool => tool.function?.name.endsWith("__orchestrator_capabilities")), "The Engine must give Pi its scoped tools");
        const effect = wantsWrite
          ? 'amplefile files create --connected-folder "Linux test folder" --path worker-created.txt --json'
          : 'amplefile context --json';
        // A system-installed command can otherwise mask a broken packaged PATH.
        const checks = [`test "$(command -v amplefile)" = ${expectedCli}`,
          `test "$AMPLEFILE_CLI_STATE_DIR" = ${shellQuote(state)}`, effect];
        tool = { name: "bash", arguments: { command: checks.join(" && "), timeout: 20 } };
      } else {
        const content = replies[0].content;
        const text = typeof content === "string" ? content : content.map(item => item.text ?? "").join("\n");
        assert.match(text, /^\s*\{/, `Worker shell did not return CLI JSON: ${text.slice(0, 240)}`);
        const receipt = JSON.parse(text);
        assert.equal(receipt.ok, true, "The Worker's inherited CLI must answer successfully");
        assert.ok(receipt.data.connectedFolder.id);
        if (wantsWrite) {
          assert.equal(receipt.command, "files.create");
          assert.equal(receipt.data.path, "worker-created.txt");
          assert.equal(receipt.data.created, true);
          assert.equal(typeof receipt.data.safetyCheckpointId, "string", "Worker file creation must take a restore point");
          workerCheckpoint = receipt.data.safetyCheckpointId;
          if (replies.length === 1) {
            assert.ok(payload.tools?.some(tool => tool.function?.name === "write"));
            tool = { name: "write", arguments: { path: "worker-created.txt", content: workerNote } };
          }
        } else {
          assert.equal(receipt.command, "context");
          assert.equal(receipt.data.cwd, receipt.data.connectedFolder.connectedFolderRoot, "Worker CLI resolves its Folder after relaunch");
        }
      }
      if (tool) {
        send({ role: "assistant", tool_calls: [{ index: 0, id: `tool-${calls}`, type: "function", function: {
          name: tool.name, arguments: JSON.stringify(tool.arguments),
        } }] }, null);
        send({}, "tool_calls");
      } else {
        send({ role: "assistant", content: `Linux fixture completed ${nonce}.` }, null);
        send({}, "stop");
      }
      response.end("data: [DONE]\n\n");
    } catch (error) {
      console.error("Linux smoke provider:", error.name, String(error.message).slice(0, 300));
      if (!response.headersSent) response.writeHead(500);
      response.end("Synthetic provider rejected the request");
    }
  });
  await new Promise((resolve, reject) => { server.once("error", reject); server.listen(0, "127.0.0.1", resolve); });
  return {
    url: `http://127.0.0.1:${server.address().port}/v1`, calls: () => calls, observations, workerCheckpoint: () => workerCheckpoint,
    close: async () => { for (const request of requests) request.abort(); server.closeAllConnections(); await new Promise(resolve => server.close(resolve)); },
  };
}

// Observe only descendants of the GUI process this test launched. Do not log
// command lines: Electron arguments may carry private per-launch configuration.
async function assertRendererSandbox(pid) {
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    const pending = [pid], seen = new Set();
    let renderers = 0;
    while (pending.length && seen.size < 256) {
      const current = pending.shift();
      if (seen.has(current)) continue;
      seen.add(current);
      let args, status, threads;
      try {
        [args, status, threads] = await Promise.all([
          readFile(`/proc/${current}/cmdline`, "utf8"), readFile(`/proc/${current}/status`, "utf8"),
          readdir(`/proc/${current}/task`),
        ]);
      } catch (error) { if (error.code === "ENOENT" || error.code === "ESRCH") continue; throw error; }
      // Chromium can rewrite Linux argv into one process-title string. Accept
      // both normal NUL-delimited argv and that space-delimited representation.
      const command = args.split(/[\0\s]+/);
      assert.ok(!command.includes("--no-sandbox"), "No application process may disable the sandbox");
      if (command.includes("--type=renderer")) {
        assert.ok(command.includes("--enable-sandbox"), "Renderer must enable Chromium sandboxing");
        assert.match(status, /^NoNewPrivs:\s+1$/m, "Renderer must prevent privilege gain");
        assert.match(status, /^Seccomp:\s+2$/m, "Renderer must install a seccomp filter");
        renderers++;
      }
      // Linux records children under the thread that forked them. Chromium's
      // zygote need not be a child of the browser's main thread.
      assert.ok(threads.length < 1024, "Unexpected number of application threads");
      const children = await Promise.all(threads.map(thread => readFile(`/proc/${current}/task/${thread}/children`, "utf8")
        .catch(error => { if (error.code === "ENOENT" || error.code === "ESRCH") return ""; throw error; })));
      pending.push(...children.join(" ").trim().split(/\s+/).filter(Boolean).map(Number));
    }
    if (renderers > 0) return;
    await delay(100);
  }
  assert.fail("No sandboxed application renderer appeared");
}

export async function runInstalledSmoke(args = process.argv.slice(2)) {
  assert.equal(process.platform, "linux", "Run this smoke on Linux");
  const { values, positionals } = parseArgs({ args, allowPositionals: true, options: {
    "profile-root": { type: "string" }, phase: { type: "string", default: "seed" }, "expect-version": { type: "string" },
    "live-ollama-url": { type: "string" }, "live-model": { type: "string" },
    development: { type: "boolean", default: false }, "verify-search": { type: "boolean", default: false },
  } });
  let live;
  if (values["live-ollama-url"] || values["live-model"]) {
    assert.ok(values["live-ollama-url"] && values["live-model"], "Provide both local model URL and model id");
    const url = new URL(values["live-ollama-url"]);
    assert.ok(url.protocol === "http:" && url.hostname === "127.0.0.1" && url.port && url.pathname === "/v1"
      && !url.username && !url.password && !url.search && !url.hash, "Real-model smoke requires an explicit loopback Ollama /v1 endpoint");
    assert.match(values["live-model"], /^[a-zA-Z0-9_.:/-]{1,128}$/);
    live = { url: url.href, model: values["live-model"] };
  }
  assert.ok(positionals.length <= 2, "Provide only the GUI executable and optional CLI path");
  assert.ok(!values.development || positionals.length === 0, "Development smoke uses unpackaged Electron and the profile-local CLI");
  const repoRoot = fileURLToPath(new URL("..", import.meta.url));
  const phase = values.phase;
  assert.ok(["seed", "verify"].includes(phase), "--phase must be seed or verify");
  assert.ok(phase === "seed" || values["profile-root"], "verify requires --profile-root");
  const executable = resolve(positionals[0] || "out/linux/linux-unpacked/amplefile-desktop");
  const retained = Boolean(values["profile-root"]);
  const root = retained ? resolve(values["profile-root"]) : await mkdtemp(join(tmpdir(), "amplefile-installed-smoke-"));
  let child, peer, closed, successMessage;
  try {
    const fixture = await prepareFixture(root, phase);
    const state = join(root, "state"), folder = join(root, "Linux test folder"), agent = join(root, "pi");
    if (values["verify-search"]) {
      // The reader/model probe uses a folder whose owner already chose Smart Search.
      // Set up only this disposable profile, before the app opens its preferences.
      let folderId = fixture.connectedFolderId;
      if (phase === "seed") {
        folderId = "space-" + fixture.nonce.replaceAll("-", "").slice(0, 16);
        const now = new Date().toISOString();
        await mkdir(join(folder, ".amplefile"));
        await writeFile(join(folder, ".amplefile/connected-folder.json"), JSON.stringify({
          version: 1, id: folderId, name: "Linux test folder", createdAt: now, updatedAt: now,
        }), { flag: "wx" });
      }
      await mkdir(state, { recursive: true });
      const { tsImport } = await import("tsx/esm/api");
      const { SearchPreferences } = await tsImport("../src/local/index/preferences.ts", import.meta.url);
      new SearchPreferences(join(state, "smart-search.json")).set(folderId, { mode: "on" });
    }
    const cli = values.development ? join(state, "development-cli/amplefile")
      : resolve(positionals[1] || join(dirname(executable), "bin/amplefile"));
    const home = join(root, "home");
    if (phase === "seed") {
      await mkdir(home, { recursive: true, mode: 0o700 });
      await installFixturePi(join(state, "engine"));
    }
    // AppImage runs the host from a transient mount. Its Worker still has to
    // resolve the sibling CLI belonging to that executable.
    const expectedCli = values.development ? shellQuote(cli) : '"${AMPLEFILE_CLI_APP%/*}/bin/amplefile"';
    peer = await startProvider(fixture.nonce, live, { expectedCli, state });
    const modelId = await configureFixtureModel(agent, {
      provider, model: live?.model ?? model, baseUrl: peer.url,
      liveTimeoutMs: live ? liveRequestTimeoutMs : undefined, verify: phase === "verify",
    });
    // Inherit the desktop connection, never an agent credential or home. The app
    // supplies its own CLI executable and PATH to every Worker it launches.
    const env = Object.fromEntries(["DISPLAY", "XDG_RUNTIME_DIR", "XDG_SESSION_TYPE", "WAYLAND_DISPLAY",
      "DBUS_SESSION_BUS_ADDRESS", "LANG", "LC_ALL", "TMPDIR"].filter(key => process.env[key]).map(key => [key, process.env[key]]));
    Object.assign(env, {
      HOME: home, XDG_CONFIG_HOME: join(home, ".config"), XDG_DATA_HOME: join(home, ".local/share"),
      XAUTHORITY: process.env.XAUTHORITY || join(process.env.HOME, ".Xauthority"),
      PATH: values.development ? process.env.PATH : "/usr/local/bin:/usr/bin:/bin",
      AMPLEFILE_STATE_DIR: state, AMPLEFILE_DESKTOP_STATE_DIR: state,
      PI_CODING_AGENT_DIR: agent, AMPLEFILE_CLI_TIMEOUT_MS: "30000", AMPLEFILE_DISABLE_LOGIN_SHELL_ENV: "1",
    });
    const cliEnv = { ...env, AMPLEFILE_CLI_STATE_DIR: state,
      ...(values.development ? { AMPLEFILE_CLI_APP: join(state, "development-cli/app") } : {}) };
    if (!values.development && phase === "seed") {
      // A cold read starts a short-lived headless host. Give it its own
      // profile so the interactive launch below always owns its process group.
      const headless = join(root, "headless");
      const { stdout } = await promisify(execFile)(cli, ["version", "--json"], {
        env: { ...cliEnv, AMPLEFILE_DESKTOP_STATE_DIR: headless, AMPLEFILE_STATE_DIR: headless, AMPLEFILE_CLI_STATE_DIR: headless },
        cwd: root, timeout: 30_000,
      });
      const result = JSON.parse(stdout);
      assert.equal(result.ok, true);
      if (values["expect-version"]) assert.equal(result.data.version, values["expect-version"]);
      await assert.rejects(lstat(join(headless, "cli", "act-token.json")), { code: "ENOENT" });
    }
    const tokenPath = join(state, "cli/act-token.json");
    const previousToken = await readFile(tokenPath, "utf8").catch(error => { if (error.code !== "ENOENT") throw error; return null; });
    // Own a process group: AppImage extraction mode keeps a launcher between
    // this harness and Electron. Stopping only the launcher can orphan the GUI.
    child = spawn(values.development ? join(repoRoot, "node_modules", ".bin", "electron") : executable, values.development ? [repoRoot] : [],
      { env, cwd: repoRoot, detached: true, stdio: ["ignore", "pipe", "pipe"] });
    let output = "";
    for (const stream of [child.stdout, child.stderr]) stream.on("data", data => { output = (output + data).slice(-16_384); });
    closed = new Promise(resolve => child.once("close", resolve));
    await new Promise((resolve, reject) => { child.once("spawn", resolve); child.once("error", reject); });
    async function command(...argv) {
      const { stdout } = await promisify(execFile)(cli, [...argv, "--json"], { env: cliEnv, cwd: root, timeout: 40_000, maxBuffer: 2 * 1024 * 1024 });
      const result = JSON.parse(stdout);
      assert.notEqual(result.ok, false, `CLI ${argv[0]} ${argv[1] || ""} failed`);
      return result;
    }
    let ready = false;
    // Require both a new launch token and a live response; a retained profile
    // may contain a stale token. Bound startup independently of act timeouts.
    const readyDeadline = Date.now() + 60_000;
    while (Date.now() < readyDeadline) {
      if (child.exitCode !== null || child.signalCode !== null) throw new Error(`App exited before ready:\n${output}`);
      try {
        assert.notEqual(await readFile(tokenPath, "utf8"), previousToken);
        await promisify(execFile)(cli, ["context", "--json"], { cwd: root,
          // The installed launcher starts Electron before its RPC deadline.
          // Allow cold ASAR loading under concurrent distro/model acceptance;
          // killing that launcher after two seconds can orphan its child.
          env: { ...cliEnv, AMPLEFILE_CLI_TIMEOUT_MS: "5000" }, timeout: 10_000, maxBuffer: 2 * 1024 * 1024 });
        ready = true; break;
      } catch { await delay(250); }
    }
    assert.ok(ready, `App did not become ready:\n${output}`);
    const version = await command("version");
    if (values["expect-version"]) assert.equal(version.data.version, values["expect-version"]);
    const source = join(root, "Linux-ready.txt");
    if (phase === "seed") {
      await command("connected-folders", "register", "--path", folder);
      const manifest = JSON.parse(await readFile(join(folder, ".amplefile/connected-folder.json"), "utf8"));
      fixture.connectedFolderId = manifest.id;
      assert.equal(typeof fixture.connectedFolderId, "string");
      await writeFile(source, note);
      await command("files", "add", "--connected-folder", fixture.connectedFolderId, "--from", source);

      const until = Date.now() + 60_000;
      for (;;) {
        const { data } = await command("connected-folders", "worker", "show", "--connected-folder", fixture.connectedFolderId);
        if (data.availableModels.some(choice => choice.provider === "pi" && choice.id === modelId)) break;
        assert.ok(Date.now() < until, "The Engine did not discover the test Pi installation and its model");
        await delay(250);
      }
      await command("connected-folders", "worker", "model", "--connected-folder", fixture.connectedFolderId, "--provider", "pi", "--model", modelId);
      const created = await command("chat", "create", "--connected-folder", fixture.connectedFolderId);
      fixture.conversationId = created.data.conversation.id;
      await command("chat", "rename", "--connected-folder", fixture.connectedFolderId, "--conversation", fixture.conversationId, "--title", "Linux persistence fixture");
    } else {
      const manifest = JSON.parse(await readFile(join(folder, ".amplefile/connected-folder.json"), "utf8"));
      assert.equal(manifest.id, fixture.connectedFolderId, "Portable Folder identity survives");
      const conversations = (await command("chats", "list", "--connected-folder", fixture.connectedFolderId)).data.conversations;
      assert.ok(conversations.some(chat => chat.id === fixture.conversationId && chat.title === "Linux persistence fixture"), "Chat identity/title survive");
      const history = (await command("history", "list", "--connected-folder", fixture.connectedFolderId)).data.checkpoints;
      assert.ok(history.some(item => item.checkpointId === fixture.checkpointId), "History checkpoint survives");
      if (fixture.workerCheckpointId) assert.ok(history.some(item => item.checkpointId === fixture.workerCheckpointId), "The Worker's CLI restore point survives");
      const result = (await command("chat", "result", "--connected-folder", fixture.connectedFolderId, "--conversation", fixture.conversationId)).data;
      assert.ok(result.messages.some(message => message.content.includes(`LINUX_SMOKE_WRITE_${fixture.nonce}`)), "User message survives");
      assert.ok(result.messages.some(message => message.content.includes(`Linux fixture completed ${fixture.nonce}`)), "Worker result survives");
      const request = await command("requests", "show", "--request", fixture.requestId);
      assert.equal(request.data.request.state, "done", "Durable request survives reconciliation");
      assert.equal(await readFile(join(folder, "worker-created.txt"), "utf8"), workerNote);
    }
    const selected = (await command("connected-folders", "worker", "show", "--connected-folder", fixture.connectedFolderId)).data.model;
    assert.deepEqual(selected, { provider: "pi", id: modelId }, "Folder model choice is preserved");
    const livePrompt = !live ? "" : phase === "seed"
      ? `\nUse the native write tool to create worker-created.txt with exactly this text (including the final newline): ${JSON.stringify(workerNote)}. After the tool succeeds, reply exactly: Linux fixture completed ${fixture.nonce}. /no_think`
      : `\nRead worker-created.txt to confirm it exists. Then reply exactly: Linux fixture completed ${fixture.nonce}. /no_think`;
    const sent = await command("chat", "send", "--connected-folder", fixture.connectedFolderId, "--conversation", fixture.conversationId,
      "--message", `LINUX_SMOKE_${phase === "seed" ? "WRITE" : "RESUME"}_${fixture.nonce}${livePrompt}`);
    let settled;
    const deadline = Date.now() + (live ? liveTurnTimeoutMs : 120_000);
    do {
      try {
        settled = await command("chat", "wait", "--connected-folder", fixture.connectedFolderId, "--task", sent.data.taskId, "--timeout", "30");
      } catch (error) {
        // A CLI wait timeout does not retry the accepted model turn. Continue
        // following that same task while the real local model is processing.
        if (error.code === 7 && /chat wait timed out/.test(error.stderr ?? "")) continue;
        throw error;
      }
      if (!["queued", "running"].includes(settled.data.task.state)) break;
    } while (Date.now() < deadline);
    assert.ok(settled, "The Worker did not settle within the test deadline");
    assert.equal(settled.data.task.state, "succeeded", `Worker fixture must succeed: ${JSON.stringify(settled.data.task)}`);
    assert.ok(peer.calls() >= (phase === "seed" ? 2 : 1), `The AmpleFile Engine must run Pi against the local provider: ${JSON.stringify(peer.observations)}`);
    assert.ok(settled.data.message.content.includes(`Linux fixture completed ${fixture.nonce}`),
      "The Worker returned its result to the CLI");
    assert.equal(await readFile(join(folder, "worker-created.txt"), "utf8"), workerNote);
    if (!live && phase === "seed") {
      fixture.workerCheckpointId = peer.workerCheckpoint();
      assert.equal(typeof fixture.workerCheckpointId, "string");
      const history = (await command("history", "list", "--connected-folder", fixture.connectedFolderId)).data.checkpoints;
      assert.ok(history.some(item => item.checkpointId === fixture.workerCheckpointId), "The Worker's CLI restore point exists in History");
    }
    assert.equal(await readFile(join(folder, "Linux-ready.txt"), "utf8"), note);
    await assertRendererSandbox(child.pid);
    if (values["verify-search"]) await verifySmartSearch(command, folder, fixture.connectedFolderId);
    if (phase === "seed") {
      fixture.checkpointId = (await command("history", "save", "--connected-folder", fixture.connectedFolderId, "--label", "Linux persistence fixture")).data.checkpoint.checkpointId;
      fixture.requestId = settled.data.request.id;
      fixture.version = version.data;
      fixture.complete = true;
      await writeFile(join(root, markerName), JSON.stringify(fixture, null, 2) + "\n", { mode: 0o600 });
    }
    successMessage = `PASS ${values.development ? "development" : "installed"} Linux ${phase}: sandboxed renderer, AmpleFile Engine turn through external Pi with ${live ? `real local Ollama model ${live.model}` : "local synthetic provider and Worker-inherited CLI"}, Folder identity, Chat, History, request, model choice and exact file bytes${retained ? "; profile retained" : "; disposable profile"}`;
  } finally {
    try {
      if (child?.pid) {
        const signal = value => {
          try { process.kill(-child.pid, value); } catch (error) { if (error.code !== "ESRCH") throw error; }
        };
        signal("SIGTERM");
        const force = setTimeout(() => signal("SIGKILL"), 5_000);
        let deadline;
        try {
          await Promise.race([closed, new Promise((_, reject) => {
            deadline = setTimeout(() => reject(new Error("Owned application process group did not close")), 10_000);
          })]);
        } finally {
          clearTimeout(force); clearTimeout(deadline);
          child.stdout.destroy(); child.stderr.destroy();
        }
      }
    } finally {
      await peer?.close();
      if (!retained) await rm(root, { recursive: true, force: true });
    }
  }
  console.log(successMessage);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) await runInstalledSmoke();
