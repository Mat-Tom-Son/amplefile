import assert from "node:assert/strict";
import test from "node:test";

import { EngineTurn } from "../src/local/engine/engine-turn.js";

const at = (seconds: number) => new Date(Date.UTC(2026, 0, 1, 0, 0, seconds)).toISOString();

test("reply text arrives as what is new, and the whole reply closes the turn as the answer", () => {
  const turn = new EngineTurn("/folder");
  assert.deepEqual(turn.apply({ id: "m1", type: "assistant_message", text: "Hello", streaming: true }), [{ type: "assistant_delta", text: "Hello", order: 0 }]);
  assert.deepEqual(turn.apply({ id: "m1", type: "assistant_message", text: "Hello there", streaming: true }), [{ type: "assistant_delta", text: " there", order: 0 }]);
  assert.deepEqual(turn.apply({ id: "m1", type: "assistant_message", text: "Hello there", streaming: false }).map(event => event.type), ["assistant_message"]);
  assert.deepEqual(turn.message(true), {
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

  assert.equal(turn.message().text, "Looking.\n\nTwo files.");
  assert.deepEqual(turn.message(true).assistantPresentation?.segments, [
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
    ["start", undefined, "thinking:r1"], ["delta", "Hm", "thinking:r1"], ["delta", ", yes", "thinking:r1"], ["end", undefined, "thinking:r1"],
  ]);
  assert.equal(events.at(-1)?.durationMs, 3000);
});

test("a paragraph break precedes a new streamed segment only while another segment has words", () => {
  const turn = new EngineTurn("/folder");
  const write = (id: string, text: string) => turn.apply({ id, text, type: "assistant_message", streaming: true });
  write("a", "First draft");
  write("b", "Second draft");
  write("b", " ");
  assert.equal(write("c", "Third")[0]?.text, "\n\nThird");
  write("c", "");
  write("a", "");
  assert.equal(write("d", "Answer")[0]?.text, "Answer");
  assert.equal(turn.message(true).text, "Answer");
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
  const command = { id: "c3", type: "command_execution", status: "completed", outputIndicatesFailure: true };
  assert.equal(turn.apply(command)[0]?.phase, "error", "the Engine withheld the failed command's output");
  assert.equal(turn.apply({ ...command, exitCode: 0 })[0]?.phase, "complete", "a reported exit code wins");
  assert.equal(turn.apply({ ...command, exitCode: 2 })[0]?.phase, "error");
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

test("a changed ordinal gives the same reply, final segment and trail as the synchronized snapshot", () => {
  const note = { id: "note", type: "assistant_message", text: "Working.", ordinal: 1 };
  const tool = { id: "cmd", type: "command_execution", input: "ls", status: "completed", ordinal: 2 };
  const answer = { id: "answer", type: "assistant_message", text: "Found it.", ordinal: 3 };
  const live = new EngineTurn("/folder");
  const snapshot = new EngineTurn("/folder");
  for (const item of [{ ...answer, ordinal: 0 }, note, tool]) live.apply(item, 100);
  const revised = live.apply(answer, 100).find(event => event.type === "turn_snapshot");
  for (const item of [note, tool, answer]) snapshot.apply(item, 100);
  assert.deepEqual(revised?.presentation, snapshot.live());
  assert.deepEqual(live.message(true), snapshot.message(true));
  assert.deepEqual(live.workTrail(), snapshot.workTrail());
  assert.equal(live.message(true).assistantPresentation?.segments.at(-1)?.kind, "final");
});

test("a multi-file edit keeps and bounds each file's own diff", () => {
  const turn = new EngineTurn("/folder");
  const changes = [{ path: "small.txt" }, { path: "large.txt" }];
  const diffStr = changes.map(({ path }, i) => `diff --git "a/${path}" "b/${path}"\n--- a/${path}\n+++ b/${path}\n@@ -1 +1 @@\n-old\n+${i ? "🍎".repeat(8000) : "small"}\n`).join("");
  turn.apply({ id: "edits", type: "file_change", status: "completed", changes, diffStr });
  const [small, large] = turn.workTrail().map(row => row.edit!);
  assert.equal(small?.diff, "@@ -1 +1 @@\n-old\n+small\n");
  assert.equal(small.truncated, false);
  assert.equal(large?.truncated, true);
  assert.ok(!large.diff.includes("small") && !large.diff.includes("�") && Buffer.byteLength(large.diff) <= 16 * 1024);
});

test("a reconnect shows the latest 64 steps in engine order when a multi-file item changes size", () => {
  const turn = new EngineTurn("/folder");
  for (let ordinal = 0; ordinal < 70; ordinal++) {
    const events = turn.apply({ id: `cmd-${ordinal}`, type: "command_execution", ordinal, status: "completed" });
    assert.deepEqual(events.map(event => [event.type, event.order]), [["tool", ordinal]]);
  }
  turn.apply({ id: "reply", type: "assistant_message", ordinal: 70, text: "Done.", phase: "final_answer" });
  const files = { id: "edits", type: "file_change", ordinal: 70, status: "completed" };
  for (const names of [["a.md", "b.md", "c.md"], ["a.md"], ["a.md", "d.md"]]) {
    const events = turn.apply({ ...files, changes: names.map(path => ({ path })) });
    const snapshot = events.find(event => event.type === "turn_snapshot")?.presentation;
    assert.deepEqual(snapshot, turn.live());
    const order = 70 + names.length;
    assert.deepEqual(snapshot?.assistantPresentation?.segments, [{ start: 0, end: 5, kind: "final", order }]);
    assert.deepEqual(snapshot?.workTrail.map(row => row.order), Array.from({ length: 64 }, (_, i) => order - 64 + i));
    assert.deepEqual(turn.workTrail().slice(-names.length).map(row => row.detail), names);
  }
});

test("late corrections replace completed steps, rewritten thoughts and cleared reply text", () => {
  const view = new EngineTurn("/folder");
  const apply = (item: Record<string, unknown>) => view.apply({ status: "completed", startedAt: at(1), completedAt: at(3), ...item }, 3000);
  apply({ id: "r", type: "reasoning", text: "Discarded guess" });
  const corrected = apply({ id: "r", type: "reasoning", text: "Reviewed both files" });
  assert.equal(corrected.find(event => event.thinkingPhase === "start")?.workTrailId, "thinking:r");
  assert.equal(view.workTrail()[0]?.text, "Reviewed both files");
  apply({ id: "f", type: "file_change", fileName: "first.md", diffStr: "+first" });
  apply({ id: "f", type: "file_change", fileName: "correct.md", status: "failed" });
  const file = view.workTrail()[1]!;
  assert.deepEqual([file.phase, file.detail, file.edit], ["error", "correct.md", undefined]);
  apply({ id: "m", type: "assistant_message", text: "Withdrawn" });
  assert.equal(apply({ id: "m", type: "assistant_message", text: "" }).at(-1)?.text, "");
  const checklist = { id: "plan", type: "todo_list", steps: [{ id: "review", text: "Review both files", status: "running" }] };
  apply(checklist);
  apply({ ...checklist, steps: [{ ...checklist.steps[0], status: "completed" }] });
  assert.equal(view.workTrail().at(-1)?.detail, "✓ Review both files");
});

test("an edit reads the displayed revision on disclosure and reuses it for the portable record", async () => {
  const turn = new EngineTurn("/folder");
  const file = { id: "edit", type: "file_change", status: "completed", fileName: "notes.txt", updatedAt: at(3) };
  let reads = 0;
  let finish!: () => void;
  turn.apply(file, 0, async () => {
    reads++;
    await new Promise<void>(resolve => { finish = resolve; });
    return { ...file, diffStr: "+obsolete" };
  });
  assert.equal(turn.live().workTrail[0]?.editDetail?.path, "notes.txt");
  assert.equal(reads, 0);
  const opened = turn.readEdit("edit", at(3), 0);
  const revised = { ...file, updatedAt: at(4) };
  turn.apply(revised, 0, async () => { reads++; return { ...revised, diffStr: "+current" }; });
  finish();
  assert.equal(await opened, undefined, "a late response cannot fill a newer row");
  const [first, second] = await Promise.all([turn.readEdit("edit", at(4), 0), turn.readEdit("edit", at(4), 0)]);
  assert.equal(first?.diff, "+current");
  assert.deepEqual(first, second);
  await turn.captureEdits();
  assert.equal(turn.workTrail()[0]?.edit?.diff, "+current");
  assert.equal(turn.live().workTrail[0]?.edit, undefined, "a second window still receives only a reference");
  assert.equal(reads, 2, "two readers and archiving share one read of the current revision");
});
