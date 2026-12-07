import assert from "node:assert/strict";
import test from "node:test";
import { setImmediate, setTimeout as delay } from "node:timers/promises";
import { HarnessSetup, configuredManagedInstances } from "../src/local/engine/harness-setup.js";
import { startLocalApi } from "../src/local/server.js";
import { HarnessChoices } from "../src/local/engine/harness-choices.js";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { EngineCallError, type EngineConnection } from "../src/local/engine/engine-rpc.js";
import type { ManagedApp } from "../src/shared/harness-setup.js";

function fakeSetup(app: ManagedApp, installed = false, waitForStart?: Promise<void>) {
  const calls: Array<[string, any]> = [];
  const urls: string[] = [];
  const provider = { instanceId: app, installed, status: "warning", models: [] as string[], setup: { canInstall: false } };
  let sequence = 0;
  let emit: (event: any) => void | Promise<void> = () => { throw new Error("No setup subscription"); };
  const rpc = {
    async call(tag: string, input: any) {
      calls.push([tag, input]);
      if (tag === "server.getConfig" || tag === "server.refreshProviders") return { providers: [provider] };
      if (tag === "server.updateSettings") { provider.setup.canInstall = true; return {}; }
      if (tag === "provider.install.start") { await waitForStart; return { operationId: String(++sequence), phase: "downloading" }; }
      if (tag === "provider.auth.start") return { flowId: String(++sequence), phase: "starting" };
      if (tag.endsWith(".cancel") || tag.endsWith(".respond")) return {};
      throw new Error(tag);
    },
    stream(tag: string, _: unknown, listener: typeof emit) {
      emit = listener;
      calls.push([tag, {}]);
      const end = Promise.withResolvers<void>();
      return { done: end.promise, cancel: () => end.resolve() };
    },
  } as unknown as EngineConnection;
  const setup = new HarnessSetup(rpc, "/engine", async url => { urls.push(url); });
  const start = async (action: "install" | "signIn") => { await setup.act(app, { action }); await setImmediate(); };
  return { setup, start, calls, provider, urls, rpc, emit: (event: unknown) => emit(event) };
}

test("Linux managed sign-in hands the complete authorization URL to xdg-open once", { skip: process.platform !== "linux" }, async t => {
  const home = await mkdtemp(join(tmpdir(), "amplefile-browser-sign-in-"));
  t.after(() => rm(home, { recursive: true, force: true }));
  const marker = join(home, "opened.jsonl");
  const browser = join(home, "browser");
  await writeFile(browser, `#!${process.execPath}
require("node:fs").appendFileSync(${JSON.stringify(marker)}, JSON.stringify(process.argv.slice(2)) + "\\n");
`, { mode: 0o700 });
  // Use xdg-open's headless fallback with a disposable browser and no desktop session.
  const previousEnv = process.env;
  process.env = { PATH: "/usr/bin:/bin", HOME: home, BROWSER: browser, XDG_CURRENT_DESKTOP: "X-Generic" };
  t.after(() => { process.env = previousEnv; });

  const { rpc, emit } = fakeSetup("codex", true);
  const setup = new HarnessSetup(rpc, home);
  await setup.act("codex", { action: "signIn" });
  await setImmediate();
  const url = "https://auth.openai.com/authorize?state=abc%2B123&code_challenge=def";
  const event = { phase: "waiting", flowId: "1", interaction: { type: "browser", id: "1", url } };
  await emit(event);
  await emit(event);
  const deadline = Date.now() + 5_000;
  let recorded;
  while (!(recorded = await readFile(marker, "utf8").catch(() => "")) && Date.now() < deadline) await delay(10);
  assert.equal(recorded, JSON.stringify([url]) + "\n");
});

