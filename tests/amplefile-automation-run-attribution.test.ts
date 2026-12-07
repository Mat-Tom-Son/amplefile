import assert from "node:assert/strict";
import { lstat, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { startFakeEngineChats } from "./support/engine.js";
import { connectedFolderFileIds, noteAutomationRunFiles, noteFileToolWrite } from "../src/local/api/automation-attribution.js";
import type { LocalApiState } from "../src/local/api/state.js";
import { getClient } from "../src/local/api/conversation-clients.js";

// An automation run's own files (docs/automations.md): a Chat reports each
// file its turn's file tools finished touching, with the turn whose work it
// was; AmpleFile records its device and inode when that turn is a running
// step's work. Attribution is bookkeeping: it never fails an act.

async function fileId(path: string): Promise<string> {
  const info = await lstat(path, { bigint: true });
  return `${info.dev}:${info.ino}`;
}

function fakeState(counts: (act: { connectedFolderId?: string; taskId?: string }) => boolean) {
  const asked: Array<{ connectedFolderId?: string; taskId?: string }> = [];
  const noted: Array<{ connectedFolderId?: string; taskId?: string; fileIds: string[]; vacatedFileIds?: string[] }> = [];
  const state = {
    automations: {
      countsAsRunWork: (act: { connectedFolderId?: string; taskId?: string }) => { asked.push(act); return counts(act); },
      notePlacedFiles: (act: { connectedFolderId?: string; taskId?: string; fileIds: readonly string[]; vacatedFileIds?: readonly string[] }) => {
        noted.push({ ...act, fileIds: [...act.fileIds], ...(act.vacatedFileIds ? { vacatedFileIds: [...act.vacatedFileIds] } : {}) });
      },
    },
  } as unknown as LocalApiState;
  return { state, asked, noted };
}

test("a file-tool write in a turn that is a running step's work is noted by device and inode; any other is not", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-run-attribution-route-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  await writeFile(join(root, "notes.txt"), "notes");
  const { state, asked, noted } = fakeState((act) => act.taskId === "step-turn");
  await noteFileToolWrite(state, { path: join(root, "notes.txt"), taskId: "step-turn" });
  await noteFileToolWrite(state, { path: join(root, "notes.txt"), taskId: "a person's turn" });
  await noteFileToolWrite(state, { path: join(root, "notes.txt"), taskId: null });
  assert.deepEqual(asked, [{ taskId: "step-turn" }, { taskId: "a person's turn" }]);
  assert.deepEqual(noted, [{ taskId: "step-turn", fileIds: [await fileId(join(root, "notes.txt"))] }]);
});

test("attribution never fails an act: reserved paths are skipped and a throw is swallowed", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-run-attribution-safe-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  await mkdir(join(root, ".amplefile", "conversations"), { recursive: true });
  await writeFile(join(root, ".amplefile", "conversations", "chat.jsonl"), "{}\n");
  await writeFile(join(root, "kept.md"), "kept");
  assert.deepEqual(await connectedFolderFileIds(root, [".amplefile/conversations/chat.jsonl", "../outside.md", "kept.md"]), [await fileId(join(root, "kept.md"))]);

  const { state, noted } = fakeState(() => true);
  await noteAutomationRunFiles(state, { connectedFolderId: "space-aaaaaaaaaaaaaaaa" }, { root, placed: [".amplefile/conversations/chat.jsonl"] });
  assert.deepEqual(noted, [{ connectedFolderId: "space-aaaaaaaaaaaaaaaa", fileIds: [], vacatedFileIds: [] }]);
  const throwing = { automations: { countsAsRunWork: () => true, notePlacedFiles: () => { throw new Error("bookkeeping broke"); } } } as unknown as LocalApiState;
  await noteAutomationRunFiles(throwing, { connectedFolderId: "space-aaaaaaaaaaaaaaaa" }, { root, placed: ["kept.md"] });
  await noteFileToolWrite(throwing, { path: join(root, "kept.md"), taskId: "step-turn" });
});


test("every Chat client sends its turn's file writes to the automation executor under their turn", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-run-attribution-client-"));
  await writeFile(join(root, "notes.txt"), "notes");
  // The stand-in engine reports its one finished change as notes.txt.
  const chats = await startFakeEngineChats((_messageId, send) => {
    send("turn-item.updated", { id: "f1", type: "file_change", status: "completed", fileName: "notes.txt" });
    send("turn-item.updated", { id: "m1", type: "assistant_message", text: "Written.", streaming: false });
    send("run.updated", { status: "completed" }, false);
  });
  t.after(async () => { await chats.close(); await rm(root, { recursive: true, force: true }); });
  const { state: base, asked, noted } = fakeState((act) => act.taskId === "step-turn");
  const state = Object.assign(base, {
    engine: chats.engine,
    clients: new Map(),
    imageModelPreference: { get: () => undefined },
    requests: {},
    // What the Chat's own event stream needs; nobody is listening here.
    activeTurnIdsByKey: new Map(),
    chatStreamStates: new Map(),
    chatStreams: new Map(),
    turnCheckpointWriter: { schedule: () => {} },
  });
  const client = await getClient(state, "space-aaaaaaaaaaaaaaaa", root, "worker-chat");
  t.after(() => client.stop());
  await client.prompt("Change the notes.", { connectedFolderTurn: { taskId: "step-turn" } } as never);
  for (let attempt = 0; attempt < 200 && !noted.length; attempt += 1) await new Promise<void>((resolve) => setTimeout(resolve, 5));
  assert.deepEqual(asked, [{ taskId: "step-turn" }]);
  assert.deepEqual(noted, [{ taskId: "step-turn", fileIds: [await fileId(join(root, "notes.txt"))] }]);
});
