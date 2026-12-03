import assert from "node:assert/strict";
import test from "node:test";
import { createRequire, registerHooks } from "node:module";
import { createElement } from "react";
import { createDomHarness } from "./support/dom.js";
import type { ChatMessage } from "../web-local/src/types.js";
import { batchChatFileLinks } from "../web-local/src/lib/chat-file-link-batches.js";

const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
const icons = registerHooks({
  resolve(specifier, context, next) { return specifier === "@fluentui/react-icons" ? { url: "test:message-link-icons", shortCircuit: true } : next(specifier, context); },
  load(url, context, next) {
    if (url === "test:message-link-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
    if (/\.(?:png|svg)(?:\?|$)/u.test(url)) return { format: "module", source: `export default ${JSON.stringify(url)};`, shortCircuit: true };
    return next(url, context);
  },
});
const { ChatMessageRow } = await import("../web-local/src/components/chat/messages.js");
icons.deregister();

const reply = (id: string, content: string): ChatMessage => ({ id, role: "assistant", content, createdAt: "2026-09-27T12:00:00Z" });

test("Worker replies share a bounded lookup and receive only their own file links", async () => {
  const calls: string[][] = [];
  const resolve = batchChatFileLinks(async paths => {
    calls.push(paths);
    return new Map(paths.map(name => [name, `Docs/${name}`]));
  });
  const names = Array.from({ length: 36 }, (_, i) => `note-${i}.md`);
  const results = await Promise.all(names.map(name => resolve([name, "shared.md"])));
  assert.deepEqual(calls.map(paths => paths.length), [32, 6]);
  for (const [i, links] of results.entries()) {
    assert.deepEqual([...links], [[names[i], `Docs/${names[i]}`], ["shared.md", "Docs/shared.md"]]);
  }
  await resolve(["shared.md"]);
  assert.equal(calls.length, 3, "a fresh mount checks the folder again");
});

test("a cancelled reply leaves the shared lookup running until its last reader leaves", async () => {
  let active: AbortSignal | undefined;
  const resolve = batchChatFileLinks(async (_paths, signal) => {
    active = signal;
    return new Promise((_ok, fail) => signal.addEventListener("abort", () => fail(signal.reason), { once: true }));
  });
  const a = new AbortController(), b = new AbortController();
  const first = resolve(["a.md"], a.signal), second = resolve(["b.md"], b.signal);
  await Promise.resolve();
  a.abort();
  await assert.rejects(first, { name: "AbortError" });
  assert.equal(active?.aborted, false);
  b.abort();
  await assert.rejects(second, { name: "AbortError" });
  assert.equal(active?.aborted, true);
});

function rowProps(message: ChatMessage, resolver: (paths: string[], signal?: AbortSignal) => Promise<Map<string, string>>, onOpen: (path: string) => void) {
  return {
    message, copied: false, showLanding: false, suppressEnterAnimation: true, showRuntimePreview: false, runtimePreviews: [],
    connectedFolderId: "folder", connectedFolderRoot: "/folder", onOpenConnectedFolderFile: onOpen,
    resolveConnectedFolderPathLinks: resolver, onCopyMessage() {},
  };
}

test("resolving a reply's file links keeps its elements, and re-rendering never re-resolves or replaces them", async (t) => {
  const dom = await createDomHarness(); t.after(() => dom.cleanup());
  const asked: string[][] = [];
  const resolver = async (paths: string[]) => { asked.push(paths); return new Map([["notes.md", "Docs/notes.md"]]); };
  const opened: string[] = [];
  const onOpen = (path: string) => { opened.push(path); };
  const message = reply("links-kept", "Read notes.md before the review.\n\nSecond paragraph stays put.");
  await dom.render(createElement(ChatMessageRow, rowProps(message, resolver, onOpen)));
  const second = [...dom.container.querySelectorAll("p")].find((item) => item.textContent === "Second paragraph stays put.")!;
  assert.ok(second);
  await dom.waitFor(() => Boolean(dom.container.querySelector(".connected-folder-file-link")));
  assert.equal([...dom.container.querySelectorAll("p")].includes(second), true, "resolving links re-renders only the linked text");
  // A row re-render (copied state flips) with the same callbacks keeps every element.
  await dom.render(createElement(ChatMessageRow, { ...rowProps(message, resolver, onOpen), copied: true }));
  await dom.render(createElement(ChatMessageRow, { ...rowProps(message, resolver, onOpen), copied: false }));
  assert.equal([...dom.container.querySelectorAll("p")].includes(second), true);
  assert.equal(asked.length, 1, "the same reply resolves its links once");
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>(".connected-folder-file-link")!.click());
  assert.deepEqual(opened, ["Docs/notes.md"]);
});

test("a reply whose mentions resolve to nothing is not re-resolved when its parent re-renders", async (t) => {
  const dom = await createDomHarness(); t.after(() => dom.cleanup());
  let asked = 0;
  const resolver = async () => { asked++; return new Map<string, string>(); };
  const message = reply("links-empty", "Nothing named missing.md exists.");
  await dom.render(createElement(ChatMessageRow, rowProps(message, resolver, () => {})));
  await dom.waitFor(() => asked === 1);
  // A parent that hands a fresh open callback (any re-render of the file
  // manager) must not re-post the reply's paths.
  await dom.render(createElement(ChatMessageRow, rowProps(message, resolver, () => {})));
  await dom.settle();
  assert.equal(asked, 1);
});

test("reopening a Chat resolves a file mention against the current folder contents", async t => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const message = reply("reopened", "Open notes.md for the meeting.");
  let path = "Drafts/notes.md";
  const resolve = async () => new Map([["notes.md", path]]);
  const opened: string[] = [];
  const row = () => createElement(ChatMessageRow, rowProps(message, resolve, value => opened.push(value)));
  const link = () => dom.container.querySelector<HTMLButtonElement>(".connected-folder-file-link");
  await dom.render(row());
  await dom.waitFor(() => link()?.title === path);
  await dom.render(createElement("div"));
  path = "Archive/notes.md";
  await dom.render(row());
  await dom.waitFor(() => !!link());
  await dom.act(() => link()!.click());
  assert.deepEqual(opened, [path], "a reopened reply should lead to the moved file");
});

test("an old link lookup finishing after a Chat closes cannot supply the links for the reopened Chat", async t => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const message = reply("reopened-pending", "Check notes.md for details.");
  let finish: ((links: Map<string, string>) => void) | undefined;
  let firstSignal: AbortSignal | undefined;
  let calls = 0;
  const resolve = async (_paths: string[], signal?: AbortSignal) => {
    calls++;
    if (calls === 1) firstSignal = signal;
    if (calls === 1) return new Promise<Map<string, string>>(done => { finish = done; });
    return new Map([["notes.md", "Current/notes.md"]]);
  };
  const row = () => createElement(ChatMessageRow, rowProps(message, resolve, () => {}));
  await dom.render(row());
  await dom.waitFor(() => !!finish);
  await dom.render(createElement("div"));
  assert.equal(firstSignal?.aborted, true);
  await dom.render(row());
  await dom.act(() => finish!(new Map([["notes.md", "Old/notes.md"]])));
  const link = dom.container.querySelector<HTMLButtonElement>(".connected-folder-file-link");
  assert.equal(link?.title, "Current/notes.md");
});
