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
    message, showLanding: false, suppressEnterAnimation: true,
    connectedFolderId: "space-0123456789abcdef", connectedFolderRoot: "/tmp/connected-folder",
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
    showLanding: false, suppressEnterAnimation: true,
    connectedFolderId: "space-0123456789abcdef", connectedFolderRoot: "/tmp/connected-folder",
  });
  const stoppedCount = () => dom.container.textContent?.split("Response Stopped").length! - 1;
  await dom.render(row({}));
  assert.equal(stoppedCount(), 1);
  assert.doesNotMatch(dom.container.textContent!, /The agent was stopped/);

  const command = "/bin/zsh -lc 'sleep 60'";
  await dom.render(row({ content: "I found two notes.", interruption: { ...stopped, partialResponse: true },
    workTrail: [{ kind: "tool", text: "Running", toolName: "bash", detail: command, phase: "interrupted" }] }));
  assert.equal(stoppedCount(), 1);
  assert.match(dom.container.textContent!, /I found two notes/);
  assert.equal(dom.container.querySelectorAll('[aria-label="Stopped sleep 60"]').length, 1);
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('button[aria-label="Stopped sleep 60"]')!.click());
  assert.equal(dom.container.querySelector("pre")?.textContent, command);
});

test("setup, sign-in and missing-model replies each offer the action for their cause", async t => {
  const ChatMessageRow = await loadChatMessageRow(t);
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  for (const [reason, detail, heading, action] of [
    ["setup_error", "The AmpleFile Engine could not start.", "The Engine Couldn’t Start", "Try Again"],
    ["provider_error", "Authentication failed (HTTP 401).", "Sign In Needed", "Open AI Providers"],
    ["provider_error", "This model does not exist.", "Model Unavailable", "Open AI Models"],
  ] as const) {
    let chosen = "";
    await dom.render(createElement(ChatMessageRow, {
      message: { id: "reply", role: "assistant", createdAt: "2026-10-27T12:00:00Z", content: detail,
        interruption: { reason, message: detail, activities: [], retryAttempts: 0, provider: null, model: null } },
      onContinue: () => { chosen = "Try Again"; }, onOpenProviders: () => { chosen = "Open AI Providers"; },
      onOpenModels: () => { chosen = "Open AI Models"; },
    }));
    assert.equal(dom.container.querySelector("h3")?.textContent, heading);
    assert.ok(!dom.container.textContent!.includes(detail));
    const button = [...dom.container.querySelectorAll("button")].find(b => b.textContent === action);
    assert.ok(button);
    await dom.act(() => button.click());
    assert.equal(chosen, action);
  }
});
