import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";

import { providerStatusLabel } from "../src/shared/model-defaults.js";
import { engineComposerState, engineModelSettings } from "../src/local/api/engine-models.js";
import { EngineConversationClient } from "../src/local/engine/engine-conversation-client.js";
import { EngineTimeout, type EngineRpc } from "../src/local/engine/engine-rpc.js";
import { HarnessChoices } from "../src/local/engine/harness-choices.js";
import { startLocalApi } from "../src/local/server.js";

/** An engine that reports Codex ready with two models, Claude Code signed out, and Pi not installed. */
const providers = [
  { instanceId: "codex", installed: true, status: "ready", version: "1.2.3", auth: { status: "authenticated" }, models: [
    { slug: "fast", name: "Fast", capabilities: null },
    { slug: "deep", name: "Deep", capabilities: { seesImages: true, optionDescriptors: [{ id: "reasoningEffort", type: "select", role: "reasoning", options: [{ id: "low" }, { id: "high", isDefault: true }] }] } },
  ] },
  { instanceId: "claudeAgent", installed: true, status: "error", version: "2.0.0", message: "Not signed in.", auth: { status: "unauthenticated" }, models: [{ slug: "sonnet", name: "Sonnet" }] },
  { instanceId: "pi", installed: false, status: "error", version: null, message: "Pi is not installed.", auth: { status: "unknown" }, models: [] },
  { instanceId: "somethingElse", installed: true, status: "ready", models: [] },
];
const rpc = () => ({ async call(tag: string) { return tag === "server.getConfig" || tag === "server.refreshProviders" ? { providers } : {}; } }) as unknown as EngineRpc;

async function withChoices<Result>(body: (choices: HarnessChoices, file: string) => Promise<Result>, fallback?: { id: string; model: string }) {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-harness-choices-"));
  try {
    return await body(new HarnessChoices(rpc(), join(folder, "engine", "harness-choices.json"), fallback), join(folder, "engine", "harness-choices.json"));
  } finally {
    await rm(folder, { recursive: true, force: true });
  }
}

