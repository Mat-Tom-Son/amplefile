import assert from "node:assert/strict";
import test from "node:test";

import { harnessApps } from "../src/shared/harness-setup.js";
import { readyChatProviders } from "../scripts/engine-overrides/apps/server/src/mcp/AmpleFileProviders.js";
import { applyEngineEdit } from "../scripts/engine-edits.mjs";

const edit = { why: "Says hello.", file: "a.ts", pattern: /const a = 1;\n/, replacement: "const a = 2; // $& stays text\n" };

test("an engine edit replaces the one place it names, taking its replacement as plain text", () => {
  assert.equal(applyEngineEdit("const a = 1;\nconst b = 1;\n", edit), "const a = 2; // $& stays text\nconst b = 1;\n");
});

test("an engine edit whose place is gone, or is there twice, fails the build and says why", () => {
  assert.throws(() => applyEngineEdit("const b = 1;\n", edit), /a\.ts matched 0 times, not once: Says hello\./);
  assert.throws(() => applyEngineEdit("const a = 1;\nconst a = 1;\n", edit), /matched 2 times/);
});

test("delegation offers Ready Copilot alongside existing apps and excludes unavailable or unlisted instances", () => {
  const provider = (instanceId: string, status: string) => ({ instanceId, status });
  const targets = readyChatProviders([provider("copilot", "ready"), provider("codex", "ready"),
    provider("pi", "disabled"), provider("other", "ready"), provider("copilot", "warning")], Object.keys(harnessApps));
  assert.deepEqual(targets.map(p => p.instanceId), ["copilot", "codex"]);
});
