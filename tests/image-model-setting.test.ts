import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { chooseImageModel, chooseImageRoute, codexImageModel } from "../src/local/agent/image-generation-tool.js";
import { ImageProviderKeyFile, type ImageProviderId } from "../src/local/agent/image-provider-keys.js";
import { startLocalApi } from "../src/local/server.js";
import { settingsEngine } from "./support/engine.js";

function memoryKeys(initial: Partial<Record<ImageProviderId, string>> = {}) {
  const keys = new Map(Object.entries(initial) as Array<[ImageProviderId, string]>);
  return {
    configured: async () => [...keys.keys()],
    get: async (provider: ImageProviderId) => keys.get(provider),
    set: async (provider: ImageProviderId, key: string) => { keys.set(provider, key); },
    remove: async (provider: ImageProviderId) => { keys.delete(provider); },
  };
}

test("the saved image model is used while its provider has a key, and Automatic otherwise", async () => {
  const keys = memoryKeys({ google: "test-key-not-real" });
  assert.equal((await chooseImageModel(keys, undefined, { provider: "google", id: "gemini-3-pro-image" })).id, "gemini-3-pro-image");
  assert.equal((await chooseImageModel(keys, undefined, { provider: "openai", id: "gpt-image-2" })).id, "gemini-3.1-flash-image", "a choice without a key falls back to Automatic");
  assert.equal((await chooseImageModel(keys, { provider: "google", id: "gemini-2.5-flash-image" }, { provider: "google", id: "gemini-3-pro-image" })).id, "gemini-2.5-flash-image", "a model the Worker names wins");
});

test("Automatic uses an API-key model when a key is saved, otherwise Codex while it is Ready, and the Codex choice wins while Ready", async () => {
  const ready = async () => true;
  const notReady = async () => false;
  const route = async (...args: Parameters<typeof chooseImageRoute>) => {
    const chosen = await chooseImageRoute(...args);
    return chosen.kind === "codex" ? "codex" : chosen.model.id;
  };
  const withKey = memoryKeys({ google: "test-key-not-real" });
  assert.equal(await route(withKey, ready), "gemini-3.1-flash-image", "a saved key comes first under Automatic");
  assert.equal(await route(withKey, notReady), "gemini-3.1-flash-image");
  assert.equal(await route(memoryKeys(), ready), "codex", "without a key Automatic asks Codex");
  await assert.rejects(() => route(memoryKeys(), notReady), (error: Error) =>
    /Codex signed in/.test(error.message) && /OpenAI or Google API key/.test(error.message), "with neither, the tool names both ways");

  assert.equal(await route(withKey, ready, undefined, codexImageModel), "codex", "the Codex choice wins over a key");
  assert.equal(await route(withKey, notReady, undefined, codexImageModel), "gemini-3.1-flash-image", "a Codex choice that is not Ready falls back to Automatic");
  await assert.rejects(() => route(memoryKeys(), notReady, undefined, codexImageModel), /No picture maker/);
  assert.equal(await route(withKey, ready, undefined, { provider: "google", id: "gemini-3-pro-image" }), "gemini-3-pro-image");

  assert.equal(await route(withKey, ready, codexImageModel, { provider: "google", id: "gemini-3-pro-image" }), "codex", "a model named for one picture wins");
  await assert.rejects(() => route(withKey, notReady, codexImageModel), /Codex is not ready/);
  assert.equal(await route(memoryKeys({ openai: "test-key-not-real" }), ready, { provider: "openai", id: "gpt-image-1" }, codexImageModel), "gpt-image-1");
});