test("install progress belongs to its download, and cancel and retry cannot affect another attempt", async () => {
  const { setup, start, emit, calls, provider, urls } = fakeSetup("codex");
  await start("install");
  const id = setup.state("codex")!.id;
  await start("install");
  assert.equal(calls.filter(([tag]) => tag === "provider.install.start").length, 1);
  await emit({ phase: "downloading", operationId: "1", totalBytes: 1000, downloadedBytes: 423 });
  assert.deepEqual(setup.state("codex"), { id, action: "install", phase: "working", percent: 42 });
  await setup.act("codex", { action: "cancel", id });
  assert.deepEqual(calls.at(-1), ["provider.install.cancel", { instanceId: "codex", operationId: "1" }]);
  assert.equal(setup.state("codex"), undefined);
  await start("install");
  await setup.act("codex", { action: "cancel", id });
  assert.notEqual(setup.state("codex")?.id, id);
  await emit({ phase: "failed", operationId: "2" });
  assert.equal(setup.state("codex")?.phase, "failed");
  await start("install");
  await emit({ phase: "succeeded", operationId: "3" });
  provider.installed = true;
  assert.equal(setup.state("codex"), undefined);
  await start("signIn");
  assert.deepEqual(calls.find(([tag]) => tag === "provider.auth.start")?.[1], {
    instanceId: "codex", methodId: "chatgpt", callbackMode: "server",
  });
  const browser = { phase: "waiting", flowId: "4", interaction: { id: "4", type: "browser", url: "https://auth.openai.com/authorize" } };
  await emit(browser); await emit(browser);
  assert.deepEqual(urls, ["https://auth.openai.com/authorize"]);
  await emit({ phase: "succeeded", flowId: "4" });
  assert.equal(setup.state("codex"), undefined);
});

test("Google sign-in opens once and the code is delivered only to the current Antigravity interaction", async () => {
  const { setup, start, emit, urls, calls } = fakeSetup("antigravity", true);
  await start("signIn");
  const id = setup.state("antigravity")!.id;
  const browser = { phase: "waiting", flowId: "1", authorizationUrl: "https://accounts.google.com/authorize",
    interaction: { type: "credentials", id: "interaction" } };
  await emit(browser);
  await emit(browser);
  assert.deepEqual(urls, [browser.authorizationUrl]);
  assert.deepEqual(setup.state("antigravity"), { id, action: "signIn", phase: "code" });
  await setup.act("antigravity", { action: "submitCode", id: "previous", code: "sample" });
  assert.ok(!calls.some(([tag]) => tag.endsWith(".respond")));
  await setup.act("antigravity", { action: "submitCode", id, code: "sample" });
  assert.deepEqual(calls.at(-1), ["provider.auth.respond", { instanceId: "antigravity", flowId: "1",
    interactionId: "interaction", response: { type: "credentials", values: { code: "sample" } } }]);
  await emit({ phase: "succeeded", flowId: "1" });
  assert.equal(setup.state("antigravity"), undefined);
});

test("a browser that stays open does not hold the auth stream acknowledgement or the next setup event", async () => {
  const { rpc, emit, calls } = fakeSetup("antigravity", true);
  const browser = Promise.withResolvers<void>();
  const setup = new HarnessSetup(rpc, "/engine", () => browser.promise);
  try {
    await setup.act("antigravity", { action: "signIn" });
    await setImmediate();
    const event = { phase: "waiting", flowId: "1", authorizationUrl: "https://accounts.google.com/authorize",
      interaction: { type: "credentials", id: "1" } };
    let acknowledged = false;
    const waiting = Promise.resolve(emit(event)).then(() => { acknowledged = true; });
    await setImmediate();
    assert.equal(acknowledged, true, "the Engine requires an acknowledgement before it sends verification and success");
    await waiting;
    await emit({ phase: "succeeded", flowId: "1" });
    assert.equal(setup.state("antigravity"), undefined);
    assert.ok(!calls.some(([tag]) => tag === "provider.auth.cancel"));
  } finally { browser.resolve(); }
});

