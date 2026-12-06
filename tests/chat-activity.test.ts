import assert from "node:assert/strict";
import { createRequire, registerHooks } from "node:module";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { createDomHarness } from "./support/dom.js";
import { savedWorkTrailPreviews } from "../web-local/src/lib/chat-work-trail.js";
import type { RuntimePreviewEntry } from "../web-local/src/types.js";

// The strip draws its icons from the Fluent set, whose package exposes no ESM
// names to Node. These tests check the markup around the icons, so they stub
// to nothing, the same way the Settings window tests load their icons.
const iconNames = Object.keys(createRequire(import.meta.url)("@fluentui/react-icons")).filter((name) => /^[A-Za-z_$][\w$]*$/.test(name));
const icons = registerHooks({
  resolve(specifier, context, next) { return specifier === "@fluentui/react-icons" ? { url: "test:chat-activity-icons", shortCircuit: true } : next(specifier, context); },
  load(url, context, next) {
    if (url === "test:chat-activity-icons") return { format: "module", source: iconNames.map((name) => `export const ${name}=${name === "bundleIcon" ? "(filled)=>filled" : "()=>null"};`).join("\n"), shortCircuit: true };
    return next(url, context);
  },
});
const { RuntimeContextPreview, formatDuration, turnChangedFiles, connectedFolderRelativeToolPath, thoughtPreview, workStepsSummary } = await import("../web-local/src/components/chat/activity.js");
icons.deregister();

const read = (id: string, detail: string): RuntimePreviewEntry => ({ id, kind: "tool", toolName: "read", text: "Read finished", detail, phase: "complete" });
const bash = (id: string, detail: string): RuntimePreviewEntry => ({ id, kind: "tool", toolName: "bash", text: "Bash finished", detail, phase: "complete" });
const thought = (id: string, text: string, extra: Partial<RuntimePreviewEntry> = {}): RuntimePreviewEntry => ({ id, kind: "thinking", text, phase: "complete", ...extra });
const render = (props: Omit<Parameters<typeof RuntimeContextPreview>[0], "renderText">) => renderToStaticMarkup(createElement(RuntimeContextPreview, { ...props, renderText: text => text }));

test("reasoning cleanup removes orphan emphasis without damaging valid Markdown or code", () => {
  const html = render({
    running: true,
    entries: [{
      id: "thinking-1",
      kind: "thinking",
      phase: "streaming",
      text: [
        "And **pushToast exists. **Valid emphasis** stays valid.",
        "Inline `2 ** 3` and fenced code stay literal:",
        "~~~js",
        "const value = 2 ** 3;",
        "~~~",
      ].join("\n\n"),
    }],
  });

  assert.match(html, /And pushToast exists\./);
  assert.match(html, /<strong>Valid emphasis<\/strong>/);
  assert.match(html, /<code>2 \*\* 3<\/code>/);
  assert.match(html, /const value = 2 \*\* 3;/);
  assert.doesNotMatch(html, /And \*\*pushToast/);
  assert.match(html, /class="work-step-thought live"/);
});

test("steps keep the order they happened and fold into a plain summary once the reply starts", () => {
  const entries = [
    thought("t1", "Let me read the notes first."),
    read("r1", "/Users/mat/Folder/notes.md"),
    thought("t2", "Now the budget."),
    bash("b1", "rg -n total budget.csv"),
  ];
  const running = render({ entries, running: true, connectedFolderRoot: "/Users/mat/Folder" });
  const order = ["Let me read the notes first.", ">Read<", "notes.md", "Now the budget.", ">Ran<", "rg -n total budget.csv"]
    .map((needle) => running.indexOf(needle));
  assert.ok(order.every((index) => index >= 0), running);
  assert.deepEqual([...order].sort((a, b) => a - b), order);
  assert.match(running, /class="work-steps running open"/);
  assert.doesNotMatch(running, /work-steps-summary/);

  const folded = render({ entries, running: true, replyStarted: true });
  assert.match(folded, /class="work-steps settled"/);
  assert.match(folded, /class="work-steps-summary" aria-expanded="false"/);
  assert.match(folded, />Read a file, ran a command</);
  assert.match(folded, /class="work-steps-rows" inert=""/);
});