test("Settings lists Codex while it is Ready, uses it for Automatic without a key, and saves it as a choice", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-image-model-codex-"));
  t.after(() => rm(sandbox, { recursive: true, force: true }));
  const keys = memoryKeys();
  const api = await startLocalApi({ port: 0, stateBase: join(sandbox, "state"), connectedFolderBase: join(sandbox, "content"), loadEnv: false,
    imageKeys: keys, engine: settingsEngine(sandbox) });
  t.after(() => api.close());
  const json = async (path: string, body?: unknown) => {
    const response = await fetch(`${api.origin}${path}`, body === undefined ? {} : { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
    return { status: response.status, body: await response.json() as Record<string, any> };
  };
  const codex = { provider: "codex", providerName: "Codex", id: "codex", name: "Codex · ChatGPT sign-in" };
  const initial = await json("/api/agent/image-models");
  assert.deepEqual(initial.body.models, [codex]);
  assert.deepEqual(initial.body.automatic, codex, "without a key Automatic uses Codex");
  await keys.set("google", "test-key-not-real");
  const keyed = await json("/api/agent/image-models");
  assert.equal(keyed.body.automatic.id, "gemini-3.1-flash-image", "a key comes first under Automatic");
  assert.deepEqual(keyed.body.models[0], codex);
  const chosen = await json("/api/agent/image-model", { model: { provider: "codex", id: "codex" } });
  assert.equal(chosen.status, 200);
  assert.deepEqual(chosen.body.selected, { provider: "codex", id: "codex" });
  assert.equal(chosen.body.selectedAvailable, true);
});

test("editing a provider preserves an unreadable key file and works after the file is repaired", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-image-keys-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const file = join(root, "keys.json");
  const keys = new ImageProviderKeyFile(file);
  for (const damaged of ["{", JSON.stringify({ version: 1, keys: { google: 42 } })]) {
    await writeFile(file, damaged);
    await assert.rejects(keys.set("openai", "new"), /Check or restore/);
    await assert.rejects(keys.remove("google"), /Check or restore/);
    assert.equal(await readFile(file, "utf8"), damaged);
  }
  await writeFile(file, JSON.stringify({ version: 1, keys: { google: "kept" } }));
  await keys.set("openai", "new");
  assert.equal(await keys.get("google"), "kept");
});

test("Settings saves a key it never returns, one image model for every Worker, refuses a model without a key, and returns to Automatic", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-image-model-setting-"));
  t.after(() => rm(sandbox, { recursive: true, force: true }));
  const keyFile = join(sandbox, "state", "image-provider-keys.json");
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
    imageKeys: new ImageProviderKeyFile(keyFile),
  });
  try {
    const request = async (path: string, body?: unknown, method = "POST") => {
      const response = await fetch(`${api.origin}${path}`, body === undefined ? {} : { method, headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
      return { status: response.status, text: await response.text() };
    };
    const json = async (path: string, body?: unknown, method?: string) => {
      const answer = await request(path, body, method);
      return { status: answer.status, body: JSON.parse(answer.text) as Record<string, any> };
    };
    const initial = await json("/api/agent/image-models");
    assert.equal(initial.status, 200);
    assert.equal(initial.body.selected, null, "Automatic until someone chooses");
    assert.deepEqual(initial.body.models, [], "no key, no models");
    assert.equal(initial.body.automatic, null);

    const saved = await request("/api/agent/configure", { scope: "agent", provider: "google", apiKey: "  test-secret-not-real  " });
    assert.equal(saved.status, 200);
    assert.ok(!saved.text.includes("test-secret-not-real"), "the key never comes back to the window");
    assert.deepEqual(JSON.parse(saved.text).providers, [{ id: "google", name: "Google", configured: true }, { id: "openai", name: "OpenAI", configured: false }]);
    assert.equal(JSON.parse(await readFile(keyFile, "utf8")).keys.google, "test-secret-not-real");
    assert.equal((await stat(keyFile)).mode & 0o777, 0o600, "only its owner can read the key file");
    assert.ok(!(await request("/api/agent/image-models")).text.includes("test-secret-not-real"));
    assert.equal((await request("/api/agent/configure", { scope: "agent", provider: "openrouter", apiKey: "x" })).status, 400, "only OpenAI and Google take a key");

    const models = await json("/api/agent/image-models");
    assert.ok(models.body.models.every((item: { provider: string }) => item.provider === "google"));
    assert.equal(models.body.automatic?.id, "gemini-3.1-flash-image");

    const chosen = await json("/api/agent/image-model", { model: { provider: "google", id: "gemini-3-pro-image" } });
    assert.equal(chosen.status, 200);
    assert.deepEqual(chosen.body.selected, { provider: "google", id: "gemini-3-pro-image" });
    assert.equal(chosen.body.selectedAvailable, true);
    assert.deepEqual((await json("/api/agent/image-models")).body.selected, { provider: "google", id: "gemini-3-pro-image" }, "it persists");

    const refused = await json("/api/agent/image-model", { model: { provider: "openai", id: "gpt-image-2" } });
    assert.equal(refused.status, 400);
    assert.match(refused.body.error ?? JSON.stringify(refused.body), /no API key/);
    assert.equal((await json("/api/agent/image-model", { model: "nope" })).status, 400);

    const removed = await json("/api/agent/auth", { scope: "agent", provider: "google" }, "DELETE");
    assert.equal(removed.status, 200);
    assert.equal(JSON.parse(await readFile(keyFile, "utf8")).keys.google, undefined);
    assert.equal((await json("/api/agent/image-models")).body.selectedAvailable, false, "a choice whose key was removed waits for Automatic");

    const automatic = await json("/api/agent/image-model", { model: null });
    assert.equal(automatic.body.selected, null);
  } finally {
    await api.close();
  }
});

