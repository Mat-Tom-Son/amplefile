import assert from "node:assert/strict";
import test from "node:test";
import { pauseForSystemPower } from "../desktop/src/index-power.js";

test("background search follows Energy Saver and the discharging battery threshold", () => {
  assert.equal(pauseForSystemPower(false, true, 19), true);
  assert.equal(pauseForSystemPower(false, true, 20), false);
  assert.equal(pauseForSystemPower(false, false, 19), false);
  assert.equal(pauseForSystemPower(false, true, undefined), false);
  assert.equal(pauseForSystemPower(true, false, 100), true);
  assert.equal(pauseForSystemPower(true, true, 88), true);
});