test("the harnesses AmpleFile knows are listed with whether each is installed, signed in and ready, and how to get it", async () => {
  await withChoices(async choices => {
    const list = await choices.list({ check: true });
    assert.deepEqual(list.map(harness => [harness.id, harness.name, harness.installed, harness.ready, harness.signedIn, harness.message]), [
      ["claudeAgent", "Claude Code", true, false, false, "Not signed in."],
      ["codex", "Codex", true, true, true, null],
      ["pi", "Pi", false, false, null, "Pi is not installed."],
    ]);
    assert.match(list[0]!.setupUrl, /^https:\/\//);
  });
});

test("with nothing chosen a Chat runs on the first ready harness; a Connected Folder's own choice moves nothing else; it can drop it again", async () => {
  await withChoices(async (choices, file) => {
    assert.deepEqual(await choices.chosen("folder-a"), { id: "codex", model: "fast" });
    await choices.choose("folder-a", { id: "codex", model: "deep" });
    assert.deepEqual(await choices.chosen("folder-b"), { id: "codex", model: "fast" }, "everything else stays on what it was running on");
    assert.deepEqual(await choices.chosen(), { id: "codex", model: "fast" }, "which is now the saved default");
    await choices.choose(undefined, { id: "codex", model: "fast" });
    assert.deepEqual([await choices.chosen("folder-a"), await choices.chosen("folder-b"), Boolean(await choices.own("folder-a")), Boolean(await choices.own("folder-b"))],
      [{ id: "codex", model: "deep" }, { id: "codex", model: "fast" }, true, false]);
    await choices.choose("folder-a", null);
    assert.deepEqual(await choices.chosen("folder-a"), { id: "codex", model: "fast" });
    // A second store reading the same file sees what was saved.
    assert.deepEqual(await new HarnessChoices(rpc(), file).chosen("folder-a"), { id: "codex", model: "fast" });
  });
});

test("a harness that is not ready, a model it does not have, and an unknown harness are refused in plain words", async () => {
  await withChoices(async choices => {
    await assert.rejects(choices.choose("folder-a", { id: "claudeAgent", model: "sonnet" }), /Claude Code is not ready on this computer: Not signed in\./);
    await assert.rejects(choices.choose("folder-a", { id: "codex", model: "nope" }), /Codex has no model named nope\./);
    await assert.rejects(choices.choose("folder-a", { id: "somethingElse", model: "x" }), /does not know a harness named somethingElse/);
    await assert.rejects(choices.choose(undefined, null), /Choose a harness and model/);
  });
});

test("a reasoning level is saved with a scope's choice and refused when the model does not offer it", async () => {
  await withChoices(async choices => {
    await choices.choose("folder-a", { id: "codex", model: "deep" });
    assert.deepEqual(await engineComposerState(choices, "folder-a"), { model: { provider: "codex", id: "deep", name: "Deep" }, thinkingLevel: "high", thinkingLevels: ["low", "high"] });
    await choices.setThinking("folder-a", "low");
    assert.deepEqual(await choices.chosen("folder-a"), { id: "codex", model: "deep", thinking: "low" });
    assert.equal((await engineComposerState(choices, "folder-a")).thinkingLevel, "low");
    await assert.rejects(choices.setThinking("folder-a", "enormous"), /no "enormous" reasoning level/);
    await choices.choose("folder-a", { id: "codex", model: "fast" });
    await assert.rejects(choices.setThinking("folder-a", "low"), /no "low" reasoning level/);
  });
});

test("a reasoning save cannot restore a model another window replaced", async () => {
  await withChoices(async (_choices, path) => {
    const began = Promise.withResolvers<void>();
    const resume = Promise.withResolvers<void>();
    let hold = false;
    const choices = new HarnessChoices({ async call() {
      if (hold) {
        hold = false;
        began.resolve();
        await resume.promise;
      }
      return { providers };
    } } as unknown as EngineRpc, path);
    await choices.choose("folder-a", { id: "codex", model: "deep" });
    hold = true;
    const saving = choices.setThinking("folder-a", "low");
    await began.promise;
    await choices.choose("folder-a", { id: "codex", model: "fast" });
    resume.resolve();
    await assert.rejects(saving, { statusCode: 409 });
    assert.deepEqual(await choices.chosen("folder-a"), { id: "codex", model: "fast" });
  });
});

test("Settings is given every installed harness's models under the harness's name, with the chosen one marked and its status", async () => {
  await withChoices(async choices => {
    const settings = await engineModelSettings(choices, "folder-a");
    assert.deepEqual(settings.models.map(model => [model.provider, model.providerName, model.id, model.configured, model.authConfigured]), [
      ["claudeAgent", "Claude Code", "sonnet", false, false],
      ["codex", "Codex", "fast", true, true],
      ["codex", "Codex", "deep", false, true],
    ]);
    assert.deepEqual([settings.status.ready, settings.status.provider, settings.status.model, settings.status.error, settings.harnessOwnChoice], [true, "codex", "fast", null, false]);
  });
});

test("AI counts as connected once someone has chosen a harness; until then a Chat would still run on the first one ready", async () => {
  await withChoices(async choices => {
    const before = await engineModelSettings(choices, "folder-a");
    assert.deepEqual([before.status.configured, before.status.ready, before.status.provider], [false, true, "codex"]);
    await choices.choose("agent", { id: "codex", model: "deep" });
    const after = await engineModelSettings(choices, "folder-a");
    // The AmpleFile Agent's own choice counts as choosing; the folder stays on what it was running on.
    assert.deepEqual([after.status.configured, after.status.provider, after.status.model], [true, "codex", "fast"]);
  });
});

test("cold model discovery reads the completed provider snapshot if the all-provider check times out", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-cold-model-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  let reads = 0;
  let checks = 0;
  const rpc = { async call(tag: string) {
    if (tag === "server.getConfig") return { providers: ++reads === 1 ? providers.slice(1) : providers };
    assert.equal(tag, "server.refreshProviders");
    checks++;
    throw new EngineTimeout();
  } } as unknown as EngineRpc;
  const choices = new HarnessChoices(rpc, join(root, "choices.json"));
  assert.deepEqual(await choices.chosen(), { id: "codex", model: "fast" });
  assert.equal(checks, 1);
});

test("with no harness ready, Settings says so instead of failing", async () => {
  const none = { async call(tag: string) { return tag === "server.getConfig" ? { providers: providers.slice(1) } : {}; } } as unknown as EngineRpc;
  const settings = await engineModelSettings(new HarnessChoices(none, join(tmpdir(), "amplefile-no-such-folder", "choices.json")), "folder-a");
  assert.deepEqual([settings.status.ready, settings.status.configured, settings.status.error], [false, false, "No harness is ready on this computer."]);
});