test("the Image model section shows Automatic with its pick, and saves a choice at once", async (t) => {
  const { createDomHarness } = await import("./support/dom.js");
  const { createElement, useState } = await import("react");
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const posts: unknown[] = [];
  const models = [
    { provider: "google", providerName: "Google", id: "gemini-3.1-flash-image", name: "Google: Nano Banana 2" },
    { provider: "openai", providerName: "OpenAI", id: "gpt-image-2", name: "OpenAI: GPT Image 2" },
  ];
  const originalFetch = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (!url.endsWith("/api/agent/image-model") || init?.method !== "POST") throw new Error(`unexpected ${url}`);
    const body = JSON.parse(String(init.body)) as { model: { provider: string; id: string } | null };
    posts.push(body.model);
    return new Response(JSON.stringify({ selected: body.model, selectedAvailable: true, automatic: models[0], models }), { status: 200, headers: { "content-type": "application/json" } });
  }) as typeof fetch;
  t.after(() => { globalThis.fetch = originalFetch; });
  const { ImageModelSection } = await import("../web-local/src/components/panes/ImageModelSection.js");
  function Host() {
    const [settings, setSettings] = useState({ selected: null, selectedAvailable: true, automatic: models[0]!, models } as never);
    return createElement("table", null, createElement("tbody", null, createElement(ImageModelSection, { settings, onChange: setSettings })));
  }
  await dom.render(createElement(Host));
  assert.equal(dom.container.querySelector(".model-catalog-name")?.textContent, "Nano Banana 2", "Automatic shows its current pick without the vendor prefix");
  assert.equal(dom.container.querySelector(".model-catalog-id")?.textContent, "Automatic");
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>(".model-catalog button")!.click());
  const option = () => Array.from(document.querySelectorAll<HTMLButtonElement>('[role="option"]')).find((item) => item.dataset.modelId === "gpt-image-2")!;
  await dom.waitFor(() => Boolean(option()));
  await dom.act(() => option().click());
  await dom.waitFor(() => posts.length === 1);
  assert.deepEqual(posts, [{ provider: "openai", id: "gpt-image-2" }], "picking saves at once");
  await dom.waitFor(() => dom.container.querySelector(".model-catalog-name")?.textContent === "GPT Image 2");
});

test("the Image Model row says plainly what Automatic uses", async () => {
  const { imageModelNote } = await import("../web-local/src/components/panes/ImageModelSection.js");
  const codex = { provider: "codex", providerName: "Codex", id: "codex", name: "Codex · ChatGPT sign-in" };
  const google = { provider: "google", providerName: "Google", id: "gemini-3.1-flash-image", name: "Google: Nano Banana 2" };
  assert.equal(imageModelNote({ selected: null, selectedAvailable: true, automatic: codex, models: [codex] }),
    "Automatic uses Codex with your ChatGPT sign-in. Chats on other AI agent apps ask Codex for each picture.");
  assert.equal(imageModelNote({ selected: null, selectedAvailable: true, automatic: google, models: [codex, google] }),
    "Automatic uses Nano Banana 2 with your Google API key.");
  assert.equal(imageModelNote({ selected: { provider: "codex", id: "codex" }, selectedAvailable: true, automatic: google, models: [codex, google] }),
    "Chats on other AI agent apps ask Codex for each picture.");
  assert.equal(imageModelNote({ selected: { provider: "google", id: google.id }, selectedAvailable: true, automatic: google, models: [google] }), null);
  assert.equal(imageModelNote({ selected: null, selectedAvailable: true, automatic: null, models: [] }), null, "the page's setup note covers this");
});
