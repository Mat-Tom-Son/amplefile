import assert from "node:assert/strict";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { HarnessSetup, configuredManagedInstances } from "../src/local/engine/harness-setup.js";
import type { EngineConnection } from "../src/local/engine/engine-rpc.js";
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
  return { setup, start, calls, provider, urls, emit: (event: unknown) => emit(event) };
}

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