test("the summary names tool kinds in first-use order and counts what they touched", () => {
  const edit: RuntimePreviewEntry = { id: "e1", kind: "tool", toolName: "edit", text: "Edit finished", detail: "a.md", phase: "complete" };
  const other: RuntimePreviewEntry = { id: "x1", kind: "tool", toolName: "web_search", text: "Web Search finished", detail: "weather", phase: "complete" };
  const browser = (id: string, toolName: string, detail = ""): RuntimePreviewEntry => ({ id, kind: "tool", toolName, text: "finished", detail, phase: "complete" });
  assert.equal(workStepsSummary([read("r1", "docs/a.md")]), "Read a.md");
  assert.equal(workStepsSummary([bash("b1", "ls -la")]), "Ran ls -la");
  assert.equal(workStepsSummary([read("r1", "a.md"), read("r2", "b.md"), bash("b1", "ls"), bash("b2", "ls -la"), edit]), "Read 2 files, ran 2 commands, edited a file");
  // The same file read twice is one file; a search names a pattern, so it stays uncounted.
  assert.equal(workStepsSummary([read("r1", "a.md"), read("r2", "a.md"), read("r3", "b.md"), edit]), "Read 2 files, edited a file");
  const grep = (id: string, detail: string): RuntimePreviewEntry => ({ id, kind: "tool", toolName: "grep", text: "Grep finished", detail, phase: "complete" });
  assert.equal(workStepsSummary([grep("g1", "total"), grep("g2", "budget"), read("r1", "a.md")]), "Searched files, read a file");
  // A recall step reads "Recalled" for a Worker and for the AmpleFile Agent alike (one tool name).
  assert.equal(workStepsSummary([{ id: "rc1", kind: "tool", toolName: "recall", text: "Recall finished", detail: "renewal contract", phase: "complete" }, read("r1", "a.md")]), "Recalled, read a file");
  assert.equal(workStepsSummary([read("r1", "a.md"), thought("t1", "Thinking text.")]), "Read a.md");
  assert.equal(workStepsSummary([thought("t1", "Only reasoning.")]), "Thought it through");
  assert.equal(workStepsSummary([thought("t1", "", { durationMs: 2_400 }), thought("t2", "", { durationMs: 1_100 })]), "Thought for 4s");
  assert.equal(workStepsSummary([other, read("r1", "a.md")]), "Used Web Search, read a file");
  // The built-in browser's steps read as plain actions on web pages.
  assert.equal(workStepsSummary([browser("o1", "browser_open", "https://example.com/docs/")]), "Opened example.com/docs");
  assert.equal(workStepsSummary([browser("o1", "browser_open", "https://a.example"), browser("r1", "browser_read"), browser("c1", "browser_click", "e12"), browser("t1", "browser_type", "e13")]), "Opened a web page, read a web page, used the browser");
  assert.equal(workStepsSummary([browser("o1", "browser_open", "https://a.example"), browser("o2", "browser_open", "https://b.example"), browser("r1", "browser_read"), browser("r2", "browser_read")]), "Opened 2 web pages, read web pages");
  assert.equal(workStepsSummary([browser("c1", "browser_click", "e12")]), "Used the browser");
  assert.equal(workStepsSummary([browser("r1", "browser_read")]), "Read a web page");
  assert.equal(workStepsSummary([browser("s1", "browser_screenshot")]), "Looked at a web page");
  for (const name of ["browser_hover", "browser_drag", "browser_upload", "browser_downloads"]) {
    assert.equal(workStepsSummary([browser("b1", name)]), "Used the browser");
  }
  assert.equal(workStepsSummary([]), "");
});