test("the one-time code can be submitted only once while verifying, including from two windows", async () => {
  const { rpc, emit, calls } = fakeSetup("antigravity", true);
  const original = rpc.call.bind(rpc);
  const response = Promise.withResolvers<object>();
  rpc.call = async <T,>(tag: string, input?: unknown) => {
    const result = await original<T>(tag, input);
    return tag === "provider.auth.respond" ? await response.promise as T : result;
  };
  const setup = new HarnessSetup(rpc, "/engine", async () => {});
  await setup.act("antigravity", { action: "signIn" });
  await setImmediate();
  const id = setup.state("antigravity")!.id;
  const event = { phase: "waiting", flowId: "1", interaction: { type: "credentials", id: "1" } };
  await emit(event);
  const request = { action: "submitCode" as const, id, code: "example" };
  const first = setup.act("antigravity", request);
  const second = setup.act("antigravity", request);
  await setImmediate();
  response.resolve({ phase: "verifying", flowId: "1" });
  await Promise.all([first, second]);
  await emit(event); // An earlier stream snapshot can still be in flight.
  await setup.act("antigravity", request);
  assert.equal(calls.filter(([tag]) => tag === "provider.auth.respond").length, 1);
  assert.equal(setup.state("antigravity")?.phase, "working");
  await emit({ phase: "succeeded", flowId: "1" });
  assert.equal(setup.state("antigravity"), undefined);
});

for (const app of ["antigravity", "codex"] as const) test(`a Ready ${app} catalog settles the completed sign-in when its final flow event is missing`, async () => {
  const { rpc, provider, emit, calls } = fakeSetup(app, true);
  const choices = new HarnessChoices(rpc, "/engine/choices.json");
  await choices.setup.act(app, { action: "signIn" });
  await setImmediate();
  const id = choices.setup.state(app)!.id;
  await emit({ phase: "waiting", flowId: "1", interaction: { type: "credentials", id: "1" } });
  assert.equal(choices.setup.state(app)?.id, id);
  provider.status = "ready";
  provider.models.push("model");
  await choices.list({ check: true });
  assert.equal(choices.setup.state(app), undefined);
  await choices.setup.act(app, { action: "cancel", id });
  assert.ok(!calls.some(([tag]) => tag === "provider.auth.cancel"));
});

test("a rejected Antigravity code can be corrected, and the response can settle sign-in before its stream", async () => {
  const { rpc, emit } = fakeSetup("antigravity", true);
  const original = rpc.call.bind(rpc);
  let responses = 0;
  rpc.call = async <T,>(tag: string, input?: unknown) => {
    if (tag !== "provider.auth.respond") return original<T>(tag, input);
    if (++responses === 1) throw new EngineCallError("Invalid code");
    return { flowId: "1", phase: "succeeded" } as T;
  };
  const setup = new HarnessSetup(rpc, "/engine", async () => {});
  await setup.act("antigravity", { action: "signIn" });
  await setImmediate();
  const id = setup.state("antigravity")!.id;
  await emit({ phase: "waiting", flowId: "1", interaction: { type: "credentials", id: "1" } });
  await assert.rejects(setup.act("antigravity", { action: "submitCode", id, code: "invalid" }), EngineCallError);
  assert.equal(setup.state("antigravity")?.phase, "code");
  await setup.act("antigravity", { action: "submitCode", id, code: "corrected" });
  assert.equal(setup.state("antigravity"), undefined);
  assert.equal(responses, 2);
});

test("cancelling a sign-in that finished in the browser accepts the provider's Ready state", async () => {
  const { rpc, emit, provider } = fakeSetup("codex", true);
  const original = rpc.call.bind(rpc);
  rpc.call = <T,>(tag: string, input?: unknown) => tag === "provider.auth.cancel"
    ? Promise.reject(new EngineCallError("This sign-in is no longer active in this client.")) : original<T>(tag, input);
  const setup = new HarnessSetup(rpc, "/engine", async () => {});
  await setup.act("codex", { action: "signIn" });
  await setImmediate();
  const id = setup.state("codex")!.id;
  await emit({ phase: "waiting", flowId: "1", authorizationUrl: "https://auth.openai.com/authorize" });
  provider.status = "ready";
  provider.models.push("model");
  await setup.act("codex", { action: "cancel", id });
  assert.equal(setup.state("codex"), undefined);
});

