import assert from "node:assert/strict";
import test from "node:test";
import { QueuedMessageSync, type ChatQueueState } from "../web-local/src/lib/queued-message-sync.js";

test("successive edits use the revisions of the drafts they saw, including an edit awaiting acknowledgement", async () => {
  const queue = new QueuedMessageSync();
  queue.observe({ revision: 7, queued: { content: "Draft" } });
  let acknowledge!: (state: ChatQueueState) => void;
  const first = queue.edit("Draft and notes", revision => {
    assert.equal(revision, 7);
    return new Promise(resolve => { acknowledge = resolve; });
  });
  const cancel = queue.edit(null, async revision => {
    assert.equal(revision, 8);
    return { revision: 9, queued: { content: "Draft and notes" } };
  });
  queue.observe({ revision: 10, queued: { content: "Another window’s draft", held: true } });
  acknowledge({ revision: 8, queued: { content: "Draft and notes" } });
  await first;
  assert.equal((await cancel).queued?.content, "Draft and notes");
  assert.equal(queue.content, "Another window’s draft");
  assert.equal(queue.held, true);
});

test("a refused edit cannot cancel the other window’s message or send a replacement", async () => {
  const queue = new QueuedMessageSync();
  let reject!: (error: Error) => void;
  const refused = queue.edit("My draft", () => new Promise((_resolve, no) => { reject = no; }));
  const cancel = queue.edit(null, async () => assert.fail("must not cancel a different draft"));
  queue.observe({ revision: 1, queued: { content: "Their draft" } });
  reject(new Error("Review the current draft"));
  await Promise.all([assert.rejects(refused, /Review/), assert.rejects(cancel, /Review/)]);
  assert.equal(queue.content, "Their draft");
  queue.observe({ revision: 0, queued: null }, true);
  assert.equal(queue.content, null, "reconnecting to a new host also replaces the queue");
});
