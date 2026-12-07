import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";

import { TurnCheckpointWriter, type TurnCheckpointWriterPorts } from "../src/local/agent/turn-checkpoint-writer.js";

function fixture(t: TestContext, overrides: Partial<TurnCheckpointWriterPorts> = {}) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const active = new Map([["chat", "task-1"]]);
  const text = new Map([["chat", "first"]]);
  const writes: Array<{ taskId: string; text: string }> = [];
  const failures: Array<{ error: unknown; operation: "checkpoint" | "flush" }> = [];
  const writer = new TurnCheckpointWriter({
    activeTask: (key) => active.get(key),
    activeTasks: () => active,
    currentText: (key) => text.get(key) ?? "",
    writeCheckpoint: async (taskId, value) => { writes.push({ taskId, text: value }); },
    reportFailure: (error, operation) => { failures.push({ error, operation }); },
    ...overrides,
  });
  t.after(() => writer.close());
  return { writer, active, text, writes, failures };
}

test("stream checkpoints batch for 500ms and read the latest text without startup replay", async (t) => {
  const { writer, text, writes } = fixture(t);
  t.mock.timers.tick(5_000);
  assert.deepEqual(writes, [], "an active task alone never schedules work");
  writer.schedule("inactive");
  writer.schedule("chat");
  t.mock.timers.tick(250);
  text.set("chat", "latest streamed text");
  writer.schedule("chat");
  t.mock.timers.tick(249);
  assert.deepEqual(writes, []);
  t.mock.timers.tick(1);
  assert.deepEqual(writes, [{ taskId: "task-1", text: "latest streamed text" }]);
  t.mock.timers.tick(5_000);
  assert.equal(writes.length, 1, "a checkpoint never starts an unattended cadence");
});

test("a stale timer cannot checkpoint the replacement task in the same Chat", async (t) => {
  const { writer, active, text, writes } = fixture(t);
  writer.schedule("chat");
  active.set("chat", "task-2");
  text.set("chat", "replacement text");
  t.mock.timers.tick(500);
  assert.deepEqual(writes, []);
  writer.schedule("chat");
  t.mock.timers.tick(500);
  assert.deepEqual(writes, [{ taskId: "task-2", text: "replacement text" }]);
});

test("settlement and cancellation flush the current task and clear its pending timer", async (t) => {
  const { writer, active, text, writes } = fixture(t);
  writer.schedule("chat");
  text.set("chat", "partial response before stop");
  await writer.flush("chat", "task-1");
  active.delete("chat");
  t.mock.timers.tick(1_000);
  await writer.flush("chat", "task-1");
  assert.deepEqual(writes, [{ taskId: "task-1", text: "partial response before stop" }]);
});

test("shutdown clears orphan timers, flushes active streams once, and prevents rescheduling", async (t) => {
  const { writer, active, text, writes } = fixture(t);
  writer.schedule("chat");
  active.set("orphan", "task-orphan");
  writer.schedule("orphan");
  active.delete("orphan");
  active.set("unscheduled", "task-unscheduled");
  text.set("unscheduled", "last unscheduled text");
  const closing = writer.close();
  assert.equal(writer.close(), closing);
  await closing;
  assert.deepEqual(writes, [
    { taskId: "task-1", text: "first" },
    { taskId: "task-unscheduled", text: "last unscheduled text" },
  ]);
  active.set("orphan", "task-new");
  writer.schedule("orphan");
  t.mock.timers.tick(10_000);
  assert.equal(writes.length, 2);
});