test("hidden reasoning shows its time while running and stays as a timed thought when kept", () => {
  const live = render({ running: true, entries: [{ id: "t1", kind: "thinking", text: "", phase: "streaming", startedAt: Date.now() - 3_000 }] });
  assert.match(live, />Thinking…</);
  assert.match(live, /class="work-step-timer">3s</);
  assert.doesNotMatch(live, /Working…/);

  const kept = render({ running: true, entries: [thought("t1", "", { durationMs: 2_600 }), read("r1", "a.md")] });
  assert.match(kept, />Thought for 3s</);
  assert.match(kept, /class="work-step thinking silent"/);

  assert.equal(render({ entries: [thought("t1", "")] }), "");
  assert.match(render({ running: true, entries: [] }), /class="work-step working active"[\s\S]*?>Working…</);
  assert.equal(render({ running: true, replyStarted: true, entries: [] }), "");
});

test("opening saved steps resolves their file links and shows the finished thought's preview", async t => {
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  const calls: string[][] = [];
  await dom.render(createElement(RuntimeContextPreview, {
    entries: [
      thought("t1", "**Checking the files.** I'm matching the notes against the budget."),
      read("r1", "/Users/mat/Folder/Kitchen refresh/ideas.md"),
      read("r2", "/elsewhere/secret.txt"),
    ],
    connectedFolderRoot: "/Users/mat/Folder",
    resolveConnectedFolderPathLinks: async paths => {
      calls.push(paths);
      return new Map(paths.map(path => [path, path]));
    },
    onOpenConnectedFolderFile: () => undefined,
    renderText: text => text,
  }));
  assert.deepEqual(calls, [], "a folded trail makes no file lookups");
  await dom.act(() => dom.container.querySelector<HTMLButtonElement>(".work-steps-summary")!.click());
  assert.deepEqual(calls, [["Kitchen refresh/ideas.md"]]);
  assert.equal(dom.container.querySelector(".work-step.thinking .work-step-target")?.textContent, "Checking the files.");
  assert.equal(dom.container.querySelector("button.work-step-target.file")?.textContent, "ideas.md");
  assert.equal(dom.container.querySelector('span[title="/elsewhere/secret.txt"]')?.textContent, "secret.txt");
});

