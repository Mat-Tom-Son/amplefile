import assert from "node:assert/strict";
import test from "node:test";
import { createRequire, registerHooks } from "node:module";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createDomHarness } from "./support/dom.js";
import { assistantTurnView } from "../web-local/src/lib/chat-work-trail.js";
import type { AssistantPresentation } from "../src/shared/chat-presentation.js";
import type { ChatMessage, RuntimePreviewEntry } from "../web-local/src/types.js";

const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
const hook = registerHooks({
  resolve(specifier, context, next) { return specifier === "@fluentui/react-icons" ? { url: "test:presentation-icons", shortCircuit: true } : next(specifier, context); },
  load(url, context, next) { return url === "test:presentation-icons" ? { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true } : next(url, context); },
});
const { ChatMessageRow, MarkdownMessage } = await import("../web-local/src/components/chat/messages.js");
const { RuntimeContextPreview } = await import("../web-local/src/components/chat/activity.js");
hook.deregister();

function text(...parts: Array<["progress" | "final" | "command", number, string]>) {
  let offset = 0;
  const presentation: AssistantPresentation = { version: 1, truncated: false, segments: parts.map(([kind, order, value]) => {
    const segment = { kind, order, start: offset, end: offset + value.length }; offset = segment.end + 2; return segment;
  }) };
  return { content: parts.map((part) => part[2]).join("\n\n"), presentation };
}
const tool: RuntimePreviewEntry = { id: "tool:edit", kind: "tool", toolName: "edit", text: "Edited", detail: "notes.txt", phase: "complete", order: 2,
  edit: { path: "notes.txt", diff: "-<script>old()</script>\n+New text", firstChangedLine: 4, truncated: true } };

test("Chat Copy keeps the full Markdown and safe rich formatting on the native clipboard route", async (t) => {
  const dom = await createDomHarness(); t.after(dom.cleanup);
  const copies: Array<{ text: string; html?: string }> = [];
  window.ampleFileDesktop = { clipboard: { write: async (content) => { copies.push(content); } } } as NonNullable<Window["ampleFileDesktop"]>;
  const input = "Checking the notes.\n\n## Final answer\n\n**Ready** <script>bad()</script> 🌍";
  await dom.render(createElement(ChatMessageRow, { message: { id: "a", role: "assistant", content: input, createdAt: "2026-12-06T09:59:00Z" } }));
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('button[aria-label="Copy Message"]')!.click());
  assert.ok(dom.container.querySelector('button[aria-label="Copied Message"]'));
  assert.equal(copies.length, 1);
  assert.equal(copies[0]!.text, input);
  assert.match(copies[0]!.html!, /<h2>Final answer<\/h2>/);
  assert.match(copies[0]!.html!, /<strong>Ready<\/strong>/);
  assert.match(copies[0]!.html!, /&lt;script&gt;/);
  assert.doesNotMatch(copies[0]!.html!, /<script>/);
});

test("new presentation interleaves progress and tool evidence, keeping the full reply authoritative", () => {
  const input = text(["progress", 1, "Checking the notes."], ["progress", 3, "Checking the edit."], ["final", 5, "The notes are ready."]);
  const view = assistantTurnView(input.content, input.presentation, [tool, { id: "thinking:1", kind: "thinking", text: "", phase: "complete", durationMs: 2500, order: 0 }]);
  assert.deepEqual(view.steps.map((entry) => entry.order), [0, 1, 2, 3]);
  assert.equal(view.answer, "The notes are ready."); assert.equal(view.hasFinal, true);
  assert.equal(view.steps[2]?.edit?.diff, tool.edit?.diff);
  assert.equal(input.content, "Checking the notes.\n\nChecking the edit.\n\nThe notes are ready.");
});

test("legacy, incomplete and inconsistent metadata never hides or invents historical text", () => {
  const input = text(["progress", 1, "Progress."], ["final", 3, "Final."]);
  const legacy = { ...input.presentation, segments: input.presentation.segments.map(({ order: _order, ...segment }) => segment) };
  for (const metadata of [undefined, legacy, { ...input.presentation, truncated: true }, { ...input.presentation, segments: [{ ...input.presentation.segments[0]!, end: 999 }] }]) {
    const view = assistantTurnView(input.content, metadata, [tool]);
    assert.equal(view.answer, input.content); assert.equal(view.segmented, false); assert.deepEqual(view.steps, [tool]);
  }
  const duplicate = assistantTurnView(input.content, input.presentation, [{ ...tool, order: 1 }]);
  assert.equal(duplicate.answer, input.content);
});

