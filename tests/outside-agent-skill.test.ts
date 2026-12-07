import assert from "node:assert/strict";
import test from "node:test";

import { executeAmpleFileCliRequest, ampleFileCliHelp } from "../src/local/cli/commands.js";
import { outsideAgentSkill } from "../src/shared/outside-agent-skill.js";
import { productIdentity } from "../src/shared/product-identity.js";

/**
 * The skill another AI agent uses to drive the app's command: a valid
 * SKILL.md, every command it cites a real one, and every name taken from the
 * identity file so a rename carries it along.
 */

const cli = productIdentity.cliCommand;

test("the command prints the skill", async () => {
  const run = async (argv: string[]) => executeAmpleFileCliRequest(
    { protocolVersion: 1, id: "8f0b7d2e-4c1a-4b5e-9d3f-2a6c8e1b7f40", argv, cwd: "/", createdAt: new Date().toISOString() } as never,
    {} as never,
    { version: "1.0.0", productName: productIdentity.productName },
  );
  const human = await run(["skill"]);
  assert.equal(human.exitCode, 0);
  assert.equal(human.stdout, outsideAgentSkill());
  const json = await run(["skill", "--json"]);
  assert.equal(JSON.parse(json.stdout).data.text, outsideAgentSkill());
  assert.notEqual((await run(["skill", "extra"])).exitCode, 0);
  assert.match(ampleFileCliHelp(cli), /skill +Print the skill file that teaches another AI agent this command/);
});
