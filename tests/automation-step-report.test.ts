import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fail, hold, startFakeEngineChats } from "./support/engine.js";

import { buildTurnContextMessage } from "../src/local/agent/chat-turn.js";
import { buildConnectedFolderTurnContext } from "../src/local/agent/connected-folder-turn-context.js";
import { readConversation } from "../src/local/agent/chat-store.js";
import { ampleFileAgentRoot } from "../src/local/state-paths.js";
import { startLocalApi } from "../src/local/server.js";

test("an Automation's turn is told nobody is watching and how to report; a person's turn is not", () => {
  const connectedFolderTurn = buildConnectedFolderTurnContext({ connectedFolderId: "connected-folder-1", taskId: "task-1", requestId: "req-1", handleSalt: "salt" });
  const worker = buildTurnContextMessage({ connectedFolderTurn, automation: { title: "Sort screenshots" } });
  assert.match(worker, /The Automation "Sort screenshots" sent the message in this turn\. Nobody is watching while it runs/);
  assert.match(worker, /do the work yourself with your tools instead of asking for help/);
  assert.match(worker, /read tool shows you images/);
  assert.match(worker, /report with chat report: --summary saying what you did, --file for each file you made or changed, and --outcome succeeded, partial, or failed/);
  assert.match(worker, /If you cannot do the work, report failed and say why/);

  const agent = buildTurnContextMessage({ ampleFileAgentTaskId: "agent-task-1", automation: { title: "Weekly digest" } });
  assert.match(agent, /The Automation "Weekly digest" sent the message in this turn/);
  assert.match(agent, /Your final reply is this step's record in the Automation's run history/);
  assert.doesNotMatch(agent, /chat report/, "the AmpleFile Agent has no report verb; its final reply is the record");

  assert.doesNotMatch(buildTurnContextMessage({ connectedFolderTurn }), /Nobody is watching/, "a person's own turn is unchanged");
});

test("an Automation's chat step names itself to its turn, and the Worker's report sets the step's outcome", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-automation-step-report-"));
  t.after(() => rm(sandbox, { recursive: true, force: true }));
  const prompts: Array<{ taskId: string; connectedFolderId: string; automation?: { title: string } }> = [];
  let report: { outcome: "succeeded" | "partial" | "failed"; summary: string } | null = null;
  let api: Awaited<ReturnType<typeof startLocalApi>>;
  const chats = await startFakeEngineChats(hold(0));
  api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
    engine: chats.engine,
    async beforeAgentPrompt(event) {
      prompts.push(event);
      // What a Worker does with `amplefile chat report` while its turn runs.
      if (report) await api.actFacade.chatReport({ connectedFolder: event.connectedFolderId, taskId: event.taskId, summary: report.summary, outcome: report.outcome, files: [] });
    },
  });
  try {
    const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Screenshot inbox" });
    const proposalPath = join(sandbox, "sort.amplefile-automation.json");
    await writeFile(proposalPath, JSON.stringify({
      kind: "amplefile.automation-proposal",
      version: 2,
      name: "Sort screenshots",
      createdBy: "assistant",
      createdAt: new Date().toISOString(),
      automation: {
        title: "Sort screenshots",
        trigger: { kind: "at", at: new Date(Date.now() + 24 * 60 * 60_000).toISOString(), ifMissed: "run" },
        steps: [{ id: "sort", kind: "chat", connectedFolder: connectedFolder.id, message: "/sort" }],
      },
    }), "utf8");
    const { automationId } = await api.actFacade.automationsEnable({ proposalPath, cwd: sandbox, requestId: "req-enable" });
    const hops = async () => ((await api.actFacade.automationsReceipts({ automation: automationId })).receipts as Array<Record<string, unknown>>)
      .filter((receipt) => receipt.scope === "hop" && receipt.outcome !== "accepted");
    const runs = async () => ((await api.actFacade.automationsReceipts({ automation: automationId })).receipts as Array<Record<string, unknown>>)
      .filter((receipt) => receipt.scope === "run" && receipt.outcome !== "accepted");

    report = { outcome: "partial", summary: "Sorted two of three screenshots; one would not open." };
    assert.equal((await api.automations.runNow(automationId, { requestId: "req-run-1" })).outcome, "success");
    assert.equal(prompts.at(-1)?.automation?.title, "Sort screenshots", "the turn knows which Automation sent it");
    assert.equal(prompts.at(-1)?.connectedFolderId, connectedFolder.id);
    let hop = (await hops()).at(-1)!;
    assert.equal(hop.outcome, "succeeded");
    assert.equal(hop.partial, true);
    assert.equal(hop.detail, "Sorted two of three screenshots; one would not open.");
    assert.equal((await runs()).at(-1)!.partial, true);
    const history = await api.automationSettings.history(automationId);
    assert.equal(history.runs[0]?.partial, true, "Settings shows the run as partly done");
    assert.equal(history.runs[0]?.hops[0]?.partial, true);
    assert.equal(history.runs[0]?.hops[0]?.detail, "Sorted two of three screenshots; one would not open.");
    assert.equal((await api.automationSettings.show(automationId)).automation.lastRun?.partial, true, "and its last run");

    report = { outcome: "failed", summary: "The Screenshots folder was empty." };
    assert.equal((await api.automations.runNow(automationId, { requestId: "req-run-2" })).outcome, "failure");
    hop = (await hops()).at(-1)!;
    assert.equal(hop.outcome, "failed");
    assert.equal(hop.detail, "The Screenshots folder was empty.");

    report = null;
    assert.equal((await api.automations.runNow(automationId, { requestId: "req-run-3" })).outcome, "success", "a reply without a report keeps the turn's own outcome");
    hop = (await hops()).at(-1)!;
    assert.equal(hop.outcome, "succeeded");
    assert.equal(hop.partial, undefined);
  } finally {
    await api.close();
    await chats.close();
  }
});