test("raw progress stays open until canonical final classification; stopped progress is still accessible", () => {
  const initial = assistantTurnView("Checking", undefined, [], { canonicalText: "", pendingOrder: 1 });
  assert.equal(initial.hasFinal, false); assert.equal(initial.answer, ""); assert.equal(initial.steps[0]?.text, "Checking");
  const input = text(["progress", 1, "Checking."]);
  const continued = assistantTurnView(input.content + "\n\nNext step", input.presentation, [tool], { canonicalText: input.content, pendingOrder: 3 });
  assert.deepEqual(continued.steps.map((entry) => entry.order), [1, 2, 3]); assert.equal(continued.hasFinal, false);
  const html = renderToStaticMarkup(createElement(RuntimeContextPreview, { renderText: text => text, entries: continued.steps, running: true, replyStarted: continued.hasFinal }));
  assert.match(html, /work-steps running open/); assert.doesNotMatch(html, /work-steps-summary/);
  const stopped = assistantTurnView(input.content, input.presentation, [tool]);
  assert.equal(stopped.steps[0]?.text, "Checking."); assert.equal(stopped.hasFinal, false);
  const whitespace = assistantTurnView("  Checking.\n\nNext", input.presentation, [tool], { canonicalText: input.content, pendingOrder: 3 });
  assert.equal(whitespace.answer, "  Checking.\n\nNext"); assert.equal(whitespace.segmented, false, "mismatched canonical whitespace never hides pending text");
});

test("saved rows expose captured edit text safely, and Copy retains progress plus the final reply", async (t) => {
  const dom = await createDomHarness(); t.after(dom.cleanup);
  const input = text(["progress", 1, "Checking [the source](source.txt)."], ["final", 3, "The notes are ready."]);
  const message: ChatMessage = { id: "reply", role: "assistant", createdAt: "2026-09-27T12:00:00Z", content: input.content,
    assistantPresentation: input.presentation, workTrail: [{ ...tool, kind: "tool" }] };
  const copies: string[] = [];
  window.ampleFileDesktop = { clipboard: { write: async ({ text }) => { copies.push(text); } } } as NonNullable<Window["ampleFileDesktop"]>;
  const opened: string[] = [];
  const lookedUp: string[] = [];
  await dom.render(createElement(ChatMessageRow, { message, showLanding: true, suppressEnterAnimation: true,
    connectedFolderId: "folder", connectedFolderRoot: "/folder",
    onOpenConnectedFolderFile: (path) => { opened.push(path); }, resolveConnectedFolderPathLinks: async paths => {
      lookedUp.push(...paths);
      return new Map(paths.map(path => [path, path]));
    } }));
  assert.equal(dom.container.querySelector(".message-surface > .message-body")?.textContent, "The notes are ready.");
  const summary = dom.container.querySelector<HTMLButtonElement>(".work-steps-summary")!;
  assert.equal(dom.container.querySelector(".work-step-progress"), null, "opening a Chat only mounts the folded summary");
  assert.equal(lookedUp.filter(path => path === "source.txt").length, 0, "the folded progress note waits to resolve its link");
  await dom.act(() => summary.click()); assert.equal(summary.getAttribute("aria-expanded"), "true");
  const details = dom.container.querySelector<HTMLDetailsElement>(".work-step-edit")!;
  await dom.act(() => details.querySelector("summary")!.click());
  await dom.waitFor(() => Boolean(details.querySelector("pre")));
  await dom.act(() => summary.click());
  await dom.act(() => summary.click());
  assert.ok(dom.container.querySelector<HTMLDetailsElement>(".work-step-edit")?.open, "folding and reopening keeps the edit open");
  assert.ok(details.querySelector("summary")?.textContent?.includes("Line 4"));
  assert.match(details.textContent!, /preview is incomplete/);
  assert.match(details.querySelector("pre")!.textContent!, /<script>old\(\)<\/script>/);
  assert.equal(dom.container.querySelector("script"), null);
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>(".work-step-progress .connected-folder-file-link")!.click());
  assert.deepEqual(opened, ["source.txt"], "progress keeps ordinary Connected Folder file links");
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>('[aria-label="Copy Message"]')!.click());
  assert.deepEqual(copies, [input.content]);
});

