import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { reply, startFakeEngineChats, type TurnScript } from "./support/engine.js";
import { connectedFolderOperationsGuideForScope } from "../src/local/agent/connected-folder-operations-guide.js";
import { createAmpleFileCliActRequest } from "../src/local/cli/act-protocol.js";
import { executeAmpleFileCliActRequest } from "../src/local/cli/index.js";
import { startLocalApi } from "../src/local/server.js";
import { ampleFileAgentScopeId } from "../src/local/state-paths.js";

/**
 * The acceptance journeys of docs/collaboration-contract.md that only a real
 * turn can prove, driven through the installed act lane against a stand-in
 * engine that records the exact text each turn sent its harness:
 *
 * - **Discover.** What a fresh Worker actually receives: the operations guide
 *   among its Chat's instructions beside the person's Worker instructions, a
 *   hidden context naming this turn's own ids, and none of the AmpleFile
 *   Agent's conversation, the Connected Folder registry, or any other
 *   Connected Folder.
 *
 * The journeys that need no turn (delegate and clarify, request help from a
 * Connected Folder) live in tests/amplefile-collaboration-journeys.test.ts.
 */

const token = "m".repeat(64);

/** A turn left running: its harness says nothing until the test stops it. */
const hold: TurnScript = () => {};

async function startModelJourney(label: string, options: { workerInstructions?: string; script: TurnScript }) {
  const sandbox = await mkdtemp(join(tmpdir(), `amplefile-model-journey-${label}-`));
  const chats = await startFakeEngineChats(options.script);
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
    engine: chats.engine,
    workerInstructions: { getInstructions: async () => options.workerInstructions ?? "", setInstructions: async () => undefined },
  });
  const run = (argv: string[]): Promise<{ exitCode: number; stdout: string; stderr: string }> => executeAmpleFileCliActRequest(
    createAmpleFileCliActRequest({ id: randomUUID(), argv, cwd: sandbox, actToken: token }),
    {
      version: "test",
      getActFacade: () => ({ facade: api.actFacade, token }),
      resolveLineageParent: (taskId) => api.resolveAmpleFileAgentLineageParent(taskId),
      receipts: {
        hasAccepted: async () => false,
        lookup: async () => ({ accepted: null, settled: null, rejected: null, journalSince: null }),
        append: async () => true,
      },
    },
  );
  return {
    api,
    chats,
    async ok<T>(argv: string[]): Promise<T> {
      const result = await run(argv);
      assert.equal(result.exitCode, 0, `${argv.join(" ")}\n${result.stderr}`);
      return (JSON.parse(result.stdout) as { data: T }).data;
    },
    close: async () => {
      await api.close();
      await chats.close();
      await rm(sandbox, { recursive: true, force: true });
    },
  };
}
type ModelJourney = Awaited<ReturnType<typeof startModelJourney>>;

async function waitFor(predicate: () => boolean | Promise<boolean>, label: string, timeoutMs = 20_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!(await predicate())) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
}

/** Waits for the harness to hear from a Connected Folder turn, ending at once with the turn's own error if it failed first. */
async function waitForTurnToReachHarness(j: ModelJourney, connectedFolderId: string, taskId: string, turns: number, label: string): Promise<void> {
  await waitFor(async () => {
    if (j.chats.sent().length >= turns) return true;
    const { task } = await j.api.actFacade.turnStatus({ connectedFolder: connectedFolderId, taskId });
    if (task.state === "failed" || task.state === "aborted") {
      assert.fail(`${label} ended ${task.state} before reaching its harness: ${task.error ?? "no error recorded"}`);
    }
    return false;
  }, label);
}

/** The host's hidden identity block, as the turn's text carries it. */
const turnContextMarker = "This turn's AmpleFile identity (host-owned; use these exact ids):";

/** The turn's text from its identity block on: what this turn was told about itself, then the message. */
function turnContextOf(text: string): string {
  assert.equal(text.split(turnContextMarker).length - 1, 1, "exactly one hidden identity block per turn");
  return text.slice(text.indexOf(turnContextMarker));
}