test("a manual Automation copies the captured bytes and reports the created files after the source path changes", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-checkpoint-handoff-"));
  const chats = await startFakeEngineChats();
  let sourcePath = "";
  let turn = 0;
  let failAfterReport = false;
  const api = await startLocalApi({
    port: 0, stateBase: join(root, "state"), connectedFolderBase: join(root, "folders"), loadEnv: false, engine: chats.engine,
    async beforeAgentPrompt(event) {
      if (failAfterReport) {
        await api.actFacade.chatReport({ connectedFolder: event.connectedFolderId, taskId: event.taskId,
          outcome: "partial", summary: "Some files are ready.", files: [] });
        return;
      }
      if (++turn === 1) await writeFile(sourcePath, "captured");
      else if (turn === 2) {
        await rm(sourcePath);
        await mkdir(sourcePath);
        await writeFile(join(sourcePath, "unexpected.txt"), "too large for the declared bound");
      }
    },
  });
  t.after(async () => { await api.close(); await chats.close(); await rm(root, { recursive: true, force: true }); });
  const source = (await api.actFacade.createConnectedFolder({ name: "Source" })).connectedFolder;
  const target = (await api.actFacade.createConnectedFolder({ name: "Destination" })).connectedFolder;
  sourcePath = join(source.connectedFolderRoot, "summary.md");
  await mkdir(join(target.connectedFolderRoot, "Incoming"));
  const proposalPath = join(root, "handoff.amplefile-automation.json");
  await writeFile(proposalPath, JSON.stringify({
    kind: "amplefile.automation-proposal", version: 4, name: "Handoff", createdBy: "assistant", createdAt: new Date().toISOString(),
    automation: { title: "Handoff", trigger: { kind: "manual" }, steps: [
      { id: "write", kind: "chat", connectedFolder: source.id, message: "Write a result." },
      { id: "replace", kind: "chat", connectedFolder: source.id, message: "Replace the result." },
      { id: "copy", kind: "files", fromConnectedFolder: source.id, toConnectedFolder: target.id, to: "Incoming",
        from: { kind: "step-created-files", step: "write", extensions: [".md"], maxFiles: 1, maxTotalBytes: 8 } },
      { id: "report", kind: "agent", message: "{{trigger.summary}} Deliverables: {{steps.write.createdFiles}}" },
    ] },
  }));
  const { automationId } = await api.actFacade.automationsEnable({ proposalPath, cwd: root, requestId: "enable-handoff" });
  const run = await api.automations.runNow(automationId);
  assert.equal(run.outcome, "success", run.error);
  assert.equal(await readFile(join(target.connectedFolderRoot, "Incoming", "summary.md"), "utf8"), "captured");

  const journal = await api.actFacade.automationsReceipts({ automation: automationId });
  const report = journal.receipts.find(hop => hop.runId === run.runId && hop.hopId === "report" && hop.outcome === "succeeded");
  assert.ok(report?.conversationId, "the agent received the report");
  const transcript = await readConversation(ampleFileAgentRoot(), report.conversationId);
  assert.equal(transcript.find(message => message.role === "user")?.content, "Started by hand. Deliverables: summary.md");

  failAfterReport = true;
  chats.play(fail("The harness stopped."));
  const failed = await api.automations.runNow(automationId);
  assert.equal(failed.outcome, "failure");
  const receipts = (await api.actFacade.automationsReceipts({ automation: automationId })).receipts.filter(row => row.runId === failed.runId);
  assert.ok(receipts.some(row => row.hopId === "write" && row.outcome === "failed"));
  assert.ok(receipts.some(row => row.hopId === "copy" && row.outcome === "skipped"));
});
