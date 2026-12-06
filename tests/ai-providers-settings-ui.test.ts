import { logicalEventController } from "./support/local-events.js";
import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import { createElement, type ComponentProps } from "react";
import { createDomHarness } from "./support/dom.js";
import type { AgentHarness } from "../web-local/src/types.js";

const { AiProvidersPane } = await import("../web-local/src/components/panes/AiProvidersPane.js");

const providers = (google: boolean, openai: boolean) => [
  { id: "google", name: "Google", configured: google },
  { id: "openai", name: "OpenAI", configured: openai },
];
function imageProviderResponse(overrides: Record<string, unknown> = {}) {
  return { providers: providers(true, false), ...overrides };
}
interface Request {
  path: string;
  init: RequestInit;
  body: Record<string, unknown> | null;
  finish: (body: unknown, status?: number) => void;
}

async function setup(t: TestContext, harnesses: AgentHarness[] = []) {
  const dom = await createDomHarness();
  const previous = globalThis.fetch;
  const requests: Request[] = [];
  const eventStreams = new Set<ReadableStreamDefaultController<Uint8Array>>();
  globalThis.fetch = ((input, init = {}) => {
    if (String(input) === "/api/events") return Promise.resolve(new Response(new ReadableStream<Uint8Array>({
      start(controller) {
        eventStreams.add(logicalEventController(controller, init));
        init.signal?.addEventListener("abort", () => { eventStreams.clear(); controller.close(); }, { once: true });
        // As the host does, each subscription says ready at once (this one names no connection to change in place).
        for (const { id } of JSON.parse(String(init.body)).subscriptions) controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify({ subscriptionId: id, ready: true })}\n\n`));
      },
    })));
    if (String(input).startsWith("/api/agent/apps")) return Promise.resolve(Response.json({ harnesses }));
    return new Promise<Response>((resolve) => {
      requests.push({
        path: String(input), init, body: init.body ? JSON.parse(String(init.body)) : null,
        finish: (body, responseStatus = 200) => resolve(new Response(JSON.stringify(body), { status: responseStatus, headers: { "content-type": "application/json" } })),
      });
    });
  }) as typeof fetch;
  t.after(async () => { await dom.cleanup(); globalThis.fetch = previous; });
  const render = (extra: Partial<ComponentProps<typeof AiProvidersPane>> = {}) => {
    const component = createElement(AiProvidersPane, extra);
    return dom.render(component);
  };
  const finish = async (request: Request, body: unknown, responseStatus = 200) => { await dom.act(async () => { request.finish(body, responseStatus); }); };
  const type = async (selector: string, value: string) => {
    await dom.act(() => {
      const field = dom.container.querySelector<HTMLInputElement | HTMLTextAreaElement>(selector)!;
      const prototype = field.tagName === "TEXTAREA" ? window.HTMLTextAreaElement.prototype : window.HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(prototype, "value")!.set!.call(field, value);
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
  };
  const row = (id: string) => dom.container.querySelector<HTMLElement>(`.ai-models-provider-item[data-provider-id="${id}"]`)!;
  const within = (id: string, text: string) => [...row(id).querySelectorAll("button")].find((item) => item.textContent === text)!;
  const button = (text: string) => [...dom.container.querySelectorAll("button")].find((item) => item.textContent === text)!;
  const hint = async () => {
    await dom.act(async () => {
      for (const controller of eventStreams) controller.enqueue(new TextEncoder().encode('data: {"type":"models"}\n\n'));
    });
  };
  return { dom, requests, render, finish, type, row, within, button, hint };
}

test("AI Providers shows what to do when a signed-in app lists no models", async t => {
  const ui = await setup(t, [{
    id: "codex", name: "Codex", installed: true, ready: true, signedIn: true, models: [],
    setupUrl: "https://example.test/codex", signInCommand: "codex", version: null, message: null, installCommand: null,
  }]);
  await ui.render();
  const app = () => ui.dom.container.querySelector('[data-harness-id="codex"]');
  await ui.dom.waitFor(() => Boolean(app()));
  assert.match(app()!.textContent!, /Codex.*Not Ready.*Uses a ChatGPT account.*Sign In/);
  await ui.finish(ui.requests[0]!, imageProviderResponse());
});

test("Image Providers lists Google and OpenAI, each with its status, a key field, and Remove", async t => {
  const ui = await setup(t);
  await ui.render();
  await ui.finish(ui.requests[0]!, imageProviderResponse());
  const section = ui.dom.container.querySelector('[aria-labelledby="ai-models-connection-heading"]')!;
  assert.equal(section.querySelector("h3")!.textContent, "Image Providers");
  assert.match(ui.row("google").textContent!, /Google.*API Key Saved/);
  assert.match(ui.row("openai").textContent!, /OpenAI.*Not Connected/);
  assert.ok(ui.within("google", "Change Key") && ui.within("google", "Remove"));
  assert.equal(ui.within("openai", "Remove"), undefined, "nothing to remove without a key");

  await ui.dom.act(() => ui.within("openai", "Add Key").click());
  const field = ui.dom.container.querySelector<HTMLInputElement>("#ai-models-api-key")!;
  assert.equal(field.type, "password");
  assert.equal(ui.within("openai", "Save Key").disabled, true, "nothing to save yet");
  await ui.type("#ai-models-api-key", "  synthetic-openai-key  ");
  await ui.dom.act(() => ui.within("openai", "Save Key").click());
  const save = ui.requests.at(-1)!;
  assert.equal(save.path, "/api/agent/configure");
  assert.deepEqual(save.body, { scope: "agent", provider: "openai", apiKey: "synthetic-openai-key" });
  await ui.finish(save, { providers: providers(true, true) });
  assert.equal(ui.dom.container.querySelector("#ai-models-api-key"), null, "the key field closes once saved");
  assert.match(ui.row("openai").textContent!, /API Key Saved/);
  assert.match(ui.row("openai").textContent!, /API key saved/);

  await ui.dom.act(() => ui.within("google", "Remove").click());
  const removal = ui.requests.at(-1)!;
  assert.equal(removal.path, "/api/agent/auth");
  assert.equal(removal.init.method, "DELETE");
  assert.deepEqual(removal.body, { scope: "agent", provider: "google" });
  await ui.finish(removal, { providers: providers(false, true) });
  assert.match(ui.row("google").textContent!, /Not Connected.*API key removed/);
});

test("Change Key keeps the saved key until an explicit save, and Cancel discards the replacement", async t => {
  const ui = await setup(t);
  await ui.render();
  await ui.finish(ui.requests[0]!, imageProviderResponse());
  const before = ui.requests.length;
  await ui.dom.act(() => ui.within("google", "Change Key").click());
  await ui.type("#ai-models-api-key", "synthetic-replacement");
  await ui.dom.act(() => ui.within("google", "Cancel").click());
  assert.equal(ui.dom.container.querySelector("#ai-models-api-key"), null);
  assert.equal(ui.requests.length, before, "nothing was sent");
  await ui.dom.act(() => ui.within("google", "Change Key").click());
  assert.equal(ui.dom.container.querySelector<HTMLInputElement>("#ai-models-api-key")!.value, "", "a reopened field starts empty");
});

test("AI Providers asks the person to connect again when saved credentials could not be read", async t => {
  const ui = await setup(t);
  let status = { credentialsNeedReentry: true };
  const desktop = window as unknown as { ampleFileDesktop?: unknown };
  desktop.ampleFileDesktop = { api: {}, settings: { getStatus: async () => status } };
  t.after(() => { delete desktop.ampleFileDesktop; });
  await ui.render();
  await ui.dom.waitFor(() => ui.requests.length > 0);
  await ui.finish(ui.requests[0]!, imageProviderResponse());
  await ui.dom.waitFor(() => /Add your keys again/i.test(ui.dom.container.textContent ?? ""));
  assert.equal(ui.dom.container.querySelector(".ai-models-credentials-notice")?.getAttribute("role"), "status");
  status = { credentialsNeedReentry: false };
  await ui.dom.act(() => { window.dispatchEvent(new window.Event("focus")); });
  await ui.dom.waitFor(() => !ui.dom.container.querySelector(".ai-models-credentials-notice"));
});

test("outside changes refresh a clean pane, and wait behind a key being typed", async (t) => {
  const ui = await setup(t);
  await ui.render();
  await ui.finish(ui.requests[0]!, imageProviderResponse());
  await ui.hint();
  await ui.finish(ui.requests.at(-1)!, imageProviderResponse({ providers: providers(false, false) }));
  assert.match(ui.row("google").textContent!, /Not Connected/, "a clean pane shows the key removed elsewhere");
  await ui.dom.act(() => ui.within("openai", "Add Key").click());
  await ui.type("#ai-models-api-key", "synthetic-unsaved-key");
  await ui.hint();
  await ui.finish(ui.requests.at(-1)!, imageProviderResponse({ providers: providers(true, false) }));
  assert.equal(ui.dom.container.querySelector<HTMLInputElement>("#ai-models-api-key")?.value, "synthetic-unsaved-key");
  assert.match(ui.row("google").textContent!, /Not Connected/, "the pane is left as it was");
  await ui.dom.act(() => ui.button("Reload").click());
  await ui.finish(ui.requests.at(-1)!, imageProviderResponse());
  assert.match(ui.row("google").textContent!, /API Key Saved/);
  assert.equal(ui.dom.container.querySelector("#ai-models-api-key"), null);
});

test("an incompatible Pi offers its update command through the Mac clipboard", async t => {
  const command = "npm install -g --ignore-scripts @earendil-works/pi-coding-agent";
  const ui = await setup(t, [{
    id: "pi", name: "Pi", installed: true, ready: false, signedIn: null, models: [], version: "0.75.4",
    message: "Update Pi to >=1.0.0, then retry.", installCommand: command, signInCommand: "pi", setupUrl: "https://pi.dev",
  }]);
  const writes: unknown[] = [];
  Object.defineProperty(window, "ampleFileDesktop", { configurable: true, value: { api: {}, clipboard: { write: async (value: unknown) => { writes.push(value); } } } });
  await ui.render();
  const copy = () => ui.dom.container.querySelector<HTMLButtonElement>('[aria-label="Copy Pi Command"]');
  await ui.dom.waitFor(() => Boolean(copy()));
  assert.match(ui.dom.container.textContent!, /Other AI Agent Apps.*Pi.*Not Ready.*Copy.*Update/);
  await ui.dom.act(() => copy()!.click());
  assert.deepEqual(writes, [{ text: command }]);
  assert.equal(copy()!.textContent, "Copied");
  await ui.finish(ui.requests[0]!, imageProviderResponse());
});
