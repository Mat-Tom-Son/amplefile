import assert from "node:assert/strict";
import { createRequire, registerHooks } from "node:module";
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
const status = { ready: false, configured: false, provider: null, model: null, piVersion: null, error: null };

/** Answers the window's requests the way the local API does when Chats run on harnesses. */
function serve(harnesses: () => unknown[], calls: Array<{ path: string; body?: any }>) {
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input).replace(/^https?:\/\/[^/]+/, "");
    calls.push({ path, ...(init?.body ? { body: JSON.parse(String(init.body)) } : {}) });
    return new Response(JSON.stringify({ models: [], providers: [], status: { ...status, ready: true, configured: true }, harnesses: harnesses() }), { status: 200, headers: { "content-type": "application/json" } });
  }) as typeof fetch;
  return () => { globalThis.fetch = original; };
}

test("with a harness ready, Connect AI offers it in one click and makes it the default", async (t) => {
  const dom = await createDomHarness();
  const calls: Array<{ path: string; body?: any }> = [];
  const restore = serve(() => [harness("claudeAgent", "Claude Code", "ready"), harness("codex", "Codex", "signed-out")], calls);
  t.after(async () => { await dom.cleanup(); restore(); });
  const connected: Array<{ providerName: string; modelName: string | null }> = [];
  await dom.render(createElement(ConnectAi, { onConnected: (result) => { connected.push(result); } }));
  await dom.waitFor(() => document.querySelector('[data-harness-id="claudeAgent"] button') !== null);

  assert.doesNotMatch(document.body.textContent!, /API key|ChatGPT|OpenRouter/, "a harness has its own sign-in; nothing asks for a provider or a key");
  assert.match(document.querySelector('[data-harness-id="claudeAgent"]')!.textContent!, /Claude Code.*Ready · Claude Code Model.*Use Claude Code/);
  assert.match(document.querySelector('[data-harness-id="codex"]')!.textContent!, /Codex.*Sign In Needed/);
  assert.doesNotMatch(document.body.textContent!, /sign-in-codex/, "with one ready, the others' steps stay closed");

  await dom.act(() => document.querySelector<HTMLButtonElement>('[data-harness-id="claudeAgent"] button')!.click());
  await dom.waitFor(() => connected.length === 1);
  assert.deepEqual(connected.map(({ providerName, modelName }) => ({ providerName, modelName })), [{ providerName: "Claude Code", modelName: "Claude Code Model" }]);
  assert.deepEqual(calls.slice(-2), [
    { path: "/api/agent/configure", body: { scope: "agent", provider: "claudeAgent", model: "claudeAgent-model" } },
    { path: "/api/agent/harness-default", body: { scope: "agent", action: "make-default" } },
  ]);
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
  assert.match(first.textContent!, /Not Installed.*Install it in Terminal:.*install-claudeAgent.*Copy.*How to Install Claude Code/);
  assert.doesNotMatch(document.body.textContent!, /sign-in-codex/);
  await dom.act(() => document.querySelector<HTMLButtonElement>('[data-harness-id="codex"] button')!.click());
  assert.match(document.querySelector('[data-harness-id="codex"]')!.textContent!, /Sign in from Terminal:.*sign-in-codex/);

  installed = true;
  await dom.act(() => { window.dispatchEvent(new window.Event("focus")); });
  await dom.waitFor(() => /Use Claude Code/.test(document.body.textContent!));
  assert.equal(calls.at(-1)!.path, "/api/agent/models?scope=agent&check=1");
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

  assert.match(document.querySelector('[data-harness-id="codex"]')!.textContent!, /Codex.*No Models Found/);
  assert.doesNotMatch(document.body.textContent!, /Use Codex/);

  const row = document.querySelector<HTMLButtonElement>('[data-harness-id="claudeAgent"] button')!;
  row.focus();
  signedIn = true;
  await dom.act(() => { window.dispatchEvent(new window.Event("focus")); });
  await dom.waitFor(() => /Use Claude Code/.test(document.body.textContent!));
  assert.equal(document.activeElement, document.querySelector('[data-harness-id="claudeAgent"] button'), "the row is the same button, still focused");
  assert.match(document.querySelector('[role="status"]')!.textContent!, /Claude Code is ready\./);
});