test("the command line's Worker model verbs read and save the harness choice, and refuse a harness that is not ready", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-harness-cli-"));
  const choices = new HarnessChoices(rpc(), join(root, "engine", "harness-choices.json"));
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "content"), loadEnv: false, engine: { rpc: rpc(), tools: {} as never, choices } });
  t.after(async () => { await api.close(); await rm(root, { recursive: true, force: true }); });
  const created = await (await fetch(`${api.origin}/api/connected-folders`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ name: "Notes" }) })).json() as { connectedFolder: { id: string } };
  const id = created.connectedFolder.id;

  const before = await api.actFacade.workerShow({ connectedFolder: id });
  assert.deepEqual(before.model, { provider: "codex", id: "fast" });
  assert.deepEqual(before.availableModels.map(model => `${model.provider}/${model.id}`), ["codex/fast", "codex/deep"]);

  assert.deepEqual((await api.actFacade.workerSetModel({ connectedFolder: id, provider: "codex", model: "deep" })).model, { provider: "codex", id: "deep" });
  assert.deepEqual(await choices.chosen(id), { id: "codex", model: "deep" });
  assert.deepEqual((await api.actFacade.workerShow({ connectedFolder: id })).model, { provider: "codex", id: "deep" });
  await assert.rejects(api.actFacade.workerSetModel({ connectedFolder: id, provider: "claudeAgent", model: "sonnet" }), /Claude Code is not ready on this computer: Not signed in\./);
});

test("Settings → AI Models reads one table of the default, the AmpleFile Agent and every Connected Folder, and saves each on its own", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-model-defaults-"));
  const choices = new HarnessChoices(rpc(), join(root, "engine", "harness-choices.json"));
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "content"), loadEnv: false, engine: { rpc: rpc(), tools: {} as never, choices } });
  t.after(async () => { await api.close(); await rm(root, { recursive: true, force: true }); });
  const json = { "content-type": "application/json" };
  const create = async (name: string) => (await (await fetch(`${api.origin}/api/connected-folders`, { method: "POST", headers: json, body: JSON.stringify({ name }) })).json() as { connectedFolder: { id: string } }).connectedFolder.id;
  const notes = await create("Notes");
  const taxes = await create("Taxes");
  const read = async () => await (await fetch(`${api.origin}/api/agent/model-defaults`)).json() as any;
  const put = (body: unknown) => fetch(`${api.origin}/api/agent/model-defaults`, { method: "PUT", headers: json, body: JSON.stringify(body) });

  const before = await read();
  assert.deepEqual(before.providers.map((provider: any) => [provider.id, provider.ready, provider.status, provider.models.length]), [
    ["claudeAgent", false, "Sign In Needed", 1], ["codex", true, "Ready", 2], ["pi", false, "Not Installed", 0],
  ]);
  assert.deepEqual(before.default, { provider: "codex", model: "fast" }, "with nothing chosen, the first ready provider's first model");
  assert.deepEqual(before.agent, { name: "AmpleFile Agent", own: null });
  assert.deepEqual(before.connectedFolders.map((row: any) => [row.name, row.own]).sort(), [["Notes", null], ["Taxes", null]]);

  const modelList = await api.actFacade.automationsModels();
  assert.deepEqual(Object.fromEntries(modelList.models.map(model => [model.id, model.seesImages])), { fast: null, deep: true });

  // With nothing saved, a Connected Folder's own model leaves the default, and so everything else, where it was.
  const first = await (await put({ target: { kind: "connected-folder", connectedFolderId: taxes }, choice: { provider: "codex", model: "deep" } })).json() as any;
  assert.deepEqual([first.default, first.agent.own], [{ provider: "codex", model: "fast" }, null]);
  await put({ target: { kind: "connected-folder", connectedFolderId: taxes }, choice: null });

  // The default, then one Connected Folder's own, then the AmpleFile Agent's own: none moves another.
  assert.deepEqual((await (await put({ target: { kind: "default" }, choice: { provider: "codex", model: "deep" } })).json() as any).default, { provider: "codex", model: "deep" });
  await put({ target: { kind: "connected-folder", connectedFolderId: notes }, choice: { provider: "codex", model: "fast" } });
  const after = await (await put({ target: { kind: "agent" }, choice: { provider: "codex", model: "fast" } })).json() as any;
  assert.deepEqual(after.default, { provider: "codex", model: "deep" });
  assert.deepEqual(after.agent.own, { provider: "codex", model: "fast" });
  assert.deepEqual(Object.fromEntries(after.connectedFolders.map((row: any) => [row.connectedFolderId, row.own])), { [notes]: { provider: "codex", model: "fast" }, [taxes]: null });
  assert.deepEqual([await choices.chosen(notes), await choices.chosen(taxes)], [{ id: "codex", model: "fast" }, { id: "codex", model: "deep" }]);

  // A null choice follows the default again.
  const back = await (await put({ target: { kind: "connected-folder", connectedFolderId: notes }, choice: null })).json() as any;
  assert.equal(back.connectedFolders.find((row: any) => row.connectedFolderId === notes).own, null);
  assert.deepEqual(await choices.chosen(notes), { id: "codex", model: "deep" });

  // Refusals change nothing: a provider that is not ready, a target that names nothing, a choice that is no choice.
  for (const body of [
    { target: { kind: "agent" }, choice: { provider: "claudeAgent", model: "sonnet" } },
    { target: { kind: "connected-folder" }, choice: null },
    { target: { kind: "agent" }, choice: { provider: "codex" } },
    { choice: null },
  ]) assert.equal((await put(body)).status, 400, JSON.stringify(body));
  assert.deepEqual((await read()).agent.own, { provider: "codex", model: "fast" });
});

