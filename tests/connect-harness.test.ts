import assert from "node:assert/strict";
import { createRequire, registerHooks } from "node:module";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { startLocalApi } from "../src/local/server.js";
import { settingsEngine } from "./support/engine.js";
import test from "node:test";
import { createElement } from "react";

import { createDomHarness } from "./support/dom.js";

const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
const assets = registerHooks({
  resolve(specifier, context, next) { return specifier === "@fluentui/react-icons" ? { url: "test:connect-harness-icons", shortCircuit: true } : next(specifier, context); },
  load(url, context, next) {
    if (url === "test:connect-harness-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
    if (/\.(png|svg)$/.test(url)) return { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true };
    return next(url, context);
  },
});
const { ConnectAi } = await import("../web-local/src/components/onboarding/ConnectAi.js");
assets.deregister();

const harness = (id: string, name: string, state: "ready" | "signed-out" | "missing") => ({
  id, name, installed: state !== "missing", ready: state === "ready", signedIn: state === "ready" ? true : state === "signed-out" ? false : null,
  version: state === "missing" ? null : "1.0.0", message: null, setupUrl: `https://example.test/${id}`,
  installCommand: `install-${id}`, signInCommand: `sign-in-${id}`,
  models: state === "ready" ? [{ id: `${id}-model`, name: `${name} Model` }] : [],
});

/** Answers the window's requests the way the local API does when Chats run on harnesses. */
function serve(harnesses: () => unknown[], calls: Array<{ path: string; body?: any }>) {
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input).replace(/^https?:\/\/[^/]+/, "");
    calls.push({ path, ...(init?.body ? { body: JSON.parse(String(init.body)) } : {}) });
    return new Response(JSON.stringify({ harnesses: harnesses() }), { status: 200, headers: { "content-type": "application/json" } });
  }) as typeof fetch;
  return () => { globalThis.fetch = original; };
}

test("with a harness ready, Connect AI offers it in one click and makes it the default", async (t) => {
  const dom = await createDomHarness();
  const root = await mkdtemp(join(tmpdir(), "amplefile-onboarding-default-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const api = await startLocalApi({ port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "content"), loadEnv: false, engine: settingsEngine(root, [
    { slug: "first", name: "First Model" },
    { slug: "second", name: "Second Model" },
  ]) });
  const fetchApi = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => fetchApi(new URL(String(input), api.origin), init)) as typeof fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = fetchApi; await api.close(); });
  let completed = false;
  await dom.render(createElement(ConnectAi, { onConnected: () => { completed = true; } }));
  const useCodex = () => document.querySelector<HTMLButtonElement>('[data-harness-id="codex"] button');
  await dom.waitFor(() => Boolean(useCodex()));
  assert.match(useCodex()!.textContent!, /Codex.*Ready · First Model.*Use Codex/);
  await dom.act(() => useCodex()!.click());
  await dom.waitFor(() => completed);

  const bootstrap = await fetch("/api/bootstrap").then((response) => response.json());
  assert.deepEqual(bootstrap.connectedFolders, []);
  assert.equal(bootstrap.agent.configured, true, "setup survives a fresh read before connecting a folder");

  const configured = await fetch("/api/agent/model-defaults").then((response) => response.json());
  assert.deepEqual(configured.default, { provider: "codex", model: "first" });
  assert.equal(configured.agent.own, null);

  const update = await fetch("/api/agent/model-defaults", {
    method: "PUT", headers: { "content-type": "application/json" },
    body: JSON.stringify({ target: { kind: "default" }, choice: { provider: "codex", model: "second" } }),
  });
  assert.equal(update.status, 200);
  const agent = await fetch("/api/agent/composer?scope=agent").then((response) => response.json());
  assert.equal(agent.composer.model.id, "second", "the AmpleFile Agent follows a later change to the default");
});

test("Connect Your AI recovers from an initial Engine outage", async (t) => {
  const dom = await createDomHarness();
  const original = globalThis.fetch;
  let ready = false;
  globalThis.fetch = (async () => ready
    ? Response.json({ harnesses: [harness("codex", "Codex", "ready")] })
    : Response.json({ error: "The AmpleFile Engine is not running." }, { status: 503 })) as typeof fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = original; });
  await dom.render(createElement(ConnectAi, { onConnected: () => {} }));
  await dom.waitFor(() => Boolean(document.querySelector('[role="alert"]')));
  const check = [...document.querySelectorAll("button")].find((button) => button.textContent === "Check Again");
  assert.ok(check && !check.disabled);
  ready = true;
  await dom.act(() => check.click());
  await dom.waitFor(() => /Use Codex/.test(document.body.textContent!));
  assert.equal(document.querySelector('[role="alert"]'), null);
});

test("with no harness ready, the first one's next step is open, and coming back to the window looks again", async (t) => {
  const dom = await createDomHarness();
  const calls: Array<{ path: string; body?: any }> = [];
  let installed = false;
  const restore = serve(() => [harness("claudeAgent", "Claude Code", installed ? "ready" : "missing"), harness("codex", "Codex", "signed-out")], calls);
  t.after(async () => { await dom.cleanup(); restore(); });
  await dom.render(createElement(ConnectAi, { onConnected: () => {} }));
  await dom.waitFor(() => document.querySelector('[data-harness-id="claudeAgent"]') !== null);

  const first = document.querySelector('[data-harness-id="claudeAgent"]')!;
  assert.match(first.textContent!, /Not Installed.*Install in Terminal.*install-claudeAgent.*Copy.*How to Install Claude Code/);
  assert.doesNotMatch(document.body.textContent!, /sign-in-codex/);
  await dom.act(() => document.querySelector<HTMLButtonElement>('[data-harness-id="codex"] button')!.click());
  assert.match(document.querySelector('[data-harness-id="codex"]')!.textContent!, /Sign In from Terminal.*sign-in-codex/);

  installed = true;
  await dom.act(() => { window.dispatchEvent(new window.Event("focus")); });
  await dom.waitFor(() => /Use Claude Code/.test(document.body.textContent!));
  assert.ok(calls.some((call) => call.path === "/api/agent/models?scope=agent&check=1"));
});

test("a row that turns ready keeps the keyboard's place, and a harness with no model is not offered as ready", async (t) => {
  const dom = await createDomHarness();
  let signedIn = false;
  const restore = serve(() => [
    harness("claudeAgent", "Claude Code", signedIn ? "ready" : "signed-out"),
    { ...harness("codex", "Codex", "ready"), models: [] },
  ], []);
  t.after(async () => { await dom.cleanup(); restore(); });
  await dom.render(createElement(ConnectAi, { onConnected: () => {} }));
  await dom.waitFor(() => document.querySelector('[data-harness-id="codex"]') !== null);

  const codex = document.querySelector('[data-harness-id="codex"]')!;
  assert.match(codex.textContent!, /Codex.*Not Ready/);
  await dom.act(() => codex.querySelector("button")!.click());
  assert.match(codex.textContent!, /lists no model\. Open it once, then choose Check Again/);
  assert.doesNotMatch(document.body.textContent!, /Use Codex/);

  const row = document.querySelector<HTMLButtonElement>('[data-harness-id="claudeAgent"] button')!;
  row.focus();
  signedIn = true;
  await dom.act(() => { window.dispatchEvent(new window.Event("focus")); });
  await dom.waitFor(() => /Use Claude Code/.test(document.body.textContent!));
  assert.equal(document.activeElement, document.querySelector('[data-harness-id="claudeAgent"] button'), "the row is the same button, still focused");
  assert.match(document.querySelector('[role="status"]')!.textContent!, /Claude Code is ready\./);
});
