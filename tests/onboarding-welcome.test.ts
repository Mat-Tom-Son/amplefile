import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { registerHooks } from "node:module";
import { join } from "node:path";
import test, { type TestContext } from "node:test";
import { createElement } from "react";

import { defaultApplicationAppearance } from "../src/shared/application-appearance.js";
import type { AgentStatus } from "../web-local/src/types.js";
import { createDomHarness } from "./support/dom.js";

const assets = registerHooks({
  load(url, context, next) {
    if (/\.(png|svg|css)$/.test(url)) return { format: "module", source: /\.css$/.test(url) ? "export {};" : `export default ${JSON.stringify(url)};`, shortCircuit: true };
    return next(url, context);
  },
});
const { FileManagerWelcome } = await import("../web-local/src/components/file-manager/FileManagerWelcome.js");
const { ConnectAi } = await import("../web-local/src/components/onboarding/ConnectAi.js");
assets.deregister();

const root = process.cwd();
const read = (path: string) => readFile(join(root, path), "utf8");

const provider = (id: string, name: string, extra: Record<string, unknown> = {}) => ({
  id, name, configured: false, apiKey: true, oauth: false, oauthAvailable: false, guidedSetup: false, modelCount: 3, ...extra,
});
const providers = [
  provider("anthropic", "Anthropic", { oauth: true, oauthLabel: "Anthropic (Claude Pro/Max)" }),
  provider("azure", "Azure OpenAI"),
  provider("azure-anthropic", "Microsoft Foundry (Anthropic)", { modelCount: 0 }),
  provider("azure-chat-completions", "Microsoft Foundry (Chat Completions)", { modelCount: 0 }),
  provider("google", "Google"),
  provider("openai", "OpenAI", { oauth: true, oauthLabel: "Sign in with ChatGPT", oauthAvailable: true }),
  provider("openai-codex", "OpenAI Codex (legacy)", { apiKey: false, oauth: true }),
  provider("openrouter", "OpenRouter"),
  provider("xai", "xAI"),
];
const connectedStatus: AgentStatus = { ready: true, configured: true, provider: "openrouter", model: "openai/gpt-6-luna", piVersion: null, error: null };

/** Stubs fetch with the providers list; each POST is recorded and answered by `reply`. */
function stubApi(t: TestContext, reply: (path: string, body: Record<string, unknown>) => unknown) {
  const posts: Array<{ path: string; body: Record<string, unknown> }> = [];
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
    const path = String(input);
    if (path.startsWith("/api/agent/models")) return Response.json({ providers, models: [], status: { ...connectedStatus, configured: false, provider: null, model: null } });
    if (path === "/api/computer-control") return Response.json({ available: false, status: null });
    if (path.startsWith("/api/standard-folders")) return Response.json({ folders: [] });
    if (path === "/api/agent/oauth/pending") return Response.json({ acceptsPaste: false });
    const body = init?.body ? JSON.parse(String(init.body)) as Record<string, unknown> : {};
    posts.push({ path, body });
    return Response.json(reply(path, body));
  }) as typeof fetch;
  t.after(() => { globalThis.fetch = original; });
  return posts;
}

const buttons = () => [...document.querySelectorAll("button")];
const button = (text: string | RegExp) => buttons().find((item) => typeof text === "string" ? item.textContent === text : text.test(item.textContent ?? ""));
const heading = () => document.querySelector(".fm-welcome-step h2")?.textContent;
const stepLabel = () => document.querySelector(".fm-welcome-dots")?.getAttribute("aria-label");
const welcome = (props: { key?: string; agentConfigured: boolean; onAiConnected: (status: AgentStatus) => void; onCreateConnectedFolder: () => void; onOpenFolder: () => void }) =>
  createElement(FileManagerWelcome, { fixtureMode: false, onPutToWork: async () => {}, ...props });