test("reasoning in an inherited composer stays in its scope while the model follows the default", async () => {
  await withChoices(async choices => {
    await choices.choose(undefined, { id: "codex", model: "deep" });
    await choices.setThinking("folder-a", "low");
    assert.equal(await choices.own("folder-a"), undefined);
    assert.equal((await choices.chosen("folder-b")).thinking, undefined);
    assert.equal((await choices.chosen("folder-a")).thinking, "low");
    await choices.choose(undefined, { id: "codex", model: "fast" });
    assert.deepEqual(await choices.chosen("folder-a"), { id: "codex", model: "fast" });
  });
});

test("an unreadable choices file survives an edit", async () => {
  await withChoices(async (choices, path) => {
    await mkdir(dirname(path), { recursive: true });
    for (const contents of ["{", '{"version":1,"scopes":{"folder-a":null}}']) {
      await writeFile(path, contents);
      await assert.rejects(choices.choose("folder-b", { id: "codex", model: "deep" }), /restore.*try again/i);
      assert.equal(await readFile(path, "utf8"), contents);
    }
  });
});

test("a missing model in an existing Chat resolves to the same Worker Model shown in the composer", async () => {
  await withChoices(async (choices, file) => {
    await choices.choose(undefined, { id: "codex", model: "deep" });
    const chat = new EngineConversationClient("existing-chat", dirname(file), { choices, rpc: rpc(), tools: {} as never }, { connectedFolderId: "folder" });
    await chat.setModel("codex", "fast");
    const saved = JSON.parse(await readFile(file, "utf8"));
    const key = Object.keys(saved.chats)[0]!;
    for (const stale of [{ id: "openai", model: "older" }, { id: "codex", model: "removed" }]) {
      await choices.pinChat(key, stale);
      assert.deepEqual((await chat.getState()).model, { provider: "codex", id: "deep", name: "Deep" });
      assert.deepEqual((await engineComposerState(choices, "folder")).model, (await chat.getState()).model);
    }
  });
});

test("Copilot readiness and model choices follow its registry snapshot, and Terminal uses the Engine's Node for its npm launcher", async t => {
  const provider = { instanceId: "copilot", installed: false, status: "error", auth: { status: "unknown" },
    version: "1.0.121", models: [] as { slug: string; name: string }[] };
  const engine = { call: async () => ({ providers: [provider] }) } as unknown as EngineRpc;
  const home = await mkdtemp(join(tmpdir(), "Engine's Data-"));
  t.after(() => rm(home, { recursive: true, force: true }));
  const bin = join(home, "tools/github-copilot-cli/1.0.121/npm/bin");
  await mkdir(bin, { recursive: true });
  await writeFile(join(bin, "loader.cjs"), "console.log(process.argv[2], process.env.PATH)");
  await symlink("loader.cjs", join(bin, "copilot"));
  await symlink(process.execPath, join(home, "node"));
  const choices = new HarnessChoices(engine, join(home, "choices.json"), undefined, join(home, "bin"));
  const list = async () => (await choices.list({ check: true }))[0]!;
  const missing = await list();
  assert.deepEqual([missing.name, providerStatusLabel(missing)], ["GitHub Copilot", "Not Installed"]);
  Object.assign(provider, { installed: true, status: "warning", auth: { status: "unauthenticated" } });
  const signedOut = await list();
  assert.equal(providerStatusLabel(signedOut), "Sign In Needed");
  assert.equal(execFileSync("/bin/sh", ["-c", signedOut.signInCommand], {
    encoding: "utf8", env: { HOME: home, PATH: "/usr/bin:/bin" },
  }).trim(), "login /usr/bin:/bin");
  Object.assign(provider, { status: "ready", auth: { status: "unknown" }, models: [{ slug: "model", name: "Copilot model" }] });
  assert.equal(providerStatusLabel(await list()), "Ready");
  assert.deepEqual(await choices.chosen(), { id: "copilot", model: "model" });
});
