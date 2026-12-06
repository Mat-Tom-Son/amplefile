import assert from "node:assert/strict";
import test from "node:test";
import { createDomHarness } from "./support/dom.js";

test("a draft goes to this window's agent panel when it answers, otherwise to the menu-bar popover", async (t) => {
  const dom = await createDomHarness();
  t.after(() => dom.cleanup());
  const { openAmpleFileAgentDraft, ampleFileAgentDraftEvent } = await import("../web-local/src/lib/agent-draft.js");
  const popover: string[] = [];
  Object.assign(window, { ampleFileDesktop: { agent: { openAmpleFileAgentDraft: async (text: string) => { popover.push(text); return true; } } } });

  await openAmpleFileAgentDraft("Set up a Check");
  assert.deepEqual(popover, ["Set up a Check"], "without a panel the popover takes it");

  const panel: string[] = [];
  const take = (event: Event) => { event.preventDefault(); panel.push((event as CustomEvent<{ text: string }>).detail.text); };
  window.addEventListener(ampleFileAgentDraftEvent, take);
  await openAmpleFileAgentDraft("Review this automation");
  assert.deepEqual(panel, ["Review this automation"]);
  assert.deepEqual(popover, ["Set up a Check"], "the popover is not opened when the panel answered");
});

