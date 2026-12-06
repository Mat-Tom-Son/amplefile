import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { createFileManagerHarness, type ApiAnswer } from "./support/file-manager.js";
import type { AgentModel, AgentStatus, ConnectedFolderSummary } from "../web-local/src/types.js";

// Customize Connected Folder's Worker section: this Worker's model and
// instructions, saved through the routes Settings → AI Models uses, in the real
// file manager window (jsdom, a mocked local API).
const lab = { id: "lab", name: "Lab", connectedFolderRoot: "/tmp/lab", location: { storage: "linked" } } as ConnectedFolderSummary;

const model = (provider: string, id: string, name: string, authConfigured = true): AgentModel => ({ provider, providerName: provider === "anthropic" ? "Anthropic" : "OpenAI", id, name, authConfigured });
const models = [model("anthropic", "claude-sonnet", "Claude Sonnet"), model("anthropic", "claude-opus", "Claude Opus"), model("openai", "gpt-5", "GPT-5", false)];

interface Backend { status: AgentStatus; instructions: string; posts: Array<{ path: string; body: unknown }>; refuseInstructions: string | null }

function answerFor(backend: Backend): ApiAnswer {
  return (path, options) => {
    if (path === "/api/agent/models?scope=connected-folder&connectedFolderId=lab") return { models, status: backend.status };
    if (path === "/api/agent/configure") {
      backend.posts.push({ path, body: options.body });
      const { provider, model: id } = options.body as { provider: string; model: string };
      backend.status = { ...backend.status, provider, model: id };
      return { status: backend.status };
    }
    if (path.startsWith("/api/agent/instructions?")) return { instructions: backend.instructions };
    if (path === "/api/agent/instructions") {
      backend.posts.push({ path, body: options.body });
      if (backend.refuseInstructions) throw new Error(backend.refuseInstructions);
      backend.instructions = (options.body as { instructions: string }).instructions.trim();
      return { instructions: backend.instructions };
    }
    if (path === "/api/connected-folders/lab/role") return { role: null };
    if (path.startsWith("/api/agent/status")) return { status: { ready: true, configured: true } };
    if (path.startsWith("/api/agent/composer")) return { composer: null };
    if (path === "/api/standard-folders") return { folders: [] };
    if (path.includes("/tree")) return { tree: [] };
    if (path.endsWith("/automations")) return { automations: [] };
    if (path.endsWith("/conversations")) return { conversations: [] };
    if (path === "/api/connected-folders/activity") return { running: [] };
    if (path.endsWith("/suggestions")) return { suggestions: [] };
    if (path.includes("/history/checkpoints")) return { checkpoints: [] };
    return undefined;
  };
}

async function openWorker(t: Parameters<typeof createFileManagerHarness>[0], backend: Backend, answer = answerFor(backend)) {
  const harness = await createFileManagerHarness(t, answer);
  const settings: unknown[][] = [];
  await harness.dom.render(createElement(harness.module.FileManagerView, {
    connectedFolder: lab, connectedFolders: [lab], agent: { ready: true, configured: true } as AgentStatus, fixture: null,
    onSwitchConnectedFolder() {}, onOpenSettings(...args: unknown[]) { settings.push(args); }, onRefreshBootstrap: async () => {}, onCreateConnectedFolder() {}, onOpenFolder() {}, onError() {},
  }));
  const { container } = harness.dom;
  const customize = () => [...container.querySelectorAll<HTMLButtonElement>("aside.fm-panel .fm-info-tile")].find((tile) => tile.textContent === "Customize");
  await harness.dom.waitFor(() => Boolean(customize()));
  await harness.dom.act(() => customize()!.click());
  await harness.dom.waitFor(() => Boolean(container.querySelector(':is([role="alert"], .model-catalog-trigger)')) && Boolean(container.querySelector<HTMLTextAreaElement>('[role="dialog"] textarea:not(:disabled)')));
  const section = container.querySelector<HTMLElement>("#folder-appearance-section-worker")!;
  const type = async (element: HTMLTextAreaElement, value: string) => harness.dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value")!.set!.call(element, value);
    element.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  return { ...harness, container, section, settings, type, textarea: () => section.querySelector<HTMLTextAreaElement>("textarea")! };
}

