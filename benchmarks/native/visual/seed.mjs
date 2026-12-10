// Extend the identity lane's synthetic 0.4.1 profile with visual fixtures.
import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { releaseModules } from "../product-parity/identity/release-types.mjs";

const [source, fixture] = process.argv.slice(2).map(path => resolve(path));
const deletedFixture = process.argv[4] === "--recently-deleted";
const state = join(fixture, "state");
assert.equal(process.env.AMPLEFILE_DESKTOP_STATE_DIR, state);
assert.equal(process.env.AMPLEFILE_STATE_DIR, state);
assert.equal(process.env.HOME, join(fixture, "home"));

const legacy = releaseModules(source);
const writeJSON = (path, data) => writeFile(path, JSON.stringify(data, null, 2) + "\n");
const { registerLinkedConnectedFolder } = await legacy("src/local/connected-folder.ts");
const { addSidebarFolder } = await legacy("src/local/standard-folders.ts");
const { appendMessage } = await legacy("src/local/agent/chat-store.ts");
const { GeneratedImageStore } = await legacy("src/local/agent/generated-image-store.ts");
const { createConnectedFolderCheckpoint } = await legacy("src/local/history.ts");
const { writeWindowPlacements } = await legacy("desktop/src/window-placements.ts");
const { writeRecentConnectedFolders } = await legacy("desktop/src/recent-connected-folders.ts");

const parent = join(fixture, "home", "Research Atlas");
const nested = join(parent, "Field Studies");
const standard = join(fixture, "home", "Documents", "Project Notes");
const folders = [[parent, "space-1a71000000000001"], [nested, "space-1a71000000000002"]];
const now = new Date().toISOString();
for (const [path, id] of folders) {
  await mkdir(join(path, ".amplefile"), { recursive: true });
  await writeJSON(join(path, ".amplefile", "connected-folder.json"), {
    version: 1, id, name: path.split("/").at(-1), createdAt: now, updatedAt: now,
  });
  assert.equal((await registerLinkedConnectedFolder(path)).id, id);
}
addSidebarFolder(standard);
await writeRecentConnectedFolders(join(state, "recent-connected-folders.json"), folders.map(([, id]) => id));
writeWindowPlacements(join(state, "window-state.json"), [
  { slot: 1, x: 0, y: 0, width: 1440, height: 900, isMaximized: true },
]);

const chats = [
  [parent, "10000000-0000-4000-8000-000000000001", "Review the Field Notes and Prepare a Long Summary for the Planning Meeting"],
  [parent, "10000000-0000-4000-8000-000000000002", "Sort the Quarterly Research Notes by Date and Topic"],
  [nested, "10000000-0000-4000-8000-000000000003", "Compare the North and South Field Studies Before the Workshop"],
  [nested, "10000000-0000-4000-8000-000000000004", "Draft Follow-up Questions for the Field Research Interviews"],
];
for (const [path, id, title] of chats.toReversed()) {
  await appendMessage(path, id, { id: id.replace("1", "2"), role: "system",
    kind: "conversation_title", titleSource: "manual", content: title, createdAt: now });
  if (id !== chats[0][1]) await appendMessage(path, id, { id: id.replace("1", "4"),
    role: "user", content: "Review the relevant field notes.", createdAt: now });
}
const [, conversationId] = chats[0];
await appendMessage(parent, conversationId, {
  id: "30000000-0000-4000-8000-000000000001", role: "user",
  content: "Compare the notes from the north and south plots.", createdAt: now,
});
await appendMessage(parent, conversationId, {
  id: "30000000-0000-4000-8000-000000000002", role: "assistant",
  content: "Both plots recorded the same oak species. The north plot had three more samples.", createdAt: now,
  workTrail: [
    { kind: "thinking", text: "Compare the plot notes side by side. Check the sample totals.", phase: "complete", order: 0 },
    { kind: "tool", text: "Read field notes", toolName: "read", toolTitle: "Read field notes",
      detail: "Field notes.txt", phase: "complete", order: 1 },
  ],
});
const { file: _imagePath, ...image } = await new GeneratedImageStore(join(state, "generated-images")).save(
  await readFile(join(standard, "Field Photo.png")), "image/png", "Survey Picture.png",
);
await appendMessage(parent, chats[1][1], {
  id: "30000000-0000-4000-8000-000000000003", role: "assistant",
  content: "The [Field notes.txt](Field%20notes.txt) describe both plots.",
  createdAt: now,
  workTrail: [{
    kind: "tool", text: "Made a picture", toolName: "generate_image", phase: "complete", order: 0,
    image: { ...image, width: 256, height: 156 },
  }],
});
await createConnectedFolderCheckpoint(parent, { label: "Before the field visit" });
if (deletedFixture) {
  const { AmpleFileRecentlyDeletedStore } = await legacy("src/local/recently-deleted-store.ts");
  const deleted = await AmpleFileRecentlyDeletedStore.open({ rootPath: join(state, "recently-deleted") });
  const note = join(parent, "Retired Note.txt");
  await writeFile(note, "A disposable note for the permanent deletion review.\n");
  await deleted.moveTreeToRecentlyDeleted({
    kind: "file", reason: "files.delete", sourcePath: note, originalPath: note,
    connectedFolderId: folders[0][1], connectedFolderName: "Research Atlas", receiptId: null,
  });
}
const model = { id: "pi", model: "fixture/visual-model" };
await mkdir(join(state, "engine"), { recursive: true });
await writeJSON(join(state, "engine", "harness-choices.json"), {
  version: 1, default: model, scopes: {}, chats: {}, reasoning: {},
});
await writeJSON(join(fixture, "fixture.json"), {
  schema: "amplefile.linux-installed-fixture.v1", complete: true, version: { version: "0.4.1" },
  connectedFolderId: folders[0][1], conversationId, standard, parent, nested, title: chats[0][2],
});
