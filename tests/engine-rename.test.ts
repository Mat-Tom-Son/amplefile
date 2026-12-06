import assert from "node:assert/strict";
import test from "node:test";

import { forbiddenNamesIn, renameEngineSource } from "../scripts/engine-rename.mjs";

test("upstream product names, settings prefix and tool-server name become the engine's", () => {
  const renamed = renameEngineSource(
    'Pi is disabled in T3 Code settings. Set T3CODE_HOME. allowedTools: ["mcp__t3-code__*"]; clientInfo: "t3code_desktop"; join(home, ".t3")',
  );
  assert.equal(
    renamed,
    'Pi is disabled in AmpleFile Engine settings. Set AMPLEFILE_ENGINE_HOME. allowedTools: ["mcp__amplefile-engine__*"]; clientInfo: "amplefile_engine_desktop"; join(home, ".amplefile-engine")',
  );
  assert.deepEqual(forbiddenNamesIn(renamed), []);
});

test("names a model or a harness process could read are the engine's: prose, prompt keys, tool prefixes and environment names", () => {
  assert.equal(
    renameEngineSource('T3 wakes you. sections.t3_code_orchestration "mcp__t3_code__" T3_MCP_URL t3_thread_read (c) T3 Tools Inc. T3 Tools settings'),
    'AmpleFile wakes you. sections.amplefile_engine_orchestration "mcp__amplefile_engine__" AMPLEFILE_ENGINE_MCP_URL amplefile_engine_thread_read (c) T3 Tools Inc. AmpleFile settings',
  );
});

test("names that are not the product's stay: the upstream repository, package names, and other words", () => {
  const kept = 'https://github.com/pingdotgg/t3code "oxlint-plugin-t3code" "@t3tools/contracts" foo.t3x';
  assert.equal(renameEngineSource(kept), kept);
});

test("the git refs the engine writes in a person's repository carry the engine's name", () => {
  assert.equal(
    renameEngineSource("`refs/t3/orchestration-v2/checkpoints/${id}` `refs/t3code/handoff/${id}` refs/t3code/pre-refresh"),
    "`refs/amplefile-engine/orchestration-v2/checkpoints/${id}` `refs/amplefile-engine/handoff/${id}` refs/amplefile-engine/pre-refresh",
  );
});

test("what the engine writes outside its own folder, and the servers it names, are not upstream's", () => {
  assert.equal(
    renameEngineSource('"https://ingest.t3.codes" `t3 checkpoint ref=${ref}` `branch.${branch}.t3-merge-base-ref` join(root, ".t3code", "vcs.json") "/etc/t3code/policy.json" "com.t3tools.t3code.plist" "t3.json" (~/.t3 by default)'),
    '"https://amplefile-engine.invalid" `amplefile-engine checkpoint ref=${ref}` `branch.${branch}.amplefile-engine-merge-base-ref` join(root, ".amplefile-engine", "vcs.json") "/etc/amplefile-engine/policy.json" "com.amplefile.engine.plist" "amplefile-engine.json" (~/.amplefile-engine by default)',
  );
});

test("the name inside a longer one, and the command where prose names it, are the engine's; a variable keeps its name", () => {
  assert.equal(
    renameEngineSource('"__T3_SETUP_DONE__" "pi-t3-mcp-extension.ts" "~/.codex-t3/personal" Run `t3 update`, or `t3`. const t3 = t3Home;'),
    '"__AMPLEFILE_ENGINE_SETUP_DONE__" "pi-amplefile-engine-mcp-extension.ts" "~/.codex-amplefile-engine/personal" Run `amplefile-engine update`, or `amplefile-engine`. const t3 = t3Home;',
  );
});

test("renaming the engine preserves comparisons and the manifest schema key", () => {
  assert.equal(renameEngineSource("tools.t3_thread_wait"), "tools.amplefile_engine_thread_wait");
  assert.equal(renameEngineSource("if (t3 !== undefined) return t3;"), "if (t3 !== undefined) return t3;");
  assert.equal(renameEngineSource("read(manifest)?.t3code\n  .databaseMigration"),
    "read(manifest)?.amplefile_engine\n  .databaseMigration");
});

test("a built file that still carries an upstream name is caught, with the text around it", () => {
  assert.deepEqual(forbiddenNamesIn('fetch("https://app.t3.codes/x")'), ['fetch("https://app.t3.codes/x")']);
  assert.deepEqual(forbiddenNamesIn('Copyright (c) T3 Tools Inc. See pingdotgg/t3code and @t3tools/contracts.'), []);
});
