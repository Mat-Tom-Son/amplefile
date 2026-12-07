import assert from "node:assert/strict";
import { createRequire, registerHooks } from "node:module";
import test from "node:test";
import { createElement } from "react";

import type { ModelChoice, ModelDefaults, ModelDefaultsTarget } from "../src/shared/model-defaults.js";
import { createDomHarness } from "./support/dom.js";
import { logicalEventController } from "./support/local-events.js";

const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
const assets = registerHooks({
  resolve(specifier, context, next) { return specifier === "@fluentui/react-icons" ? { url: "test:model-defaults-icons", shortCircuit: true } : next(specifier, context); },
  load(url, context, next) {
    if (url === "test:model-defaults-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
    if (/\.(png|svg)$/.test(url)) return { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true };
    return next(url, context);
  },
});
const { ModelDefaultsPane } = await import("../web-local/src/components/panes/ModelDefaultsPane.js");
assets.deregister();

const codex = { id: "codex", name: "Codex", ready: true, status: "Ready", models: [{ id: "fast", name: "Fast" }, { id: "deep", name: "Deep" }] };
const claude = { id: "claudeAgent", name: "Claude Code", ready: false, status: "Sign In Needed", models: [] };

/** Answers the window the way the local API does, keeping the table a save changes. */
function serve(start: ModelDefaults | { available: false }) {
  let table = start;
  let controls: ReadableStreamDefaultController<Uint8Array> | undefined;
  const saves: Array<{ target: ModelDefaultsTarget; choice: ModelChoice | null }> = [];
  const original = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input).replace(/^https?:\/\/[^/]+/, "");
    if (path.endsWith("/api/events")) return new Response(new ReadableStream<Uint8Array>({ start(controller) {
      controls = logicalEventController(controller, init);
      init?.signal?.addEventListener("abort", () => controller.close(), { once: true });
    } }));
    if (path === "/api/agent/image-models") return Response.json({ selected: null, selectedAvailable: true, automatic: null, models: [] });
    if (path !== "/api/agent/model-defaults") return new Response("{}", { status: 404 });
    if (init?.method === "PUT" && table.available) {
      const save = JSON.parse(String(init.body)) as { target: ModelDefaultsTarget; choice: ModelChoice | null };
      saves.push(save);
      const { target, choice } = save;
      table = {
        ...table,
        default: target.kind === "default" ? choice : table.default,
        agent: target.kind === "agent" ? { ...table.agent, own: choice } : table.agent,
        connectedFolders: table.connectedFolders.map((row) => target.kind === "connected-folder" && row.connectedFolderId === target.connectedFolderId ? { ...row, own: choice } : row),
      };
    }
    return Response.json(table);
  }) as typeof fetch;
  return {
    saves,
    replaceFolders(connectedFolders: ModelDefaults["connectedFolders"]) {
      if ("connectedFolders" in table) table = { ...table, connectedFolders };
      controls!.enqueue(new TextEncoder().encode('data: {"type":"connected-folders"}\n\n'));
    },
    restore: () => { globalThis.fetch = original; },
  };
}

const row = (id: string) => [...document.querySelectorAll<HTMLElement>("[data-model-defaults-row]")].find((node) => node.dataset.modelDefaultsRow === id)!;
/** What a row shows: its name, the model in its closed picker, and whether it follows the Worker Model or offers Use Default. */
const shown = () => [...document.querySelectorAll<HTMLElement>("[data-model-defaults-row]")].map((node) => [
  node.querySelector(".settings-model-label > span")!.textContent,
  /Fast|Deep|sonnet/.exec(node.querySelector('[aria-haspopup="listbox"]')!.textContent!)?.[0] ?? null,
  [...node.querySelectorAll("button")].some((button) => button.textContent === "Use Default") ? "Use Default"
    : node.querySelector("th small")?.textContent === "Follows the Worker Model." ? "Follows" : "",
]);

