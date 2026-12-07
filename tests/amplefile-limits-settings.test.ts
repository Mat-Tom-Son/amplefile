import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";

import {
  ampleFileRequestLimitMessage,
  type AmpleFileRequestLimitName,
} from "../src/local/requests/request-records.js";
import {
  ampleFileBackgroundJobLimits,
  ampleFileRequestLimits,
  ampleFileAutomationDeclarationBounds,
  ampleFileAutomationMaxConcurrentRuns,
} from "../src/shared/amplefile-limits.js";
import { AmpleFileLimitsPane } from "../web-local/src/components/modals/AmpleFileLimitsPane.js";
import { createDomHarness } from "./support/dom.js";

/**
 * Settings → Automations → Limits (docs/act-ledger.md).
 * Bounds are defaults, not gates, and they are visible in Settings. Every
 * request and job refusal names "Settings → Automations → Limits", so this suite pins
 * that the section exists, that it is read-only, and that the numbers it shows
 * are the frozen constants the host enforces rather than retyped copies.
 */

/** The pane's own rendering: KB below one MB, MB from there. */
function sizeText(bytes: number): string {
  const kibibytes = bytes / 1024;
  const value = kibibytes >= 1024 ? kibibytes / 1024 : kibibytes;
  return `${Number.isInteger(value) ? value : value.toFixed(1)} ${kibibytes >= 1024 ? "MB" : "KB"}`;
}

test("the Limits pane shows the request, job, Extension, and automation numbers a refusal can name", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  await dom.render(createElement(AmpleFileLimitsPane));
  const text = dom.container.textContent ?? "";

  assert.doesNotMatch(text, /How long one request stays open|Steps in one automation|Follow-up turns after work settles|Worker turns running together/);
  // No app limits: Worker requests, short answers, and named automations from apps.
  assert.doesNotMatch(text, /Worker Requests|Short answer|per app|App Automations|returned to the app/);
  assert.ok(text.includes(`Automation runs at once${ampleFileAutomationMaxConcurrentRuns}`), "the raised run-slot default is shown");
  assert.ok(text.includes(`Message a step sends${sizeText(ampleFileAutomationDeclarationBounds.maxChatMessageBytes)}`), "the step message bound is shown");

  // The request bounds every collaboration refusal names (docs/collaboration-contract.md).
  assert.ok(text.includes("Model spending for one requestNo limit"), "no spending cap is shipped");
  assert.ok(text.includes(`A result summary${sizeText(ampleFileRequestLimits.maxResultSummaryBytes)}`), "the summary bound is shown");
  assert.ok(text.includes(`Result Details${sizeText(ampleFileRequestLimits.maxResultDataBytes)}`), "the data bound is shown");
  // Background jobs (docs/background-jobs.md): the running bound a refused start names.
  assert.ok(text.includes(`Background jobs running on this computer${ampleFileBackgroundJobLimits.runningMachineWide}`));
  assert.ok(text.includes("How long a job runsNo limit unless the job sets one"));
  assert.ok(text.includes("Output kept for one job1 GB, the newest part"));
  assert.doesNotMatch(text, /Extension question/);
});

/**
 * Current request transport bounds and the optional spending cap point at
 * Settings → Automations → Limits. Historical quota names remain readable in
 * durable records but must not reappear as current limits in this pane.
 */
test("current request transport bounds and the optional budget have rows in Limits", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  await dom.render(createElement(AmpleFileLimitsPane));
  const text = dom.container.textContent ?? "";

  const limits = ampleFileRequestLimits;
  const rows: Partial<Record<AmpleFileRequestLimitName, string>> = {
    providerBudget: "Model spending for one requestNo limit",
    questionText: `A question a Worker or the AmpleFile Agent asks${sizeText(limits.maxQuestionTextBytes)}`,
    answerText: `An answer you give${sizeText(limits.maxAnswerTextBytes)}`,
    resultSummary: `A result summary${sizeText(limits.maxResultSummaryBytes)}`,
    resultData: `Result Details${sizeText(limits.maxResultDataBytes)}`,
  };

  for (const [name, row] of Object.entries(rows) as Array<[AmpleFileRequestLimitName, string]>) {
    assert.match(
      ampleFileRequestLimitMessage(name, 1),
      /Settings → Automations → Limits shows this number\.$/,
      `the ${name} refusal points at the Limits pane`,
    );
    assert.ok(text.includes(row), `the ${name} bound has a row reading "${row}"`);
  }
});

test("the Limits pane links to Recently deleted rather than setting retention itself", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  let opened = 0;
  await dom.render(createElement(AmpleFileLimitsPane, { onOpenRecentlyDeleted: () => { opened += 1; } }));
  const link = [...dom.container.querySelectorAll<HTMLButtonElement>("button")]
    .find((button) => button.textContent?.trim() === "Open Recently Deleted");
  assert.ok(link, "the pane offers a way into Recently deleted");
  await dom.act(() => { link?.click(); });
  assert.equal(opened, 1);
});

test("Limits starts folded under a heading that opens to named groups of label and value rows", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  await dom.render(createElement(AmpleFileLimitsPane, { fixtureMode: true }));
  const toggle = dom.container.querySelector<HTMLButtonElement>("h3 > button[aria-expanded]")!;
  assert.equal(toggle.textContent, "Limits");
  assert.equal(toggle.getAttribute("aria-expanded"), "false");
  const body = document.getElementById(toggle.getAttribute("aria-controls")!)!;
  assert.ok(body.hasAttribute("inert"), "a folded Limits is out of reach");
  await dom.act(() => toggle.click());
  assert.equal(toggle.getAttribute("aria-expanded"), "true");
  assert.equal(body.hasAttribute("inert"), false);
  const groups = [...body.querySelectorAll<HTMLElement>('[role="group"]')];
  assert.deepEqual(groups.map((group) => group.querySelector("h4")!.textContent), ["Requests", "Continuations", "Background Jobs", "Automations", "Recently Deleted"]);
  for (const group of groups) assert.equal(group.getAttribute("aria-labelledby"), group.querySelector("h4")!.id);
  // Every limit is one label and one value.
  for (const row of body.querySelectorAll("dl > div")) assert.deepEqual([...row.children].map((cell) => cell.tagName), ["DT", "DD"]);
  const continuations = groups[1]!.querySelector<HTMLInputElement>('input[role="switch"]')!;
  assert.equal(continuations.closest("label")!.textContent, "Continue requests when handed-out work or background jobs finish");
});