test("first run says what AmpleFile is, connects AI, then picks the first folder", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const posts = stubApi(t, () => ({ status: connectedStatus, models: [{ provider: "openrouter", id: "openai/gpt-6-luna", name: "OpenAI: GPT-6 Luna" }] }));
  const connected: AgentStatus[] = [];
  const chosen: string[] = [];
  await dom.render(welcome({
    agentConfigured: false,
    onAiConnected: (status: AgentStatus) => { connected.push(status); },
    onCreateConnectedFolder: () => { chosen.push("create"); },
    onOpenFolder: () => { chosen.push("open"); },
  }));
  assert.equal(heading(), "Put your folders to work");
  await dom.act(() => button("Get Started")!.click());
  await dom.waitFor(() => Boolean(button(/^OpenRouter/)));
  assert.equal(heading(), "Connect Your AI");
  assert.equal(stepLabel(), "Step 2 of 3");
  assert.deepEqual(buttons().filter((item) => item.classList.contains("connect-ai-card")).map((item) => item.querySelector("strong")?.textContent), ["ChatGPT", "Claude", "OpenRouter", "Another Provider"]);
  assert.match(button(/^ChatGPT/)!.textContent!, /Sign in with your ChatGPT account/, "sign-in where the desktop app can run it");
  assert.match(button(/^OpenRouter/)!.textContent!, /Paste your OpenRouter API key/, "a key where it cannot");

  await dom.act(() => button(/^OpenRouter/)!.click());
  const key = document.querySelector<HTMLInputElement>("#connect-ai-key")!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(key, "synthetic-openrouter-key");
    key.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await dom.act(() => key.form!.requestSubmit());
  await dom.waitFor(() => /Connected to OpenRouter/.test(document.body.textContent!));
  assert.deepEqual(posts, [{ path: "/api/agent/configure", body: { scope: "agent", provider: "openrouter", apiKey: "synthetic-openrouter-key" } }]);
  assert.match(document.body.textContent!, /Your Workers will use OpenAI: GPT-6 Luna\./);
  assert.deepEqual(connected, [connectedStatus]);

  await dom.act(() => button("Continue")!.click());
  assert.equal(heading(), "Pick a Folder to Start With");
  assert.equal(stepLabel(), "Step 3 of 3");
  await dom.act(() => button(/^Connect Folder/)!.click());
  await dom.act(() => button(/^New Connected Folder/)!.click());
  assert.deepEqual(chosen, ["open", "create"]);
});

test("first run skips the AI step when a provider is already connected, and lets a person skip it", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  stubApi(t, () => ({}));
  await dom.render(welcome({ agentConfigured: true, onAiConnected: () => {}, onCreateConnectedFolder: () => {}, onOpenFolder: () => {} }));
  await dom.act(() => button("Get Started")!.click());
  assert.equal(heading(), "Pick a Folder to Start With");
  assert.equal(stepLabel(), "Step 2 of 2");
  assert.doesNotMatch(document.body.textContent!, /No AI connected yet/);

  await dom.render(welcome({ key: "fresh", agentConfigured: false, onAiConnected: () => {}, onCreateConnectedFolder: () => {}, onOpenFolder: () => {} }));
  await dom.act(() => button("Get Started")!.click());
  await dom.waitFor(() => Boolean(button("Skip for Now")));
  await dom.act(() => button("Skip for Now")!.click());
  assert.equal(heading(), "Pick a Folder to Start With");
  assert.match(document.body.textContent!, /No AI connected yet\. Your Worker will offer to connect one when you need it\./);
  await dom.act(() => button("Back")!.click());
  assert.equal(heading(), "Connect Your AI");
});

test("Connect your AI signs in where it can, searches the rest, and sends Azure to Settings", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const posts = stubApi(t, (_path, body) => ({ status: { ...connectedStatus, provider: body.provider, model: "gpt-6.1-sol" }, models: [{ provider: "openai", id: "gpt-6.1-sol", name: "GPT-6.1 Sol" }] }));
  const results: string[] = [];
  let settingsOpened = 0;
  await dom.render(createElement(ConnectAi, {
    onConnected: (result: { providerName: string; modelName: string | null }) => { results.push(`${result.providerName}: ${result.modelName}`); },
    onOpenSettings: () => { settingsOpened += 1; },
  }));
  await dom.waitFor(() => Boolean(button(/^ChatGPT/)));
  await dom.act(() => button(/^ChatGPT/)!.click());
  await dom.waitFor(() => results.length === 1);
  assert.deepEqual(posts.at(-1), { path: "/api/agent/oauth", body: { scope: "agent", provider: "openai" } });
  assert.deepEqual(results, ["OpenAI: GPT-6.1 Sol"]);

  await dom.act(() => button(/^Another Provider/)!.click());
  const listed = () => [...document.querySelectorAll(".connect-ai-others button")].map((item) => item.textContent);
  assert.deepEqual(listed(), ["Azure OpenAI", "Microsoft Foundry (Anthropic)", "Microsoft Foundry (Chat Completions)", "Google", "xAI"], "featured providers and the legacy ChatGPT entry stay out of the list");
  const search = document.querySelector<HTMLInputElement>('input[type="search"]')!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(search, "goo");
    search.dispatchEvent(new Event("input", { bubbles: true }));
  });
  assert.deepEqual(listed(), ["Google"]);
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(search, "");
    search.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await dom.act(() => button("Azure OpenAI")!.click());
  assert.match(document.body.textContent!, /Azure OpenAI needs a few more details/);
  await dom.act(() => button(/Set it up in Settings/)!.click());
  assert.equal(settingsOpened, 1);
  for (const name of ["Microsoft Foundry (Anthropic)", "Microsoft Foundry (Chat Completions)"]) {
    await dom.act(() => button(name)!.click());
    assert.ok(document.body.textContent!.includes(name + " needs a few more details"));
    assert.equal(document.querySelector("label[for=connect-ai-key]"), null);
    await dom.act(() => button(/Set it up in Settings/)!.click());
  }
  assert.equal(settingsOpened, 3, "all Foundry formats lead to the complete connection form");
  await dom.act(() => button("xAI")!.click());
  assert.equal(document.querySelector("label[for=connect-ai-key]")?.textContent, "Paste Your xAI API Key");
});

