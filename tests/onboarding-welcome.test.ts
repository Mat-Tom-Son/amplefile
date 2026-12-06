import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import test, { type TestContext } from "node:test";
import { createElement } from "react";

import { createDomHarness } from "./support/dom.js";

const assets = registerHooks({
  load(url, context, next) {
    if (/\.(png|svg|css)$/.test(url)) return { format: "module", source: /\.css$/.test(url) ? "export {};" : `export default ${JSON.stringify(url)};`, shortCircuit: true };
    return next(url, context);
  },
});
const { FileManagerWelcome } = await import("../web-local/src/components/file-manager/FileManagerWelcome.js");
assets.deregister();

const claudeCode = {
  id: "claudeAgent", name: "Claude Code", installed: true, ready: true, signedIn: true, version: "1.0.0", message: null,
  setupUrl: "https://example.test/claude", installCommand: "install-claude", signInCommand: "sign-in-claude",
  models: [{ id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5" }],
};

/** Stubs fetch with the AI agent apps on this Mac. */
function stubApi(t: TestContext) {
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: string | URL | Request) => {
    const path = String(input);
    if (path.startsWith("/api/agent/models")) return Response.json({ harnesses: [claudeCode] });
    if (path === "/api/computer-control") return Response.json({ available: false, status: null });
    if (path.startsWith("/api/standard-folders")) return Response.json({ folders: [] });
    return Response.json({});
  }) as typeof fetch;
  t.after(() => { globalThis.fetch = original; });
}

const buttons = () => [...document.querySelectorAll("button")];
const button = (text: string | RegExp) => buttons().find((item) => typeof text === "string" ? item.textContent === text : text.test(item.textContent ?? ""));
const heading = () => document.querySelector(".fm-welcome-step h2")?.textContent;
const stepLabel = () => document.querySelector(".fm-welcome-dots")?.getAttribute("aria-label");
const welcome = (props: { key?: string; agentConfigured: boolean; onAiConnected: () => void; onCreateConnectedFolder: () => void; onOpenFolder: () => void }) =>
  createElement(FileManagerWelcome, { fixtureMode: false, onPutToWork: async () => {}, ...props });

test("first run says what AmpleFile is, connects AI, then picks the first folder", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  stubApi(t);
  let connected = false;
  const chosen: string[] = [];
  await dom.render(welcome({
    agentConfigured: false,
    onAiConnected: () => { connected = true; },
    onCreateConnectedFolder: () => { chosen.push("create"); },
    onOpenFolder: () => { chosen.push("open"); },
  }));
  assert.equal(heading(), "Put your folders to work");
  await dom.act(() => button("Get Started")!.click());
  await dom.waitFor(() => Boolean(button(/Use Claude Code/)));
  assert.equal(heading(), "Connect Your AI");
  assert.equal(stepLabel(), "Step 2 of 3");
  assert.doesNotMatch(document.body.textContent!, /API key/, "an AI agent app has its own sign-in");

  await dom.act(() => button(/Use Claude Code/)!.click());
  await dom.waitFor(() => connected);
  assert.match(document.body.textContent!, /Default Model set to Claude Sonnet 5.5 via Claude Code/);

  await dom.act(() => button("Continue")!.click());
  assert.equal(heading(), "Pick a Folder to Start With");
  assert.equal(stepLabel(), "Step 3 of 3");
  await dom.act(() => button(/^Connect Folder/)!.click());
  await dom.act(() => button(/^New Connected Folder/)!.click());
  assert.deepEqual(chosen, ["open", "create"]);
});

test("first run skips the AI step when the default model is already set, and lets a person skip it", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  stubApi(t);
  await dom.render(welcome({ agentConfigured: true, onAiConnected: () => {}, onCreateConnectedFolder: () => {}, onOpenFolder: () => {} }));
  await dom.act(() => button("Get Started")!.click());
  assert.equal(heading(), "Pick a Folder to Start With");
  assert.equal(stepLabel(), "Step 2 of 2");
  assert.doesNotMatch(document.body.textContent!, /set up AI when you first message/);

  await dom.render(welcome({ key: "fresh", agentConfigured: false, onAiConnected: () => {}, onCreateConnectedFolder: () => {}, onOpenFolder: () => {} }));
  await dom.act(() => button("Get Started")!.click());
  await dom.waitFor(() => Boolean(button("Skip for Now")));
  await dom.act(() => button("Skip for Now")!.click());
  assert.equal(heading(), "Pick a Folder to Start With");
  assert.match(document.body.textContent!, /You can set up AI when you first message a Worker\./);
  await dom.act(() => button("Back")!.click());
  assert.equal(heading(), "Connect Your AI");
});