const backend = (extra: Partial<Backend> = {}): Backend => ({ status: { ready: true, configured: true, provider: "anthropic", model: "claude-sonnet" } as AgentStatus, instructions: "Be brief.", posts: [], refuseInstructions: null, ...extra });

test("Customize shows this Worker's model and instructions, and choosing a model saves it for this Connected Folder", async (t) => {
  const state = backend();
  const view = await openWorker(t, state);
  assert.equal(view.section.querySelector("h3")?.textContent, "Worker");
  assert.match(view.section.querySelector(".customize-model-row")!.textContent ?? "", /Model.*Applies to the Worker’s next message.*Claude Sonnet/s);
  assert.equal(view.textarea().value, "Be brief.");
  await view.dom.act(() => view.section.querySelector<HTMLButtonElement>(".model-catalog-trigger")!.click());
  const options = [...view.section.querySelectorAll<HTMLButtonElement>('[role="option"]')];
  assert.deepEqual(options.map((option) => option.dataset.modelId), ["claude-opus", "claude-sonnet"], "only models a provider is connected for");
  await view.dom.act(() => options[0]!.click());
  await view.dom.waitFor(() => view.section.querySelector(".customize-model-row .customize-feedback")?.textContent === "Saved");
  assert.deepEqual(state.posts, [{ path: "/api/agent/configure", body: { scope: "connected-folder", connectedFolderId: "lab", provider: "anthropic", model: "claude-opus" } }]);
  assert.match(view.section.querySelector(".model-catalog-trigger")!.textContent ?? "", /Claude Opus/);
});

test("instructions save on Save, say Unsaved until then, and a refusal keeps the draft with the host's words", async (t) => {
  const state = backend({ refuseInstructions: "Wait for the current capability change to finish." });
  const view = await openWorker(t, state);
  const save = () => view.section.querySelector<HTMLButtonElement>(".customize-instructions button[type=submit]")!;
  assert.equal(save().disabled, true, "nothing to save yet");
  await view.type(view.textarea(), "Be brief. Use metric units.");
  assert.equal(view.section.querySelector(".customize-instructions .customize-feedback")?.textContent, "Unsaved");
  await view.dom.act(() => save().click());
  await view.dom.waitFor(() => Boolean(view.section.querySelector('.customize-instructions [role="alert"]')));
  assert.equal(view.section.querySelector('.customize-instructions [role="alert"]')!.textContent, "Wait for the current capability change to finish.");
  assert.equal(view.textarea().value, "Be brief. Use metric units.");
  state.refuseInstructions = null;
  await view.dom.act(() => save().click());
  await view.dom.waitFor(() => view.section.querySelector(".customize-instructions .customize-feedback")?.textContent === "Saved");
  assert.equal(state.instructions, "Be brief. Use metric units.");
  assert.deepEqual(state.posts.at(-1), { path: "/api/agent/instructions", body: { scope: "connected-folder", connectedFolderId: "lab", instructions: "Be brief. Use metric units." } });
  assert.equal(save().disabled, true);
});

test("the Instructions ⓘ explains them, and Escape closes the note before the dialog", async (t) => {
  const view = await openWorker(t, backend());
  const tip = view.section.querySelector<HTMLButtonElement>('button[aria-label="About Instructions"]')!;
  const note = view.container.ownerDocument.getElementById(tip.getAttribute("aria-describedby")!)!;
  assert.equal(note.hidden, true);
  assert.match(note.textContent ?? "", /apply to every message/);
  await view.dom.act(() => tip.focus());
  assert.equal(note.hidden, false);
  await view.dom.press("Escape");
  assert.equal(note.hidden, true);
  assert.ok(view.container.querySelector('[role="dialog"]'), "the dialog stays open");
  await view.dom.press("Escape");
  await view.dom.waitFor(() => !view.container.querySelector('[role="dialog"]'));
});

