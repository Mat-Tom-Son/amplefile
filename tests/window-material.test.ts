import assert from "node:assert/strict";
import test from "node:test";

import {
  desktopWindowMaterial,
  shouldUseMacVibrancy,
} from "../desktop/src/window-material.js";

test("macOS vibrancy follows the native platform, accessibility, and opt-out", () => {
  assert.equal(shouldUseMacVibrancy("darwin", false), true);
  assert.equal(shouldUseMacVibrancy("darwin", true), false);
  assert.equal(shouldUseMacVibrancy("darwin", false, false), false);
  assert.equal(shouldUseMacVibrancy("win32", false), false);
});

test("desktop window material selects one platform-native effect", () => {
  assert.equal(desktopWindowMaterial("win32", { windowsMica: true, macVibrancy: true }), "mica");
  assert.equal(desktopWindowMaterial("darwin", { windowsMica: true, macVibrancy: true }), "vibrancy");
  assert.equal(desktopWindowMaterial("darwin", { windowsMica: false, macVibrancy: false }), "none");
  assert.equal(desktopWindowMaterial("linux", { windowsMica: true, macVibrancy: true }), "none");
});