test("setup keeps a working local provider and never opens an unexpected sign-in site", async () => {
  const { setup, start, provider, urls, emit, calls } = fakeSetup("codex", true);
  provider.status = "ready"; provider.models.push("model");
  await start("install"); await start("signIn");
  assert.deepEqual(calls.map(([tag]) => tag), ["server.refreshProviders", "server.refreshProviders"]);
  provider.status = "warning";
  await start("signIn");
  await emit({ flowId: "1", phase: "waiting", authorizationUrl: "https://example.org" });
  assert.deepEqual(urls, []);
  assert.equal(setup.state("codex")?.phase, "failed");
  assert.equal(calls.at(-1)?.[0], "provider.auth.cancel");
});

test("restart preserves explicit managed setup while existing CLI profiles keep their drivers", async () => {
  const settings = (providerInstances: Record<string, unknown>) => ({ call: async () => ({ providerInstances }) }) as unknown as EngineConnection;
  assert.deepEqual(await configuredManagedInstances(settings({ codex: { config: {} }, antigravity: { driver: "acpRegistry" } }), "/engine"), {});
  const managed = await configuredManagedInstances(settings({ codex: { config: { setupMode: "managed" } }, antigravity: { driver: "antigravity", enabled: true } }), "/engine");
  assert.equal(managed.codex?.config.setupMode, "managed");
  assert.equal(managed.antigravity?.driver, "antigravity");
});

test("cancelling while the engine is starting cancels the returned operation before another install", async () => {
  const starting = Promise.withResolvers<void>();
  const { setup, start, calls } = fakeSetup("antigravity", false, starting.promise);
  await start("install");
  await setup.act("antigravity", { action: "cancel", id: setup.state("antigravity")!.id });
  await start("install");
  starting.resolve(); await setImmediate();
  assert.deepEqual(calls.filter(([tag]) => tag.startsWith("provider.install")), [
    ["provider.install.start", { instanceId: "antigravity" }],
    ["provider.install.cancel", { instanceId: "antigravity", operationId: "1" }],
  ]);
  assert.equal(setup.state("antigravity"), undefined);
});

test("Copilot setup routes prepare the registry package on request and interrupt only the current install", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-copilot-setup-"));
  const provider = { instanceId: "copilot", installed: false, status: "error", models: [] };
  const prepares: Array<{ tag: string; payload: unknown; resolve: () => void; reject: (error: Error) => void; cancelled: boolean }> = [];
  const rpc = {
    async call(tag: string) {
      assert.ok(["server.refreshProviders", "server.getConfig"].includes(tag), tag);
      return { providers: [provider] };
    },
    stream(tag: string, payload: unknown) {
      const done = Promise.withResolvers<void>();
      const entry = { tag, payload, resolve: done.resolve, reject: done.reject, cancelled: false };
      prepares.push(entry);
      return { done: done.promise, cancel: () => { entry.cancelled = true; done.resolve(); } };
    },
  } as unknown as EngineConnection;
  const choices = new HarnessChoices(rpc, join(root, "engine", "choices.json"));
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "folders"),
    loadEnv: false, engine: { rpc, tools: {} as never, choices } });
  t.after(async () => { await api.close(); await rm(root, { recursive: true, force: true }); });
  const get = async () => (await (await fetch(api.origin + "/api/agent/apps")).json()).harnesses[0];
  const act = (request: object) => fetch(api.origin + "/api/agent/apps/setup", { method: "POST",
    headers: { "content-type": "application/json" }, body: JSON.stringify({ app: "copilot", ...request }) });
  assert.equal((await get()).installed, false);
  assert.equal((await act({ action: "signIn" })).status, 400);
  assert.equal((await act({ action: "submitCode", id: "1", code: "sample" })).status, 400);
  assert.equal(prepares.length, 0);
  assert.equal((await act({ action: "install" })).status, 200);
  const setup = (await get()).setup;
  assert.deepEqual(setup, { id: setup.id, action: "install", phase: "working" });
  await act({ action: "install" }); await act({ action: "cancel", id: "stale" });
  assert.equal(prepares.length, 1);
  const first = prepares[0]!;
  assert.deepEqual([first.tag, first.payload, first.cancelled], ["server.prepareAcpRegistryAgent", { agentId: "github-copilot-cli" }, false]);
  await act({ action: "cancel", id: setup.id });
  assert.equal(first.cancelled, true);
  assert.equal((await get()).setup, undefined);
  await act({ action: "install" });
  prepares[1]!.reject(new EngineCallError(JSON.stringify({ reason: "runner_unavailable", message: "This agent requires 'npm'." })));
  const failure = (await get()).setup;
  assert.deepEqual(failure, { id: failure.id, phase: "failed", action: "install" });
  await act({ action: "install" });
  provider.installed = true;
  prepares[2]!.resolve();
  assert.equal((await get()).setup, undefined);
  assert.equal((await get()).installed, true);
});