test("both Chats open a saved command directly from its readable label", async t => {
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  const recorded = `/bin/zsh -lc "bash -c ' set -e [[ -f notes.txt ]] && cat notes.tx`;
  const message: ChatMessage = { id: "answer", role: "assistant", content: "Done.", createdAt: "2026-09-27T12:00:00Z",
    workTrail: [{ kind: "tool", toolName: "bash", text: "Bash finished", phase: "complete", detail: recorded }] };
  for (const connectedFolderId of ["notes", undefined]) {
    await dom.render(createElement(ChatMessageRow, { key: connectedFolderId ?? "agent", message, connectedFolderId }));
    const labels = [...dom.container.querySelectorAll("button")].filter(button => button.getAttribute("aria-label") === "Ran [[ -f notes.txt ]] && cat notes.tx");
    assert.equal(labels.length, 1, dom.container.innerHTML);
    assert.doesNotMatch(dom.container.textContent!, /zsh/);
    await dom.act(() => labels[0]!.click());
    assert.equal(dom.container.querySelector("pre")?.textContent, recorded);
  }
});

test("a command step opens to its recorded command, which is not offered to copy, and an opened thought drops its preview", async (t) => {
  const dom = await createDomHarness(); t.after(dom.cleanup);
  const command = "python3 -c \"import openpyxl; print(sum(c.value or 0 for c in openpyxl.load_workbook('budget.xlsx').active['C'][1:]))\"";
  await dom.render(createElement(RuntimeContextPreview, { renderText: text => text, running: true, entries: [
    { id: "t1", kind: "thinking", text: "Checking the budget. The cabinetry line is the whole difference.", phase: "complete" },
    { id: "b1", kind: "tool", toolName: "bash", text: "Bash finished", detail: command, phase: "complete" },
  ] }));
  const [thought, ran] = [...dom.container.querySelectorAll<HTMLButtonElement>(".work-step-toggle")];
  assert.equal(thought!.textContent, "ThoughtChecking the budget.");
  assert.equal(ran!.querySelector(".work-step-target.command")!.textContent, command, "the closed row keeps the command on its one line");
  assert.equal(dom.container.querySelector(".work-step-command"), null);

  await dom.act(() => thought!.click());
  assert.equal(thought!.getAttribute("aria-expanded"), "true");
  assert.equal(thought!.textContent, "Thought", "the preview does not repeat beside the open thought");
  assert.match(dom.container.querySelector(".work-step-thought")!.textContent!, /The cabinetry line is the whole difference\./);

  await dom.act(() => ran!.click());
  assert.equal(ran!.getAttribute("aria-expanded"), "true");
  assert.equal(ran!.textContent, "Ran");
  assert.equal(dom.container.querySelector(".work-step-command pre")!.textContent, command);
  assert.equal(dom.container.querySelector(".work-step-command-bar")!.textContent, "Recorded Command");
  // A step keeps a shortened, one-line record, so the row never offers it as something to paste and run.
  assert.equal(dom.container.querySelector(".work-step-command button"), null);

  await dom.act(() => ran!.click());
  assert.equal(dom.container.querySelector(".work-step-command"), null);
  assert.equal(ran!.querySelector(".work-step-target.command")!.textContent, command);
});

test("a failed turn displays the host's reason and offers Continue only on a resumable reply", async t => {
  const dom = await createDomHarness(); t.after(dom.cleanup);
  const message: ChatMessage = { id: "a", role: "assistant", createdAt: "2026-10-11T12:00:00Z", content: "Partial.",
    interruption: { reason: "assistant_error", message: "Unable to read the file.", retryAttempts: 0, provider: null, model: null, activities: [] } };
  const row = (onContinue?: () => void) => createElement(ChatMessageRow, { message, connectedFolderId: "folder", onContinue });
  await dom.render(row());
  assert.match(dom.container.textContent!, /Unable to read the file/);
  const button = () => [...dom.container.querySelectorAll("button")].find(el => el.textContent === "Continue");
  assert.equal(button(), undefined);
  let continued = false;
  await dom.render(row(() => { continued = true; }));
  await dom.act(() => button()!.click());
  assert.equal(continued, true);
});

