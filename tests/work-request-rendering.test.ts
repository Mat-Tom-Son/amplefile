import assert from "node:assert/strict";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { WorkRequestView } from "../src/shared/request-presentation.js";
import { AgentRequestDetails } from "../web-local/src/popover/AgentRequestDetails.js";
import { createDomHarness } from "./support/dom.js";
import { WorkRequest } from "../web-local/src/components/chat/WorkRequest.js";

function view(): WorkRequestView {
  return { version: 1, requestId: "request-one", taskId: "task-one", owner: { conversationId: "chat-one" }, state: "waiting", label: "Needs Your Answer", detail: null, canStop: true, canContinue: false,
    questions: [{ id: "question-one", requestId: "child-one", text: "Which currency? <script>doNotRun()</script>", from: "Supplier quotes", state: "open", canAnswer: true }], questionCount: 1,
    children: [{ requestId: "child-one", title: "Supplier quotes", state: "waiting", label: "Needs Your Answer" }], result: null };
}

test("the desktop work presentation shows the question, origin, whole-work Stop and selected deliverables", () => {
  const html = renderToStaticMarkup(React.createElement(WorkRequest, { work: view(), error: null, busy: false, act: async () => true, refresh: async () => {} }));
  assert.match(html, /Supplier quotes asks/);
  assert.match(html, /Send Answer/);
  assert.match(html, />Stop</);
  assert.doesNotMatch(html, /<script>/);
  const completed = { ...view(), state: "partial" as const, label: "Partly Finished", canStop: false, questions: [], questionCount: 0,
    result: { outcome: "partial" as const, summary: "One quote is still missing.", files: [{ connectedFolderId: "quotes", connectedFolderName: "Supplier quotes", path: "comparison.md", sizeBytes: 42 }] } };
  const result = renderToStaticMarkup(React.createElement(WorkRequest, { work: completed, error: null, busy: false, act: async () => true, refresh: async () => {} }));
  assert.match(result, /Partly Finished/); assert.match(result, /One quote is still missing/); assert.match(result, /comparison.md/); assert.match(result, /Open File/);
  assert.doesNotMatch(result, />Stop</);
  const saved = view();
  saved.questions[0] = { ...saved.questions[0], state: "recorded", answer: "Canadian dollars, including installation." };
  const recovery = renderToStaticMarkup(React.createElement(WorkRequest, { work: saved, error: null, busy: false, act: async () => true, refresh: async () => {} }));
  assert.match(recovery, /Canadian dollars, including installation/);
  assert.match(recovery, /Continue with Saved Answer/);
});

test("the checklist an agent keeps shows on the desktop", () => {
  const working = { ...view(), state: "working" as const, label: "Working", questions: [], questionCount: 0, children: [],
    checklist: [{ text: "Read the quotes", status: "done" as const }, { text: "Compare <totals>", status: "doing" as const }, { text: "Write the summary", status: "todo" as const }] };
  const html = renderToStaticMarkup(React.createElement(WorkRequest, { work: working, error: null, busy: false, act: async () => true, refresh: async () => {} }));
  assert.match(html, /aria-label="Checklist, 1 of 3 done"/);
  assert.match(html, /Read the quotes/);
  assert.match(html, /Compare &lt;totals&gt;/);
  assert.match(html, /\(in progress\)/);
});

test("a waiting question labels the answer field and delivers the chosen answer once", async t => {
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  const work = view();
  work.questions[0] = { ...work.questions[0], text: "Which currency?", options: ["US dollars", "Canadian dollars"] };
  for (const popover of [false, true]) {
    const answers: unknown[] = [];
    const workState = { work, busy: false, loaded: true, error: null, refresh: async () => {},
      act: async (action: string, body?: Record<string, unknown>) => { answers.push([action, body]); return true; } };
    await dom.render(popover ? React.createElement(AgentRequestDetails, { workState, messages: [],
      request: { taskId: work.taskId, conversationId: "chat-one", phase: "needs_you", error: null, dispositions: [], actions: [], children: [] },
    }) : React.createElement(WorkRequest, workState));
    const fields = dom.container.querySelectorAll("textarea");
    assert.equal(fields.length, 1);
    assert.equal(fields[0]!.labels?.[0]?.textContent, "Which currency?");
    const button = (name: string) => [...dom.container.querySelectorAll("button")].find(b => b.textContent === name)!;
    assert.equal(button("Send Answer").disabled, true);
    await dom.act(() => button("Canadian dollars").click());
    assert.deepEqual(answers, [["answer", { questionId: "question-one", answer: "Canadian dollars" }]]);
    assert.equal(button("Canadian dollars").disabled, true);
    assert.equal(button("Answer Sent").disabled, true);

    // A saved answer can come back without a continuation after a failed delivery.
    const recorded = { ...workState, work: { ...work, questions: [{ ...work.questions[0]!, state: "recorded" as const, answer: "Canadian dollars" }] } };
    await dom.render(popover ? React.createElement(AgentRequestDetails, { workState: recorded, messages: [], request: null })
      : React.createElement(WorkRequest, recorded));
    assert.equal(button("Continue with Saved Answer").disabled, false);
    await dom.act(() => button("Continue with Saved Answer").click());
    assert.equal(answers.length, 2);
    assert.deepEqual(answers[1], ["answer", { questionId: "question-one", answer: "Canadian dollars" }]);
  }
});

test("an interrupted reply owns its outcome while the request keeps child outcomes and saved results", async t => {
  const dom = await createDomHarness();
  t.after(dom.cleanup);
  const record = { ...view(), label: "Couldn’t Finish", detail: "The turn ended unexpectedly.", state: "failed" as const,
    canStop: false, questions: [], questionCount: 0, children: [{ requestId: "child", title: "Supplier quotes", state: "stopped" as const, label: "Stopped" }],
    result: { outcome: "failed" as const, summary: "The first quote is saved.", files: [] } };
  const reply = { id: "reply", turnId: record.taskId, role: "assistant" as const, createdAt: "", content: "Checking the totals.",
    interruption: { reason: "assistant_error" as const, message: "First turn failed.", activities: [], retryAttempts: 0, provider: null, model: null } };
  const props = { error: null, busy: false, act: async () => true, refresh: async () => {}, messages: [reply] };
  await dom.render(React.createElement(WorkRequest, { ...props, work: record }));
  assert.doesNotMatch(dom.container.textContent!, /Couldn’t Finish|turn ended unexpectedly/);
  assert.match(dom.container.textContent!, /The first quote is saved/);
  const disclosure = dom.container.querySelector("summary")!;
  assert.equal(disclosure.textContent, "Work Across Another Worker");
  await dom.act(() => disclosure.click());
  assert.ok(disclosure.parentElement?.hasAttribute("open"));
  assert.match(disclosure.parentElement!.textContent!, /Supplier quotesStopped/);
  await dom.render(React.createElement(WorkRequest, { ...props, work: { ...record, taskId: "different-turn" } }));
  assert.match(dom.container.textContent!, /Couldn’t Finish/);
  assert.match(dom.container.textContent!, /The turn ended unexpectedly/);
});