test("the update route rechecks the advisory, targets the driver and follows a single Engine update across retries", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-app-updates-"));
  const provider = { instanceId: "copilot", driver: "acpRegistry", installed: true, status: "ready", models: [],
    versionAdvisory: { status: "behind_latest", latestVersion: "2.0.0", canUpdate: true },
    compatibilityAdvisory: { latestVersionStatus: "broken" }, updateState: { status: "idle", message: "" } };
  const runs: Array<ReturnType<typeof Promise.withResolvers<void>>> = [];
  const rpc = { call: async () => ({ providers: [provider] }), stream(tag: string, payload: unknown) {
    assert.equal(tag, "server.updateProvider");
    assert.deepEqual(JSON.parse(JSON.stringify(payload)), { provider: "acpRegistry", instanceId: "copilot" });
    const run = Promise.withResolvers<void>(); runs.push(run);
    return { done: run.promise, cancel: () => assert.fail("Updates run to completion") };
  } } as unknown as EngineConnection;
  const choices = new HarnessChoices(rpc, join(root, "choices.json"));
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "folders"),
    loadEnv: false, engine: { rpc, tools: {} as never, choices } });
  t.after(async () => { await api.close(); await rm(root, { recursive: true, force: true }); });
  const get = async () => (await (await fetch(api.origin + "/api/agent/apps")).json()).harnesses[0].update;
  const post = (app = "copilot") => fetch(api.origin + "/api/agent/apps/update", { method: "POST",
    headers: { "content-type": "application/json" }, body: JSON.stringify({ app }) });
  assert.equal(await get(), undefined);
  assert.equal((await post()).status, 400);
  assert.equal((await post("__proto__")).status, 400);
  provider.compatibilityAdvisory.latestVersionStatus = "supported";
  assert.deepEqual(await get(), { phase: "available", version: "2.0.0" });
  await Promise.all([post(), post()]);
  assert.equal(runs.length, 1);
  provider.updateState.status = "queued";
  assert.equal((await get()).phase, "waiting");
  provider.updateState = { status: "running", message: "Verifying the installed version" };
  assert.equal((await get()).progress, "Verifying the installed version");
  provider.updateState.status = "unchanged"; runs[0]!.resolve();
  provider.versionAdvisory.status = "unknown";
  assert.equal((await get()).phase, "failed");
  assert.equal((await post()).status, 200);
  assert.equal(runs.length, 2);
  provider.versionAdvisory.status = "current";
  provider.updateState.status = "succeeded"; runs[1]!.resolve();
  assert.equal(await get(), undefined);
});

