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

test("a broad proxy search explains a missing schema and the exact search returns the complete tool", async t => {
  const { existsSync } = await import("node:fs");
  const { createRequire } = await import("node:module");
  const source = new URL("../out/engine/upstream/apps/server/src/mcp/McpToolExposure.ts", import.meta.url);
  if (!existsSync(source)) return t.skip("Requires the prepared Engine source.");
  const { make } = await import(source.href);
  const effect = await import(createRequire(source).resolve("effect/Effect"));
  const inputSchema = { type: "object", properties: { ref: { type: "string", description: "r".repeat(4800) } }, required: ["ref"] };
  const tools = ["browser_first", "browser_second"].map(name => ({ name, description: "Page operation", inputSchema }));
  const exposure = make(() => tools, () => effect.void);
  const search = (query: string) => effect.runPromise(exposure.search("session", query, { mode: "deferred-proxy" }));
  const broad = await search("browser");
  assert.equal(broad[1].inputSchema, undefined);
  assert.match(broad[1].description, /exact tool name browser_second/);
  assert.deepEqual(await search("browser_second"), [tools[1]]);
});

test("Pi's generated registration keeps nested schema constraints without Type.Unsafe", async t => {
  const { existsSync, readFileSync } = await import("node:fs");
  const { stripTypeScriptTypes } = await import("node:module");
  const source = new URL("../out/engine/upstream/packages/provider-pi/src/server/mcpExtensionSource.ts", import.meta.url);
  if (!existsSync(source)) return t.skip("Requires the prepared Engine source.");
  const adapter = readFileSync(source, "utf8");
  const functionText = adapter.slice(adapter.indexOf("function jsonSchemaToTypebox("), adapter.indexOf("\ntype ModelContent"));
  const convert = Function("Type", stripTypeScriptTypes(functionText) + "\nreturn jsonSchemaToTypebox;")({ Object: () => ({ type: "object" }) });
  const schema = { type: "object", required: ["target"], additionalProperties: false,
    properties: { target: { oneOf: [{ type: "integer", minimum: 1 }, { enum: ["current"] }] } } };
  assert.deepEqual(convert(schema), schema);
});
