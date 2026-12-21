// Run with Node 24 and --test. The child is a disposable stdio peer.
// No installed Pi, live computer access, or provider account is needed.
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import registerTools from "../../resources/pi/amplefile-tools.ts";

const peer = `#!/usr/bin/env node
let request = "";
for await (const chunk of process.stdin) request += chunk;
const { id, method, params } = JSON.parse(request);
if (method === "tools/list") {
  const tools = ["observe_ui", "act_ui"].map(name => ({name, inputSchema: { type: "object" }}));
  console.log(JSON.stringify({ id, result: {tools} }));
} else {
  const failed = params.name === "act_ui";
  const data = failed ? "aW1hZ2U=" : "A".repeat(48 * 1024 * 1024) + "YWJj";
  const result = {
    content: [
      { type: "text", text: failed ? "Postcondition failed" : "Window" },
      { type: "image", mimeType: "image/png", data },
    ],
    structuredContent: { stateId: "state-window" },
    isError: failed,
  };
  console.log(JSON.stringify({ id, result }));
}
`;

test("Pi keeps the observed image and state, including after a failed action", async (t) => {
  const scratch = await mkdtemp(join(tmpdir(), "amplefile-pi-replies-"));
  const original = process.env;
  t.after(async () => {
    process.env = original;
    await rm(scratch, { recursive: true, force: true });
  });
  const host = join(scratch, "fixture.mjs");
  await writeFile(host, peer, { mode: 0o700 });
  process.env = {
    PATH: original.PATH,
    AMPLEFILE_TOOL_SERVER: host,
    AMPLEFILE_TOOL_CONTEXT: "fixture",
  };

  const tools = new Map();
  await registerTools({ registerTool: (tool) => tools.set(tool.name, tool) });
  const failure = await tools.get("act_ui").execute("action", {});
  assert.equal(failure.isError, true);
  assert.equal(failure.structuredContent.stateId, "state-window");
  assert.equal(failure.content[0].text, "Postcondition failed");
  assert.deepEqual(failure.content[1], { type: "image", mimeType: "image/png", data: "aW1hZ2U=" });

  if (process.platform === "darwin") {
    const success = await tools.get("observe_ui").execute("observation", {});
    assert.equal(success.content[1].data.length, 48 * 1024 * 1024 + 4);
    assert.equal(success.content[1].data.slice(-4), "YWJj");
  }
});
