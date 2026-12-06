import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import test from "node:test";
import { createElement } from "react";
import { build } from "esbuild";

import { createDomHarness } from "./support/dom.js";
import type { ChatMessage } from "../web-local/src/types.js";

// Continue on an interrupted reply. The row is memoized, so
// whether Continue is offered must reach it on its own; and Continue sends
// only its own words, never the files staged for the person's draft.

async function loadChatMessageRow(t: test.TestContext) {
  const compiled = await mkdtemp(resolve("node_modules/.chat-continue-row-test-"));
  t.after(() => rm(compiled, { recursive: true, force: true }));
  const entry = join(compiled, "entry.ts");
  const outfile = join(compiled, "component.mjs");
  await writeFile(entry, `export { ChatMessageRow } from ${JSON.stringify(resolve("web-local/src/components/chat/messages.tsx"))};\n`);
  await build({ entryPoints: [entry], outfile, bundle: true, platform: "node", format: "esm", packages: "external", jsx: "automatic",
    plugins: [{ name: "renderer-icons", setup(builder) {
      builder.onResolve({ filter: /^@fluentui\/react-icons$/ }, () => ({ path: resolve("node_modules/@fluentui/react-icons/lib/index.js") }));
    } }], logLevel: "silent" });
  return (await import(pathToFileURL(outfile).href) as typeof import("../web-local/src/components/chat/messages.js")).ChatMessageRow;
}

test("an interrupted reply's row shows Continue as soon as it is offered, and calls the current handler", async (t) => {
  const ChatMessageRow = await loadChatMessageRow(t);

  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const message: ChatMessage = {
    id: "reply-1",
    role: "assistant",
    content: "Moving the older notes.",
    createdAt: "2026-10-27T12:00:00.000Z",
    interruption: { reason: "app_interrupted", message: "AmpleFile closed before this turn finished.", retryAttempts: 0, provider: null, model: null, activities: [] },
  } as ChatMessage;
  const props = {
    message, copied: false, showLanding: false, suppressEnterAnimation: true,
    connectedFolderId: "space-0123456789abcdef", connectedFolderRoot: "/tmp/connected-folder", onCopyMessage: () => {},
  };
  const continueButton = () => [...dom.container.querySelectorAll("button")].find((button) => button.textContent === "Continue");

  await dom.render(createElement(ChatMessageRow, props));
  assert.equal(continueButton(), undefined, "not offered while something runs");

  const calls: string[] = [];
  await dom.render(createElement(ChatMessageRow, { ...props, onContinue: () => calls.push("first") }));
  assert.ok(continueButton(), "offering Continue alone re-renders the row");
  await dom.render(createElement(ChatMessageRow, { ...props, onContinue: () => calls.push("second") }));
  await dom.act(() => continueButton()!.click());
  assert.deepEqual(calls, ["second"], "the row never keeps an old handler");
});

test("Stop shows one status and preserves the actual partial reply and recorded command", async (t) => {
  const ChatMessageRow = await loadChatMessageRow(t);
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const stopped = { reason: "cancelled" as const, message: "The agent was stopped before it completed this response.", retryAttempts: 0, provider: null, model: null, activities: [] };
  const row = (message: Partial<ChatMessage>) => createElement(ChatMessageRow, {
    message: { id: "stopped-1", role: "assistant", content: "The agent was stopped before it completed a response.", createdAt: "2026-10-27T12:00:00.000Z", interruption: stopped, ...message } as ChatMessage,
    copied: false, showLanding: false, suppressEnterAnimation: true,
    connectedFolderId: "space-0123456789abcdef", connectedFolderRoot: "/tmp/connected-folder", onCopyMessage: () => {},
  });
  const status = () => dom.container.querySelector('[role="status"]')?.textContent;
  await dom.render(row({}));
  assert.equal(status(), "Response Stopped");
  assert.doesNotMatch(dom.container.textContent!, /The agent was stopped/);

  const command = "/bin/zsh -lc 'sleep 60'";
  await dom.render(row({ content: "I found two notes.", interruption: { ...stopped, partialResponse: true },
    workTrail: [{ kind: "tool", text: "Running", toolName: "bash", detail: command, phase: "interrupted" }] }));
  assert.equal(status(), "Response Stopped");
  assert.match(dom.container.textContent!, /I found two notes/);
  const button = (text: string) => [...dom.container.querySelectorAll("button")].find(el => el.textContent === text)!;
  await dom.act(() => button("Stopped sleep 60").click());
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('button[aria-label="Stopped sleep 60"]')!.click());
  assert.equal(dom.container.querySelector("pre")?.textContent, command);
});