test("a sign-in waiting on the browser is cancelled or finished with a pasted link in the app, with no error after Cancel", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const requests: Array<{ path: string; body: Record<string, unknown> }> = [];
  let finishSignIn: ((response: Response) => void) | null = null;
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
    const path = String(input);
    if (path.startsWith("/api/agent/models")) return Response.json({ providers, models: [], status: { ...connectedStatus, configured: false, provider: null, model: null } });
    if (path === "/api/agent/oauth/pending") return Response.json({ acceptsPaste: Boolean(finishSignIn) });
    const body = init?.body ? JSON.parse(String(init.body)) as Record<string, unknown> : {};
    requests.push({ path, body });
    if (path === "/api/agent/oauth") return new Promise<Response>((resolve) => { finishSignIn = resolve; });
    if (path === "/api/agent/oauth/cancel") {
      finishSignIn?.(Response.json({ error: "Sign-in cancelled." }, { status: 409 }));
      finishSignIn = null;
      return Response.json({ cancelled: true });
    }
    if (path === "/api/agent/oauth/paste") {
      finishSignIn?.(Response.json({ status: { ...connectedStatus, provider: "openai", model: "gpt-6.1-sol" }, models: [{ provider: "openai", id: "gpt-6.1-sol", name: "GPT-6.1 Sol" }] }));
      finishSignIn = null;
      return Response.json({ accepted: true });
    }
    throw new Error(`Unexpected request ${path}`);
  }) as typeof fetch;
  t.after(() => { globalThis.fetch = original; });
  const results: string[] = [];
  await dom.render(createElement(ConnectAi, { onConnected: (result: { providerName: string; modelName: string | null }) => { results.push(`${result.providerName}: ${result.modelName}`); } }));
  await dom.waitFor(() => Boolean(button(/^ChatGPT/)));

  await dom.act(() => button(/^ChatGPT/)!.click());
  await dom.waitFor(() => document.querySelector(".provider-sign-in-text")?.textContent === "Finish signing in to ChatGPT in your browser");
  await dom.waitFor(() => Boolean(button("Paste Link")));
  await dom.act(() => button("Cancel")!.click());
  await dom.waitFor(() => !document.querySelector(".provider-sign-in"));
  assert.equal(requests.at(-1)?.path, "/api/agent/oauth/cancel");
  assert.equal(document.querySelector(".connect-ai-error"), null, "a cancelled sign-in is not an error");
  assert.match(button(/^ChatGPT/)!.textContent!, /Sign in with your ChatGPT account/);

  await dom.act(() => button(/^ChatGPT/)!.click());
  await dom.waitFor(() => Boolean(button("Paste Link")));
  await dom.act(() => button("Paste Link")!.click());
  const field = document.querySelector<HTMLInputElement>(".provider-sign-in-paste input")!;
  assert.equal(document.activeElement, field);
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(field, " http://localhost:1455/auth/callback?code=c&state=s ");
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await dom.act(() => button("Continue")!.click());
  await dom.waitFor(() => results.length === 1);
  assert.deepEqual(requests.find((item) => item.path === "/api/agent/oauth/paste")?.body, { value: "http://localhost:1455/auth/callback?code=c&state=s" });
  assert.deepEqual(results, ["OpenAI: GPT-6.1 Sol"]);
});

test("first run keeps the App's folder registration contract and the dark default", async () => {
  const app = await read("web-local/src/App.tsx");
  assert.equal(defaultApplicationAppearance.mode, "dark");
  assert.match(app, /useApplicationAppearance/);
  assert.match(app, /body:\s*\{ connectedFolderRoot: selected\.path, folderGrantId: selected\.folderGrantId \}/);
  assert.match(app, /const selected = await picker\.chooseFolder\(\); if \(!selected\) return;[\s\S]*?\/api\/connected-folders\/local-folder/);
  // Set Up for Me and Organize wait for an AI connection instead of sending a turn that cannot start.
  const fileManager = await read("web-local/src/components/file-manager/FileManagerView.tsx");
  assert.match(fileManager, /function setUp\(target: ConnectedFolderSummary\) \{[^}]*withAi\(\(\) => \{ onCloseSetUpOffer\?\.\(target\.id\); sendToWorker\(target, connectedFolderSetUpMessage, "Set Up for Me"\); \}\);/);
  assert.match(fileManager, /function organize\(target: ConnectedFolderSummary\) \{\s*withAi\(\(\) => sendToWorker\(target, "Organize this folder\.", "Organize this folder\."\)\);/);
  // Every way a folder is connected offers to set it up, once.
  assert.equal(app.match(/offerSetUp\(/g)?.length, 3, "New Connected Folder, Connect Folder, and first run's Standard Folder");
  assert.match(fileManager, /function withAi\(send: \(\) => void\) \{\s*if \(fixtureMode \|\| agent\?\.configured\) \{ send\(\); return; \}\s*requestConnectAi\(send\);/);
});
