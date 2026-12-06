import assert from "node:assert/strict";
import test from "node:test";

import { EngineTurn } from "../src/local/engine/engine-turn.js";

const at = (seconds: number) => new Date(Date.UTC(2026, 0, 1, 0, 0, seconds)).toISOString();

test("reply text arrives as what is new, and the whole reply closes the turn as the answer", () => {
  const turn = new EngineTurn("/folder");
  assert.deepEqual(turn.apply({ id: "m1", type: "assistant_message", text: "Hello", streaming: true }), [{ type: "assistant_delta", text: "Hello", order: 0 }]);
  assert.deepEqual(turn.apply({ id: "m1", type: "assistant_message", text: "Hello there", streaming: true }), [{ type: "assistant_delta", text: " there", order: 0 }]);
  assert.deepEqual(turn.apply({ id: "m1", type: "assistant_message", text: "Hello there", streaming: false }).map(event => event.type), ["assistant_message"]);
  assert.deepEqual(turn.finish(), {
    type: "assistant_message", text: "Hello there",
    assistantPresentation: { version: 1, truncated: false, segments: [{ start: 0, end: 11, kind: "final", order: 0 }] },
  });
});

test("a note before the work and the answer after it are two pieces of one reply, in the order they happened", () => {
  const turn = new EngineTurn("/folder");
  turn.apply({ id: "m1", type: "assistant_message", text: "Looking.", streaming: false });
  turn.apply({ id: "c1", type: "command_execution", input: "ls", status: "completed", startedAt: at(0), completedAt: at(2) });
  const [delta] = turn.apply({ id: "m2", type: "assistant_message", text: "Two files.", streaming: true });
  assert.equal(delta?.text, "\n\nTwo files.", "a later piece starts on its own paragraph");
  turn.apply({ id: "m2", type: "assistant_message", text: "Two files.", streaming: false });

  assert.equal(turn.text(), "Looking.\n\nTwo files.");
  assert.deepEqual(turn.presentation(true)?.segments, [
    { start: 0, end: 8, kind: "progress", order: 0 },
    { start: 10, end: 20, kind: "final", order: 2 },
  ]);
  assert.deepEqual(turn.workTrail(), [{ kind: "tool", text: "Bash finished", toolName: "bash", order: 1, phase: "complete", detail: "ls", durationMs: 2000 }]);
});

test("a thought opens, grows and closes as one row", () => {
  const turn = new EngineTurn("/folder");
  const events = [
    ...turn.apply({ id: "r1", type: "reasoning", text: "Hm", streaming: true, startedAt: at(0) }),
    ...turn.apply({ id: "r1", type: "reasoning", text: "Hm, yes", streaming: true, startedAt: at(0) }),
    ...turn.apply({ id: "r1", type: "reasoning", text: "Hm, yes", streaming: false, status: "completed", startedAt: at(0), completedAt: at(3) }),
  ];
  assert.deepEqual(events.map(event => [event.thinkingPhase, event.text, event.workTrailId]), [
    ["start", undefined, "thinking:1"], ["delta", "Hm", "thinking:1"], ["delta", ", yes", "thinking:1"], ["end", undefined, "thinking:1"],
  ]);
  assert.equal(events.at(-1)?.durationMs, 3000);
});

test("a changed file is an edit with its diff and a path inside the folder, and is reported as written once", () => {
  const turn = new EngineTurn("/folder");
  const [event] = turn.apply({ id: "f1", type: "file_change", status: "completed", changes: [{ path: "/folder/notes.txt", operation: "update" }], diffStr: "--- a/notes.txt\n+++ b/notes.txt\n-red\n+blue" });
  assert.equal(event?.toolName, "edit");
  assert.equal(event?.detail, "notes.txt");
  assert.deepEqual(event?.edit, { path: "notes.txt", diff: "-red\n+blue", truncated: false });
  assert.deepEqual(turn.takeWrittenFiles(), ["/folder/notes.txt"]);
  assert.deepEqual(turn.takeWrittenFiles(), []);
});

test("AmpleFile's tools keep their own names whatever a harness calls them, and a harness's file tools use the Chat's words", () => {
  const turn = new EngineTurn("/folder");
  const name = (toolName: string) => turn.apply({ id: toolName, type: "dynamic_tool", toolName, status: "completed", input: {} })[0];
  assert.equal(name("mcp__amplefile-engine__chat_report")?.toolName, "chat_report");
  assert.equal(name("amplefile-engine.browser_open")?.toolName, "browser_open");
  assert.equal(name("Run mcp_amplefile-engine_checklist")?.toolName, "checklist");
  assert.equal(name("mcp__amplefile_engine__recall")?.toolTitle, undefined);
  assert.equal(name("Read")?.toolName, "read");
  assert.deepEqual([name("WebFetch")?.toolName, name("WebFetch2")?.toolTitle], ["WebFetch", "WebFetch2"]);
});

test("a failed step is saved as failed, a step still running when the turn ends is saved as interrupted, and the engine's own folder note is not shown", () => {
  const turn = new EngineTurn("/folder");
  assert.deepEqual(turn.apply({ id: "w", type: "command_execution", title: "Workspace ready", status: "completed" }), []);
  turn.apply({ id: "c1", type: "command_execution", input: "false", status: "failed" });
  turn.apply({ id: "c2", type: "command_execution", input: "sleep 60", status: "in_progress" });
  assert.deepEqual(turn.live().workTrail.map(row => row.phase), ["error", "running"]);
  assert.deepEqual(turn.workTrail().map(row => row.phase), ["error", "interrupted"]);
});

test("a picture generate_image made shows on the step that finishes it, is saved with the trail, and counts as written when it went into the folder", () => {
  const turn = new EngineTurn("/folder");
  turn.apply({ id: "g1", type: "dynamic_tool", toolName: "mcp__amplefile-engine__generate_image", input: { prompt: "a fox", amplefileCall: "turn/1" }, status: "running" });
  const image = { id: "0123456789abcdef0123456789abcdef", name: "fox.png", mimeType: "image/png", path: "art/fox.png" };
  turn.keepImage("turn/2", { image: { ...image, name: "tree.png" } });
  turn.keepImage("turn/1", { image, path: image.path });
  const [finished] = turn.apply({ id: "g1", type: "dynamic_tool", toolName: "mcp__amplefile-engine__generate_image", input: { prompt: "a fox", amplefileCall: "turn/1" }, status: "completed" });
  assert.deepEqual([finished?.toolName, finished?.phase, finished?.image], ["generate_image", "complete", image]);
  assert.deepEqual(turn.workTrail().at(-1)?.image, image);
  const [other] = turn.apply({ id: "g2", type: "dynamic_tool", toolName: "generate_image", input: JSON.stringify({ prompt: "a tree", amplefileCall: "turn/2" }), status: "completed" });
  assert.equal(other?.image?.name, "tree.png");
  assert.deepEqual(turn.takeWrittenFiles(), ["/folder/art/fox.png"]);
});
