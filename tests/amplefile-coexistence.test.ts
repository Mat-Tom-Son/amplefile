import assert from "node:assert/strict";
import test from "node:test";

import { isAlwaysHiddenConnectedFolderEntry } from "../src/local/connected-folder-ignore.js";
import { isReservedConnectedFolderPathSegment } from "../src/local/connected-folder-path-policy.js";
import { isHistoryAlwaysSkippedSegment } from "../src/local/history-capture-policy.js";

test("a .work-fold folder stays hidden from Files and History", () => {
  // A folder once used with an earlier app keeps its .work-fold/ folder.
  // AmpleFile never reads it, and it never shows it.
  for (const name of [".work-fold", ".amplefile", ".pi"]) {
    assert.equal(isReservedConnectedFolderPathSegment(name), true, `${name} is reserved`);
    assert.equal(isAlwaysHiddenConnectedFolderEntry(name), true, `${name} is hidden in Files`);
  }
  assert.equal(isReservedConnectedFolderPathSegment(".Work-Fold"), true, "matching ignores case");
  for (const name of [".work-fold", ".amplefile"]) {
    assert.equal(isHistoryAlwaysSkippedSegment(name), true, `${name} is left out of History`);
  }
  assert.equal(isAlwaysHiddenConnectedFolderEntry("Fold notes"), false, "ordinary names stay visible");
});
