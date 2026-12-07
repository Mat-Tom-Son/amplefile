import assert from "node:assert/strict";
import test from "node:test";
import { createElement, useState } from "react";

import { createDomHarness } from "./support/dom.js";
import { ModelCatalogList, modelCatalogKey } from "../web-local/src/components/panes/ModelCatalogList.js";
import type { AgentModel } from "../web-local/src/types.js";

const model = (id: string, name: string, group: string): AgentModel => ({
  provider: "pi", providerName: "Pi", id, name, authConfigured: true, group: `Pi · ${group}`,
});
const catalog = [
  model("deepseek/deepseek-v4.1-flash", "DeepSeek V4.1 Flash", "DeepSeek"),
  model("anthropic/claude-sonnet-4.5", "Claude Sonnet 4.5", "Anthropic"),
  model("openai/gpt-5-mini", "GPT-5 Mini", "OpenAI"),
  model("google/gemini-2.5-pro", "Gemini 2.5 Pro", "Google"),
  model("google/gemini-2.5-flash", "Gemini 2.5 Flash", "Google"),
  model("qwen/qwen3-coder", "Qwen3 Coder", "Qwen"),
];

async function mount(t: Parameters<Parameters<typeof test>[1]>[0], models = catalog) {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const chosen: string[] = [];
  let submits = 0;
  function Screen() {
    const [value, setValue] = useState(modelCatalogKey(models[0]!));
    return createElement("form", { onSubmit: (event: { preventDefault: () => void }) => { event.preventDefault(); submits += 1; } },
      createElement("span", { id: "model-label" }, "Model"),
      createElement(ModelCatalogList, { id: "ai-model", labelledBy: "model-label", models, value, onChange: (next: string) => { chosen.push(next); setValue(next); } }),
      createElement("button", { type: "submit" }, "Save"));
  }
  await dom.render(createElement(Screen));
  const trigger = () => document.getElementById("ai-model") as HTMLButtonElement;
  const options = () => Array.from(document.querySelectorAll<HTMLButtonElement>('[role="option"]'));
  return { dom, chosen, trigger, options, submits: () => submits };
}

test("the closed control shows the chosen model and a click opens the searchable, grouped list", async (t) => {
  const ui = await mount(t);
  assert.equal(ui.trigger().getAttribute("aria-expanded"), "false");
  assert.equal(ui.trigger().dataset.modelId, "deepseek/deepseek-v4.1-flash");
  assert.match(ui.trigger().textContent ?? "", /DeepSeek V4\.1 Flash/);
  assert.equal(ui.options().length, 0);
  await ui.dom.act(() => ui.trigger().click());
  assert.equal(ui.trigger().getAttribute("aria-expanded"), "true");
  assert.equal(document.activeElement?.getAttribute("aria-label"), "Search models", "the search box takes focus when the list opens");
  assert.deepEqual(Array.from(document.querySelectorAll(".model-catalog-vendor")).map((node) => node.textContent), ["Pi · Anthropic", "Pi · DeepSeek", "Pi · Google", "Pi · OpenAI", "Pi · Qwen"]);
  assert.equal(ui.options().length, catalog.length);
  await ui.dom.act(() => ui.options().find((option) => option.dataset.modelId === "openai/gpt-5-mini")!.click());
  assert.equal(ui.trigger().getAttribute("aria-expanded"), "false");
  assert.deepEqual(ui.chosen, [modelCatalogKey(catalog[2]!)]);
  assert.equal(ui.trigger().dataset.modelId, "openai/gpt-5-mini");
  assert.equal(document.activeElement, ui.trigger(), "focus returns to the closed control");
  assert.equal(ui.submits(), 0);
});

test("typing filters the list and Enter picks the first match without saving the form", async (t) => {
  const ui = await mount(t);
  await ui.dom.act(() => ui.trigger().click());
  const search = document.activeElement as HTMLInputElement;
  await ui.dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(search, "gemini");
    search.dispatchEvent(new Event("input", { bubbles: true }));
  });
  assert.deepEqual(ui.options().map((option) => option.dataset.modelId), ["google/gemini-2.5-flash", "google/gemini-2.5-pro"]);
  await ui.dom.press("Enter", { isComposing: true });
  assert.deepEqual(ui.chosen, [], "committing composed search text leaves the chooser open");
  await ui.dom.press("Escape", { isComposing: true });
  assert.equal(ui.trigger().getAttribute("aria-expanded"), "true", "Escape belongs to the input method during composition");
  await ui.dom.press("Enter");
  assert.deepEqual(ui.chosen, [modelCatalogKey(catalog[4]!)]);
  assert.equal(ui.trigger().getAttribute("aria-expanded"), "false");
  assert.equal(ui.submits(), 0, "Enter in the search box never submits the enclosing form");
});

test("arrow keys open onto the options, and Escape closes the list before the window can see it", async (t) => {
  const ui = await mount(t);
  let escapesSeen = 0;
  const windowSaw = () => { escapesSeen += 1; };
  document.addEventListener("keydown", (event) => { if (event.key === "Escape") windowSaw(); }, true);
  ui.trigger().focus();
  await ui.dom.press("ArrowDown");
  assert.equal(ui.trigger().getAttribute("aria-expanded"), "true");
  assert.equal(document.activeElement?.getAttribute("data-model-id"), "anthropic/claude-sonnet-4.5", "ArrowDown opens onto the first option");
  await ui.dom.press("End");
  assert.equal(document.activeElement?.getAttribute("data-model-id"), "qwen/qwen3-coder");
  await ui.dom.press("ArrowDown");
  assert.equal(document.activeElement?.getAttribute("data-model-id"), "anthropic/claude-sonnet-4.5", "the list wraps");
  await ui.dom.act(() => { window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); });
  assert.equal(ui.trigger().getAttribute("aria-expanded"), "false");
  assert.equal(document.activeElement, ui.trigger());
  assert.equal(escapesSeen, 0, "a document listener, such as the Settings window's, never receives the Escape");
  assert.deepEqual(ui.chosen, []);
});

test("AI agent apps with the same model id can be searched and selected separately", async t => {
  const providers = [
    { ...model("same-model", "Same Model", "Common"), provider: "claudeAgent", providerName: "Claude Code", group: undefined },
    { ...model("same-model", "Same Model", "Common"), provider: "codex", providerName: "Codex", group: undefined },
  ];
  const ui = await mount(t, providers);
  await ui.dom.act(() => ui.trigger().click());
  assert.equal(ui.options().filter(option => option.getAttribute("aria-selected") === "true").length, 1);
  const search = document.activeElement as HTMLInputElement;
  await ui.dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(search, "codex");
    search.dispatchEvent(new Event("input", { bubbles: true }));
  });
  assert.deepEqual(ui.options().map((option) => option.dataset.provider), ["codex"]);
  await ui.dom.act(() => ui.options()[0]!.click());
  assert.deepEqual(ui.chosen, [modelCatalogKey(providers[1]!)]);
  assert.equal(ui.trigger().dataset.provider, "codex");
  assert.match(ui.trigger().textContent!, /Same ModelCodex/);
});
