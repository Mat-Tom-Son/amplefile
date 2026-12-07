import assert from "node:assert/strict";
import test from "node:test";
import { fileSelectionLabel } from "../src/shared/file-selection.js";
import { nativeFileMenuItems, parseNativeFileMenuRequest } from "../desktop/src/file-context-menu.js";
import { draggedConnectedFolderPaths } from "../web-local/src/lib/file-actions.js";
import { readFileManagerWindowSource } from "./support/file-manager-source.js";


test("the selection toggle key is Cmd on the Mac and Ctrl elsewhere", async () => {
  // Ctrl-click is a right-click on the Mac, so only Cmd toggles a row there.
  const fileManager = await readFileManagerWindowSource();
  assert.match(fileManager, /const mac = isMacOS\(\);/);
  assert.match(fileManager, /function clickEntry\(entry: TreeEntry, event: MouseEvent<HTMLElement>\) \{[\s\S]*?const toggle = mac \? event\.metaKey : event\.ctrlKey;[\s\S]*?if \(toggle\) \{/);
});

test("selection labels name the kinds selected", () => {
  assert.equal(fileSelectionLabel(3, 0), "3 Files");
  assert.equal(fileSelectionLabel(0, 2), "2 Folders");
  assert.equal(fileSelectionLabel(2, 1), "3 Items");
});

test("a drag of several rows carries every path, and a one-row drag still reads as before", () => {
  const transfer = (data: Record<string, string>) => ({ getData: (type: string) => data[type] ?? "" }) as unknown as DataTransfer;
  assert.deepEqual(draggedConnectedFolderPaths(transfer({
    "application/x-amplefile-connected-folder-path": "Notes/a.md",
    "application/x-amplefile-connected-folder-paths": JSON.stringify(["Notes/a.md", "readme.md"]),
  })), ["Notes/a.md", "readme.md"]);
  assert.deepEqual(draggedConnectedFolderPaths(transfer({ "application/x-amplefile-connected-folder-path": "Notes/a.md" })), ["Notes/a.md"]);
  assert.deepEqual(draggedConnectedFolderPaths(transfer({ "application/x-amplefile-connected-folder-paths": "not json", "text/plain": "readme.md" })), ["readme.md"]);
  assert.deepEqual(draggedConnectedFolderPaths(transfer({})), []);
});

test("the native Mac menu for several rows offers only what applies to all of them", () => {
  const base = {
    connectedFolderId: "connected-folder-1",
    path: "Notes/a.md",
    kind: "file",
    capabilities: { open: false, attach: true, history: false, upload: false, rename: false, delete: true },
    point: { x: 10, y: 20 },
  } as const;
  const files = parseNativeFileMenuRequest({ ...base, selection: { files: 3, folders: 0 } });
  assert.deepEqual(nativeFileMenuItems(files), [
    { type: "item", label: "Attach to Chat", command: "attach-chat" },
    { type: "item", label: "Copy Paths", command: "copy-path" },
    { type: "separator" },
    { type: "item", label: "Delete 3 Files", command: "delete" },
  ]);
  const mixed = parseNativeFileMenuRequest({ ...base, selection: { files: 2, folders: 1 } });
  assert.deepEqual(nativeFileMenuItems(mixed).map((item) => item.type === "item" ? item.label : "—"), ["Copy Paths", "—", "Delete 3 Items"], "folders cannot be attached");
  const guarded = parseNativeFileMenuRequest({ ...base, capabilities: { ...base.capabilities, delete: false }, selection: { files: 0, folders: 2 } });
  assert.deepEqual(nativeFileMenuItems(guarded).map((item) => item.type === "item" ? item.command : "—"), ["copy-path"], "a folder holding a nested Connected Folder keeps the selection undeletable");
  assert.equal(parseNativeFileMenuRequest(base).selection, undefined, "older renderers omit the selection");
  for (const selection of [{ files: 1, folders: 0 }, { files: -1, folders: 3 }, { files: 1.5, folders: 1 }, { files: 2, folders: 0, label: "x" }, "2"]) {
    assert.throws(() => parseNativeFileMenuRequest({ ...base, selection }), /selection is invalid/);
  }
});