test("a command step is a closed row that can open; a step with nothing more to show is plain text", () => {
  const html = render({ running: true, entries: [bash("b1", "rg -n total budget.csv"), read("r1", "/elsewhere/a.md"), { id: "b2", kind: "tool", toolName: "bash", text: "Bash finished", detail: "", phase: "complete" }] });
  assert.match(html, /<button type="button" class="work-step-line work-step-toggle" aria-expanded="false"><span class="work-step-verb">Ran<\/span><span class="work-step-target command" title="rg -n total budget\.csv">rg -n total budget\.csv<\/span><\/button>/);
  assert.doesNotMatch(html, /work-step-command"/, "the whole command stays out of the closed row");
  assert.match(html, /<div class="work-step-line"><span class="work-step-verb">Read<\/span>/);
  assert.match(html, /<div class="work-step-line"><span class="work-step-verb">Ran<\/span><\/div>/, "a command step with no recorded command has nothing to open");
});

test("a step the turn was stopped in says Stopped, and a failed one Failed", () => {
  const html = render({ running: true, entries: [{ ...bash("b1", "sleep 600"), phase: "interrupted" }, { ...read("r1", "/elsewhere/a.md"), phase: "error" }] });
  assert.match(html, /class="work-step tool interrupted[^"]*">.*?<span class="work-step-status">Stopped<\/span>/s);
  assert.equal(workStepsSummary([{ ...bash("b1", "sleep 600"), phase: "interrupted" }]), "Stopped: Running sleep 600");
  const failedWrite = { ...read("write", "draft.md"), toolName: "write", phase: "error" } as const;
  assert.equal(workStepsSummary([failedWrite]), "Failed: Writing draft.md");
  assert.equal(workStepsSummary([read("read", "notes.md"), failedWrite, { ...bash("b1", "sleep 600"), phase: "interrupted" }]), "Read a file, 1 step failed, 1 step stopped");
  assert.match(html, /class="work-step tool error[^"]*">.*?<span class="work-step-status">Failed<\/span>/s);
});

test("tool paths become Connected Folder–relative only when they sit inside the Connected Folder", () => {
  assert.equal(connectedFolderRelativeToolPath("/Users/mat/Folder/notes/a.md", "/Users/mat/Folder"), "notes/a.md");
  assert.equal(connectedFolderRelativeToolPath("/Users/mat/Folder-2/a.md", "/Users/mat/Folder"), null);
  assert.equal(connectedFolderRelativeToolPath("/tmp/a.md", "/Users/mat/Folder"), null);
  assert.equal(connectedFolderRelativeToolPath("notes/a.md", "/Users/mat/Folder"), "notes/a.md");
  assert.equal(connectedFolderRelativeToolPath("budget variance", "/Users/mat/Folder"), null);
  assert.equal(connectedFolderRelativeToolPath("/Users/mat/Folder/a.md", undefined), null);
});

test("durations and thought previews read plainly", () => {
  assert.equal(formatDuration(400), "1s");
  assert.equal(formatDuration(2_600), "3s");
  assert.equal(formatDuration(65_000), "1m 5s");
  assert.equal(formatDuration(120_000), "2m");
  assert.equal(thoughtPreview("The user said \"anything else in there we have addressed.\" Let me double check."), "The user said \"anything else in there we have addressed.\"");
  assert.equal(thoughtPreview("```\ncode\n```\n\nAfter the code."), "After the code.");
  assert.equal(thoughtPreview("x".repeat(200)).length, 108);
});

test("saved successful-turn work trails restore thinking and tools without a spinner", () => {
  const previews = savedWorkTrailPreviews({
    id: "assistant-1",
    role: "assistant",
    content: "Done.",
    createdAt: "2026-08-31T20:00:00.000Z",
    workTrail: [
      { kind: "thinking", text: "I should inspect the file.", phase: "complete" },
      { kind: "thinking", text: "", phase: "complete", durationMs: 2_600 },
      { kind: "tool", text: "Read complete", detail: "notes.md", toolName: "read", phase: "complete" },
    ],
  });

  assert.deepEqual(previews.map(({ kind, text, phase }) => ({ kind, text, phase })), [
    { kind: "thinking", text: "I should inspect the file.", phase: "complete" },
    { kind: "thinking", text: "", phase: "complete" },
    { kind: "tool", text: "Read complete", phase: "complete" },
  ]);
  assert.equal(previews[1]?.durationMs, 2_600);
  assert.equal(previews[2]?.detail, "notes.md");
});

test("a turn's changed files are its write and edit targets inside the Connected Folder, in first-change order", () => {
  const tool = (id: string, toolName: string, detail: string, phase: RuntimePreviewEntry["phase"] = "complete"): RuntimePreviewEntry => ({ id, kind: "tool", toolName, text: `${toolName} finished`, detail, phase });
  const files = turnChangedFiles([
    read("r1", "/Users/me/Stories/Catalog.md"),
    tool("e1", "edit", "/Users/me/Stories/Catalog.md"),
    tool("w1", "write", "53 - Field Study.txt"),
    tool("e2", "edit", "53 - Field Study.txt"),
    bash("b1", "cp draft.txt Archive/draft.txt"),
    tool("e3", "edit", "/Users/me/Elsewhere/notes.md"),
    tool("w2", "write", "Broken.md", "error"),
    tool("w3", "write", "Half Written.md", "interrupted"),
    tool("e4", "edit", "/Users/me/Stories/Characters/Map.md"),
  ], "/Users/me/Stories");
  assert.deepEqual(files, [
    { path: "Catalog.md", change: "edited" },
    { path: "53 - Field Study.txt", change: "saved" },
    { path: "Characters/Map.md", change: "edited" },
  ]);
});