test("AI Models lists the Worker Model, the AmpleFile Agent and each Connected Folder under its own heading; choosing a model saves that row alone, and Use Default takes it back", async (t) => {
  const dom = await createDomHarness();
  HTMLElement.prototype.scrollIntoView = () => {};
  const api = serve({
    available: true, providers: [claude, codex], default: { provider: "codex", model: "fast" },
    agent: { name: "AmpleFile Agent", own: null },
    connectedFolders: [{ connectedFolderId: "notes", name: "Notes", own: null }, { connectedFolderId: "taxes", name: "Taxes", own: { provider: "codex", model: "deep" } }],
  });
  t.after(async () => { await dom.cleanup(); api.restore(); });
  await dom.render(createElement(ModelDefaultsPane, { connectedFolders: [], focus: { modelRow: "taxes" }, onOpenProviders() {} }));
  await dom.waitFor(() => Boolean(row("taxes")));

  assert.deepEqual(shown(), [["Worker Model", "Fast", ""], ["AmpleFile Agent", "Fast", "Follows"], ["Notes", "Fast", "Follows"], ["Taxes", "Deep", "Use Default"]]);
  const folders = document.querySelector('[aria-labelledby="model-defaults-folders-heading"][role="group"]')!;
  assert.equal(folders.querySelector("h3")!.textContent, "Connected Folders");
  assert.deepEqual([...folders.querySelectorAll<HTMLElement>("[data-model-defaults-row]")].map((node) => node.dataset.modelDefaultsRow), ["notes", "taxes"]);
  assert.ok(row("notes").querySelector(".settings-model-icon .fm-ic-folder"), "each Connected Folder is drawn as a folder");
  assert.equal(document.querySelector("#image-model")?.textContent, "Automatic");
  assert.equal([...document.querySelectorAll("button")].filter(button => button.textContent === "Open AI Providers").length, 1);
  assert.ok(row("taxes").contains(document.activeElement), "opened for one Connected Folder, the keyboard starts at its model");

  const pick = async (id: string, model: string) => {
    await dom.act(() => row(id).querySelector<HTMLButtonElement>('[aria-haspopup="listbox"]')!.click());
    const options = [...row(id).querySelectorAll<HTMLButtonElement>('[role="option"]')];
    // Only a ready provider's models are offered.
    assert.deepEqual(options.map((option) => [option.dataset.provider, option.dataset.modelId]), [["codex", "deep"], ["codex", "fast"]]);
    await dom.act(() => options.find((option) => option.dataset.modelId === model)!.click());
  };
  await pick("notes", "deep");
  await dom.waitFor(() => api.saves.length === 1);
  await dom.waitFor(() => shown()[2]![2] === "Use Default");
  assert.deepEqual(api.saves[0], { target: { kind: "connected-folder", connectedFolderId: "notes" }, choice: { provider: "codex", model: "deep" } });
  assert.deepEqual(shown(), [["Worker Model", "Fast", ""], ["AmpleFile Agent", "Fast", "Follows"], ["Notes", "Deep", "Use Default"], ["Taxes", "Deep", "Use Default"]]);

  await dom.act(() => [...row("taxes").querySelectorAll("button")].find((button) => button.textContent === "Use Default")!.click());
  await dom.waitFor(() => api.saves.length === 2);
  assert.deepEqual(api.saves[1], { target: { kind: "connected-folder", connectedFolderId: "taxes" }, choice: null });
  await dom.waitFor(() => shown()[3]![2] === "Follows");

  await pick("default", "deep");
  await dom.waitFor(() => api.saves.length === 3);
  assert.deepEqual(api.saves[2], { target: { kind: "default" }, choice: { provider: "codex", model: "deep" } });
  await pick("agent", "fast");
  await dom.waitFor(() => api.saves.length === 4);
  assert.deepEqual(api.saves[3], { target: { kind: "agent" }, choice: { provider: "codex", model: "fast" } });
  await dom.waitFor(() => shown()[1]![2] === "Use Default");
  assert.deepEqual(shown(), [["Worker Model", "Deep", ""], ["AmpleFile Agent", "Fast", "Use Default"], ["Notes", "Deep", "Use Default"], ["Taxes", "Deep", "Follows"]]);

  await dom.act(() => api.replaceFolders([{ connectedFolderId: "notes", name: "Research Notes", own: { provider: "codex", model: "deep" } }, { connectedFolderId: "plans", name: "Plans", own: null }]));
  await dom.waitFor(() => Boolean(row("plans")));
  assert.deepEqual(shown().slice(2), [["Research Notes", "Deep", "Use Default"], ["Plans", "Deep", "Follows"]]);
});

test("with no provider ready, AI Models says so and opens AI Providers; a model whose provider signed out stays named", async (t) => {
  const dom = await createDomHarness();
  const api = serve({
    available: true, providers: [claude, { ...codex, ready: false, status: "Not Ready", models: [] }], default: null,
    agent: { name: "AmpleFile Agent", own: { provider: "claudeAgent", model: "sonnet" } }, connectedFolders: [],
  });
  t.after(async () => { await dom.cleanup(); api.restore(); });
  let opened = 0;
  await dom.render(createElement(ModelDefaultsPane, { connectedFolders: [], onOpenProviders: () => { opened += 1; } }));
  await dom.waitFor(() => Boolean(row("agent")));
  assert.match(document.body.textContent!, /No AI agent app is ready on this computer\./);
  assert.deepEqual(shown(), [["Worker Model", null, ""], ["AmpleFile Agent", "sonnet", "Use Default"]]);
  assert.equal(document.getElementById("model-defaults-folders-heading"), null, "no Connected Folders, no heading");
  assert.equal(row("default").querySelector<HTMLButtonElement>('[aria-haspopup="listbox"]')!.disabled, true);
  await dom.act(() => [...document.querySelectorAll("button")].find((button) => button.textContent === "Open AI Providers")!.click());
  assert.equal(opened, 1);
});

test("the preview's table follows the Connected Folders it is given, draws each in its own color, and keeps a choice made in it", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const looks: Record<string, { color: string; symbol: null }> = { a: { color: "#123456", symbol: null }, b: { color: "#abcdef", symbol: null } };
  await dom.render(createElement(ModelDefaultsPane, { fixtureMode: true, connectedFolders: [{ id: "a", name: "Home projects" }, { id: "b", name: "Bathroom remodel" }], folderLook: (id: string) => looks[id], onOpenProviders() {} }));
  await dom.waitFor(() => Boolean(row("b")));
  assert.deepEqual([...document.querySelectorAll<HTMLElement>("[data-model-defaults-row]")].map((node) => node.dataset.modelDefaultsRow), ["default", "agent", "a", "b"]);
  assert.equal(row("b").querySelector<HTMLElement>(".fm-ic-folder.is-tinted")!.style.getPropertyValue("--fold-base"), "#abcdef");
  await dom.act(() => [...row("b").querySelectorAll("button")].find((button) => button.textContent === "Use Default")!.click());
  assert.equal(row("b").querySelector("th small")!.textContent, "Follows the Worker Model.");
});