test("the Worker section opens Settings → AI Models at this Connected Folder's row", async (t) => {
  const view = await openWorker(t, backend());
  const link = [...view.section.querySelectorAll<HTMLButtonElement>(".customize-footnote button")].find((button) => button.textContent === "Open AI Models")!;
  await view.dom.act(() => link.click());
  assert.deepEqual(view.settings.map((args) => args.slice(0, 2)), [["ai-models", "lab"]]);
  assert.equal(typeof view.settings[0]![2], "function", "Settings offers Back to this dialog");
});

test("choosing the suggested model saves it when the Worker's previous model has left the catalog", async t => {
  const state = backend({ status: { ready: true, configured: false, provider: "anthropic", model: "retired-model" } as AgentStatus });
  const view = await openWorker(t, state);
  const trigger = view.section.querySelector<HTMLButtonElement>(".model-catalog-trigger")!;
  await view.dom.act(() => trigger.click());
  await view.dom.act(() => view.section.querySelector<HTMLButtonElement>('[role="option"][data-model-id="claude-sonnet"]')!.click());
  assert.equal(state.status.model, "claude-sonnet");
  assert.equal(state.posts.length, 1);
  await view.dom.act(() => trigger.click());
  await view.dom.act(() => view.section.querySelector<HTMLButtonElement>('[role="option"][data-model-id="claude-sonnet"]')!.click());
  assert.equal(state.posts.length, 1, "choosing the saved selection again needs no write");
});

test("a refresh started before a local save cannot restore the old model or instructions", async t => {
  const state = backend();
  const answer = answerFor(state);
  let delay = false;
  let finishRead: (() => void) | undefined;
  const view = await openWorker(t, state, (path, options) => {
    const snapshot = answer(path, options);
    if (delay && path.startsWith("/api/agent/models?")) {
      delay = false;
      return new Promise(resolve => { finishRead = () => resolve(snapshot); });
    }
    return snapshot;
  });
  delay = true;
  await view.dom.act(() => view.streams.get("/api/amplefile-agent/control-events")?.onmessage?.({ data: '{"type":"models"}' }));
  assert.ok(finishRead);
  await view.dom.act(() => view.section.querySelector<HTMLButtonElement>(".model-catalog-trigger")!.click());
  await view.dom.act(() => view.section.querySelector<HTMLButtonElement>('[role="option"][data-model-id="claude-opus"]')!.click());
  await view.type(view.textarea(), "Use metric units.");
  await view.dom.act(() => view.section.querySelector<HTMLButtonElement>(".customize-instructions button[type=submit]")!.click());
  await view.dom.act(finishRead);
  assert.equal(view.textarea().value, state.instructions);
  assert.equal(view.section.querySelector<HTMLElement>(".model-catalog-trigger")?.dataset.modelId, state.status.model);
});

test("Customize can load and save Worker instructions while Chat models are unavailable", async (t) => {
  const state = backend();
  const answer = answerFor(state);
  const view = await openWorker(t, state, (path, options) => {
    if (path.startsWith("/api/agent/models?")) throw new Error("The AmpleFile Engine is not running.");
    return answer(path, options);
  });
  assert.match(view.section.querySelector('.customize-model-row [role="alert"]')?.textContent ?? "", /Engine is not running/);
  assert.equal(view.textarea().value, "Be brief.");
  await view.type(view.textarea(), "Use metric units.");
  await view.dom.act(() => view.section.querySelector<HTMLButtonElement>(".customize-instructions button[type=submit]")!.click());
  await view.dom.waitFor(() => view.section.querySelector(".customize-instructions .customize-feedback")?.textContent === "Saved");
  assert.equal(state.instructions, "Use metric units.");
});
