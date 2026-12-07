import assert from "node:assert/strict";
import test from "node:test";

import { nativeOpenLabel, revealInFileManagerLabel } from "../web-local/src/lib/file-actions.js";
import { connectedFolderEntryNativePath } from "../web-local/src/lib/platform.js";
import { desktopShortcutKeyLabel, desktopShortcutKeySpokenName, desktopShortcutModifierKey } from "../web-local/src/lib/keyboard.js";

test("macOS shortcut and file labels use native notation without changing Windows", () => {
  assert.equal(desktopShortcutModifierKey("darwin"), "Command");
  assert.equal(desktopShortcutKeyLabel("Command", "darwin"), "⌘");
  assert.equal(desktopShortcutKeyLabel("Option", "darwin"), "⌥");
  assert.equal(desktopShortcutKeyLabel("Shift", "darwin"), "⇧");
  assert.equal(desktopShortcutKeyLabel("Ctrl", "darwin"), "⌃");
  assert.equal(desktopShortcutKeyLabel("Enter", "darwin"), "↩");
  assert.equal(desktopShortcutKeyLabel("Esc", "darwin"), "⎋");
  assert.equal(desktopShortcutKeyLabel("Home", "darwin"), "Home");
  assert.equal(desktopShortcutKeyLabel("End", "darwin"), "End");
  assert.equal(desktopShortcutModifierKey("win32"), "Ctrl");
  assert.equal(desktopShortcutKeyLabel("Shift", "win32"), "Shift");
  assert.equal(desktopShortcutKeyLabel("Ctrl", "win32"), "Ctrl");
  assert.equal(desktopShortcutKeyLabel("Esc", "win32"), "Esc");
  assert.equal(["Ctrl", "Tab"].map(desktopShortcutKeySpokenName).join(" plus "), "Control plus Tab");
  assert.equal(desktopShortcutKeySpokenName("Esc"), "Escape");
  assert.equal(revealInFileManagerLabel("darwin"), "Show in Finder");
  assert.equal(nativeOpenLabel({ name: "legacy.doc", path: "legacy.doc", kind: "file" }, "darwin").text, "Show in Finder");
  assert.equal(nativeOpenLabel({ name: "legacy.doc", path: "legacy.doc", kind: "file" }, "win32").text, "Show in File Explorer");
  assert.equal(connectedFolderEntryNativePath("/Users/mat/connected-folder", "notes/draft.md", "darwin"), "/Users/mat/connected-folder/notes/draft.md");
  assert.equal(connectedFolderEntryNativePath("C:\\Users\\mat\\connected-folder", "notes/draft.md", "win32"), "C:\\Users\\mat\\connected-folder\\notes\\draft.md");
});