for (const app of ["codex", "antigravity"] as const) test(`managed ${app} offers its vendor download, reports bytes and cancels only that download`, async () => {
  const provider = { instanceId: app, driver: app, installed: true, status: "ready", models: [], setup: { canInstall: true } };
  const installation = { source: app === "codex" ? "managed" : undefined, version: "2.0.0", installedVersion: "1.0.0", phase: "idle",
    operationId: "download-id", downloadedBytes: 34, totalBytes: 100 };
  const rpc = {
    async call(tag: string, input: unknown) {
      if (tag === "server.getConfig") return { providers: [provider] };
      if (tag === "provider.install.start") {
        assert.deepEqual(input, { instanceId: app });
        installation.phase = "downloading";
      } else {
        assert.equal(tag, "provider.install.cancel");
        assert.deepEqual(input, { instanceId: app, operationId: "download-id" });
        installation.phase = "cancelled";
      }
      return installation;
    },
    stream(tag: string, input: unknown, receive: (event: unknown) => void) {
      assert.equal(tag, "provider.install.subscribe");
      assert.deepEqual(input, { instanceId: app });
      const end = Promise.withResolvers<void>();
      receive({ ...installation });
      return { done: end.promise, cancel: end.resolve };
    },
  } as unknown as EngineConnection;
  const choices = new HarnessChoices(rpc, "/engine/choices.json");
  const row = async () => (await choices.list())[0]!;
  const update = (cancelId?: string) => choices.updates.start(app, () => {}, cancelId);
  assert.deepEqual((await row()).update, { phase: "available", version: "2.0.0" });
  await update();
  assert.deepEqual((await row()).update, { phase: "working", version: "2.0.0", progress: "34%", cancelId: "download-id" });
  await assert.rejects(update("old-id"));
  await update("download-id");
  assert.equal((await row()).update?.phase, "available");
  provider.installed = false; // The runtime can be present but too old for T3 to launch.
  assert.equal((await row()).installed, true);
  installation.installedVersion = installation.version;
  assert.equal((await row()).update, undefined);
  installation.source = "local"; installation.installedVersion = "1.0.0";
  assert.equal((await row()).update, undefined);
});

test("Pi installs into its private npm prefix, with cancellation and retry before publication", async t => {
  const { mkdir, readFile, writeFile, access, readdir } = await import("node:fs/promises");
  const { setTimeout: delay } = await import("node:timers/promises");
  const home = await mkdtemp(join(tmpdir(), "amplefile-pi setup-"));
  t.after(() => rm(home, { recursive: true, force: true }));
  const bin = join(home, "engine bin");
  await mkdir(bin);
  const argsFile = join(home, "npm-args");
  const executable = join(bin, "npm");
  const pi = join(home, "tools", "pi", "bin", "pi");
  const { calls, provider } = fakeSetup("pi");
  const rpc = { async call(tag: string, input: unknown) {
    calls.push([tag, input]);
    if (tag === "server.updateSettings") provider.installed = true;
    return { providers: [provider] };
  } } as unknown as EngineConnection;
  const setup = new HarnessSetup(rpc, home, undefined, bin);
  const program = async (body: string) => writeFile(executable, `#!${process.execPath}\n` +
    `const fs = require("node:fs"); fs.writeFileSync(${JSON.stringify(argsFile)}, JSON.stringify(process.argv.slice(2)));\n` + body,
    { mode: 0o700 });
  async function waitFor(test: () => boolean | Promise<boolean>) {
    for (let count = 0; count < 200; count++) { if (await test()) return; await delay(10); }
    assert.fail("Pi setup did not settle");
  }
  await program("setInterval(() => {}, 5000)");
  await setup.act("pi", { action: "install" });
  await waitFor(() => access(argsFile).then(() => true, () => false));
  const id = setup.state("pi")!.id;
  await setup.act("pi", { action: "cancel", id });
  await waitFor(() => !setup.state("pi"));
  assert.deepEqual(await readdir(join(home, "tools")), []);
  await program("process.exit(1)");
  await setup.act("pi", { action: "install" });
  await waitFor(() => setup.state("pi")?.phase === "failed");
  await program('const dir = process.argv[5] + "/bin"; fs.mkdirSync(dir); fs.writeFileSync(dir + "/pi", "#!/bin/sh\\n", {mode: 0o755});');
  await setup.act("pi", { action: "install" });
  await waitFor(() => !setup.state("pi"));
  const args = JSON.parse(await readFile(argsFile, "utf8"));
  assert.equal(args[2], "--prefix");
  assert.ok(args[3].startsWith(join(home, "tools", ".pi-")));
  assert.deepEqual(args, ["install", "--global", "--prefix", args[3], "--ignore-scripts", "@earendil-works/pi-coding-agent"]);
  assert.equal(await readFile(pi, "utf8"), "#!/bin/sh\n");
  assert.equal(calls.find(([tag]) => tag === "server.updateSettings")![1].providerInstanceMutation.instance.config.binaryPath, pi);
});