test("journey: a fresh Connected Folder turn receives the operations guide, its own ids, and nothing from the AmpleFile Agent or the Connected Folder registry", { timeout: 60_000 }, async () => {
  let tools: string[] = [];
  const j = await startModelJourney("discover", {
    workerInstructions: "Prefer short answers.",
    script: async (messageId, send, turn) => {
      tools = await turn.listTools();
      reply("I can work on files in this Connected Folder.")(messageId, send, turn);
    },
  });
  try {
    const workshop = (await j.api.actFacade.createConnectedFolder({ name: "Workshop" })).connectedFolder;
    // A second Connected Folder exists before the turn, so "the registry never enters a
    // Connected Folder turn" is a claim with something to leak.
    const elsewhere = (await j.api.actFacade.createConnectedFolder({ name: "Elsewhere" })).connectedFolder;

    const sent = await j.ok<{ conversationId: string; taskId: string }>([
      "chat", "send", "--connected-folder", workshop.id, "--new", "--message", "What can you do here?", "--json",
    ]);
    await waitForTurnToReachHarness(j, workshop.id, sent.taskId, 1, "the Connected Folder turn");
    const raw = j.chats.sent()[0]!;
    const requestId = j.api.requests.byTaskId(sent.taskId)!.requestId;

    // The guide rides the Chat's instructions the way Worker instructions do:
    // both blocks, in that order, the guide being the host's own text.
    const instructions = raw.slice(raw.indexOf("<amplefile_instructions>"), raw.indexOf("</amplefile_instructions>"));
    assert.ok(instructions.includes("## Worker instructions\n\nPrefer short answers."), "the person's instructions are still there");
    assert.ok(instructions.includes(connectedFolderOperationsGuideForScope(workshop.id)!), "the guide is the host's own text, not a retyped copy");
    assert.ok(
      instructions.indexOf("## Worker instructions") < instructions.indexOf("## Working with AmpleFile"),
      "the guide follows the person's instructions",
    );
    for (const verb of ["chat report", "chat ask", "chat answer", "chat handoff", "chat wait"]) {
      assert.ok(instructions.includes(verb), `the guide names ${verb}`);
    }
    assert.match(instructions, /Read and change this Connected Folder's folder only/);
    assert.match(instructions, /Never write cross-connected-folder context into this Chat: it travels with the folder\./);
    // Neither Checks nor Connected Folder apps are taught, and no
    // app-authoring tool is offered.
    assert.doesNotMatch(instructions, /checks (status|run)|apps (list|invoke)/);
    await waitFor(() => tools.length > 0, "the turn to list its tools");
    assert.ok(!tools.includes("propose_connected_folder_app") && !tools.includes("start_connected_folder_app"), "no app-authoring tool is offered");

    // The hidden context names this turn and this request, and nothing above.
    assert.ok(raw.endsWith("What can you do here?"), "the person's own message went as itself");
    const context = turnContextOf(raw);
    assert.ok(context.includes(sent.taskId), "the turn's own task id");
    assert.ok(context.includes(requestId), "the durable request id");
    assert.ok(context.includes(workshop.id));
    assert.doesNotMatch(context, /Another request delegated this work/, "nothing delegated this turn");
    assert.doesNotMatch(context, /Your assignment/);

    // Nothing from above reached it, by name.
    for (const [label, marker] of [
      ["the Connected Folder registry snapshot", "Current AmpleFile profile snapshot"],
      ["another Connected Folder's id", elsewhere.id],
      ["another Connected Folder's name", "Elsewhere"],
      ["another Connected Folder's folder", elsewhere.connectedFolderRoot],
      ["the AmpleFile Agent scope", ampleFileAgentScopeId],
    ] as const) {
      assert.equal(raw.includes(marker), false, `a Connected Folder turn must not carry ${label}`);
    }
  } finally {
    await j.close();
  }
});

test("journey: a delegated Connected Folder turn sees an opaque handle and its assignment, never the AmpleFile Agent's task id or conversation", { timeout: 60_000 }, async () => {
  const j = await startModelJourney("delegated", {
    // The AmpleFile Agent's own turn is left running so the delegation happens inside it.
    script: (messageId, send, turn) => (/AmpleFile profile snapshot/.test(turn.text) ? hold : reply("Comparing."))(messageId, send, turn),
  });
  try {
    const quotes = (await j.api.actFacade.createConnectedFolder({ name: "Quotes" })).connectedFolder;
    const root = await j.ok<{ conversationId: string; taskId: string }>([
      "agent", "send", "--new", "--message", "Have Quotes compare the vendor quotes.", "--json",
    ]);
    await waitFor(async () => {
      if (j.chats.sent().length >= 1) return true;
      const { task } = await j.api.actFacade.agentTurnStatus({ taskId: root.taskId });
      if (task.state === "failed" || task.state === "aborted") {
        assert.fail(`the AmpleFile Agent's turn ended ${task.state} before reaching its harness: ${task.error ?? "no error recorded"}`);
      }
      return false;
    }, "the AmpleFile Agent's turn to reach its harness");
    assert.ok(j.chats.sent()[0]!.includes("Current AmpleFile profile snapshot"), "the AmpleFile Agent's own turn is the one that sees the registry");

    const assignment = "Compare the North and South quotes and report the winner.";
    const child = await j.ok<{ conversationId: string; taskId: string }>([
      "chat", "send", "--connected-folder", quotes.id, "--new", "--message", assignment, "--parent-task", root.taskId, "--json",
    ]);
    await waitForTurnToReachHarness(j, quotes.id, child.taskId, 2, "the delegated turn");
    const raw = j.chats.sent()[1]!;
    const context = turnContextOf(raw);
    assert.ok(context.includes(child.taskId));
    assert.ok(context.includes(j.api.requests.byTaskId(child.taskId)!.requestId));
    assert.match(context, /Another request delegated this work\. Refer to it as parent-[0-9a-f]{16}/);
    assert.match(context, /Your assignment is the message in this turn\./);
    assert.ok(raw.endsWith(assignment), "the assignment is the message it was sent");
    for (const [label, marker] of [
      ["the parent's real task id", root.taskId],
      ["the AmpleFile Agent's conversation", root.conversationId],
      ["the AmpleFile Agent's own prompt", "Have Quotes compare the vendor quotes"],
      ["the Connected Folder registry snapshot", "Current AmpleFile profile snapshot"],
    ] as const) {
      assert.equal(raw.includes(marker), false, `a delegated Connected Folder turn must not carry ${label}`);
    }
  } finally {
    await j.close();
  }
});
