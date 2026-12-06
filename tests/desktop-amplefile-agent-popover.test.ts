import assert from "node:assert/strict";
import test from "node:test";

import { trayPopoverToggleAction, trayToggleBlurGraceMs } from "../desktop/src/tray-popover-toggle.js";

test("a visible popover always toggles hidden", () => {
  assert.equal(trayPopoverToggleAction({ visible: true, lastBlurHiddenAt: null }, 1_000), "hide");
  // Visibility wins even with a fresh blur timestamp (devtools kept it open).
  assert.equal(trayPopoverToggleAction({ visible: true, lastBlurHiddenAt: 990 }, 1_000), "hide");
});

test("a tray click right after its own blur-hide stays closed instead of flashing", () => {
  // The dismissal race: mousedown blurs (hides) the popover, then the click's
  // toggle runs. Within the grace window the click means "close it".
  assert.equal(trayPopoverToggleAction({ visible: false, lastBlurHiddenAt: 1_000 }, 1_000), "suppress");
  assert.equal(trayPopoverToggleAction({ visible: false, lastBlurHiddenAt: 1_000 }, 1_000 + trayToggleBlurGraceMs), "suppress");
  assert.equal(trayPopoverToggleAction({ visible: false, lastBlurHiddenAt: 1_000 }, 1_000 + trayToggleBlurGraceMs + 1), "show");
});

test("clean opens and stale or skewed timestamps show the popover", () => {
  assert.equal(trayPopoverToggleAction({ visible: false, lastBlurHiddenAt: null }, 1_000), "show");
  assert.equal(trayPopoverToggleAction({ visible: false, lastBlurHiddenAt: 0 }, 10_000), "show");
  // A clock that moved backwards must not suppress future clicks forever.
  assert.equal(trayPopoverToggleAction({ visible: false, lastBlurHiddenAt: 2_000 }, 1_000), "show");
});