test("a table sits in its sideways scroller, which marks a side only while columns are out of view", async (t) => {
  const dom = await createDomHarness(); t.after(dom.cleanup);
  await dom.render(createElement(MarkdownMessage, { content: "| Option | Best for |\n| --- | --- |\n| Fixed-price quote | Cost certainty |" }));
  const scroller = dom.container.querySelector<HTMLElement>(".message-table-scroll")!;
  assert.equal(scroller.firstElementChild?.tagName, "TABLE");
  assert.equal(scroller.hasAttribute("data-more"), false, "a table that fits has no faded edge");

  // jsdom lays nothing out, so the scroller's measurements are supplied.
  const measure = (scrollLeft: number) => {
    for (const [key, value] of Object.entries({ scrollLeft, clientWidth: 250, scrollWidth: 426 })) Object.defineProperty(scroller, key, { value, configurable: true });
  };
  measure(0);
  await dom.act(() => { scroller.dispatchEvent(new window.Event("scroll")); });
  assert.equal(scroller.getAttribute("data-more"), "end");
  measure(60);
  await dom.act(() => { scroller.dispatchEvent(new window.Event("scroll")); });
  assert.equal(scroller.getAttribute("data-more"), "both");
  measure(176);
  await dom.act(() => { scroller.dispatchEvent(new window.Event("scroll")); });
  assert.equal(scroller.getAttribute("data-more"), "start");
});

test("a Markdown hard line break is one line, not a break plus a blank line", () => {
  // Chat paragraphs keep newlines visible, so the newline that follows each
  // `<br>` must not draw a second, empty line under every quoted line.
  const html = renderToStaticMarkup(createElement(MarkdownMessage, { content: "> “Peter.”  \n> “Where ARE you?”  \n> “Here.”\n\nAfter.\nSoft break." }));
  assert.match(html, /<blockquote>\s*<p>“Peter\.”<br\/>“Where ARE you\?”<br\/>“Here\.”<\/p>\s*<\/blockquote>/);
  assert.match(html, /<p>After\.\nSoft break\.<\/p>/, "a soft break keeps its newline");
});

test("progress without a final reply stays visible, with one disclosure per recorded command in both Chats", async t => {
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  const input = text(["progress", 1, "I found the notes."]);
  const recorded = `/bin/zsh -lc "bash -c ' set -e [[ -f notes.txt && "'! -L notes.txt`;
  for (const connectedFolderId of ["notes", undefined]) {
    const saved = (workTrail: ChatMessage["workTrail"]) => dom.render(createElement(ChatMessageRow, {
      key: connectedFolderId ?? "agent", connectedFolderId, message: { id: "reply", createdAt: "2026-09-27T12:00:00Z",
        role: "assistant", content: input.content, assistantPresentation: input.presentation, workTrail },
    }));
    await saved([]);
    assert.equal(dom.container.textContent!.split(input.content).length - 1, 1);
    for (const [phase, label] of [["interrupted", "Stopped a shell script"], ["error", "Failed to run a shell script"],
      ["complete", "Ran a shell script"], ["running", "Running a shell script"]] as const) {
      await saved([{ kind: "tool", toolName: "bash", text: "Bash", phase, order: 2, detail: recorded }]);
      const buttons = [...dom.container.querySelectorAll<HTMLButtonElement>('button[aria-expanded]')];
      assert.equal(buttons.length, 1, dom.container.textContent!);
      assert.equal(buttons[0]!.getAttribute("aria-label"), label);
      assert.doesNotMatch(dom.container.textContent!, /zsh/);
      await dom.act(() => buttons[0]!.click());
      assert.equal(dom.container.querySelector("pre")?.textContent, recorded);
      await dom.act(() => buttons[0]!.click());
    }
    await dom.render(createElement(ChatMessageRow, { connectedFolderId, message: {
      id: "finished", role: "assistant", createdAt: "2026-09-27T12:01:00Z", content: "Done.",
      workTrail: Array.from({ length: 7 }, (_, index) => ({
        kind: "tool", toolName: "bash", text: "Bash finished", phase: "complete", detail: `echo ${index}`,
      })),
    } }));
    const group = [...dom.container.querySelectorAll("button")].find(b => b.textContent === "Ran 7 commands")!;
    assert.equal(group.getAttribute("aria-expanded"), "false");
    await dom.act(() => group.click());
    assert.deepEqual([...dom.container.querySelectorAll('button[aria-label^="Ran echo"]')].map(b => b.getAttribute("aria-label")),
      ["Ran echo 0", "Ran echo 1", "Ran echo 2", "Ran echo 3", "Ran echo 4", "Ran echo 5", "Ran echo 6"]);
  }
});
