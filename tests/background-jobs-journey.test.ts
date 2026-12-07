import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { withConnectedFolderHistoryOperation } from "../src/local/connected-folder.js";
import { listConnectedFolderCheckpoints } from "../src/local/history.js";
import { startLocalApi, type LocalApiHandle } from "../src/local/server.js";
import { reply, startFakeEngineChats, type ScriptedTurn } from "./support/engine.js";

/**
 * Background jobs end to end (docs/background-jobs.md): a turn on a
 * scripted harness calls job_start, its turn ends while the command
 * runs, and the command's end comes back to the same Chat exactly once —
 * through the host's follow-up turn, through a read in the turn, or through the next
 * turn's context. Stop, deletion, and quitting are driven through the same
 * local API the desktop uses.
 */

/** One turn as the harness plays it: it may call the Chat's tools, and answers with what it says. */
type Step = (turn: ScriptedTurn) => Promise<string> | string;

interface Journey {
  sandbox: string;
  api: LocalApiHandle;
  /** The turns from now on play these steps, one each; a turn with no step left says "Done." */
  script(steps: Step[]): void;
  reopen(): Promise<void>;
  close(): Promise<void>;
}

async function startJourney(t: { after: (fn: () => unknown) => void }): Promise<Journey> {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-jobs-journey-"));
  let steps: Step[] = [];
  const chats = await startFakeEngineChats((messageId, send, turn) => {
    const step = steps.shift() ?? (() => "Done.");
    void Promise.resolve(step(turn)).then((text) => reply(text)(messageId, send, turn));
  });
  const open = () => startLocalApi({ port: 0, stateBase: join(sandbox, "state"), connectedFolderBase: join(sandbox, "content"), loadEnv: false, engine: chats.engine });
  let api = await open();
  let closed = false;
  const journey: Journey = {
    sandbox,
    get api() { return api; },
    script: (next) => { steps = [...next]; },
    reopen: async () => {
      await api.close();
      api = await open();
    },
    close: async () => {
      if (closed) return;
      closed = true;
      await api.close();
      await chats.close();
      await rm(sandbox, { recursive: true, force: true });
    },
  };
  t.after(() => journey.close());
  return journey;
}

async function waitFor(predicate: () => boolean | Promise<boolean>, label: string, timeoutMs = 20_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!(await predicate())) {
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label}.`);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
}

async function transcript(api: LocalApiHandle, connectedFolderId: string, conversationId: string): Promise<Array<{ role: string; content: string; kind?: string }>> {
  const response = await fetch(new URL(`/api/connected-folders/${connectedFolderId}/conversations/${conversationId}`, api.origin));
  assert.equal(response.status, 200);
  return (await response.json() as { messages: Array<{ role: string; content: string; kind?: string }> }).messages;
}

async function work(api: LocalApiHandle, connectedFolderId: string, conversationId: string): Promise<{ state: string; label: string; detail: string | null; canStop: boolean; requestId: string } | null> {
  const response = await fetch(new URL(`/api/connected-folders/${connectedFolderId}/conversations/${conversationId}/work`, api.origin));
  assert.equal(response.status, 200);
  return (await response.json() as { work: { state: string; label: string; detail: string | null; canStop: boolean; requestId: string } | null }).work;
}

async function startTurn(j: Journey, content: string) {
  const { connectedFolder } = await j.api.actFacade.createConnectedFolder({ name: `Site ${Math.random().toString(16).slice(2, 8)}` });
  const sent = await j.api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, newConversation: true, content });
  return { connectedFolder, ...sent };
}

async function turnSettled(j: Journey, connectedFolderId: string, taskId: string): Promise<void> {
  await waitFor(async () => (await j.api.actFacade.turnStatus({ connectedFolder: connectedFolderId, taskId })).task.state !== "running", `turn ${taskId} to settle`);
}

/** A turn that starts one job and says one thing. */
const starts = (job: Record<string, unknown>, says: string): Step => async (turn) => {
  await turn.callTool("job_start", job);
  return says;
};

test("a stopped Automation holds its terminal receipt until its job's History is saved", async t => {
  const j = await startJourney(t);
  const folder = (await j.api.actFacade.createConnectedFolder({ name: "Job drain" })).connectedFolder;
  const proposalPath = join(j.sandbox, "drain.amplefile-automation.json");
  await writeFile(proposalPath, JSON.stringify({
    kind: "amplefile.automation-proposal", version: 2, name: "Job drain", createdBy: "assistant", createdAt: new Date().toISOString(),
    automation: { title: "Job drain", trigger: { kind: "manual" }, steps: [
      { id: "start", kind: "chat", connectedFolder: folder.id, message: "Start the job." },
    ] },
  }));
  const { automationId } = await j.api.actFacade.automationsEnable({ proposalPath, cwd: j.sandbox, requestId: "enable-drain" });
  j.script([starts({ command: "sleep 30", name: "Held job", wait: 0 }, "The job is running.")]);
  const run = j.api.automations.runNow(automationId);
  const terminal = async () => (await j.api.actFacade.automationsReceipts({ automation: automationId })).receipts
    .filter(receipt => receipt.scope === "run" && receipt.outcome !== "accepted");
  await waitFor(() => j.api.jobs.list().length > 0, "the job to start");
  const job = j.api.jobs.list()[0]!;
  await turnSettled(j, folder.id, job.taskId);
  const held = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const history = withConnectedFolderHistoryOperation(folder.connectedFolderRoot, () => {
    held.resolve();
    return release.promise;
  });
  await held.promise;
  try {
    j.api.automations.stopRun(automationId);
    await waitFor(() => j.api.jobs.get(job.jobId)?.state === "stopped", "the process to exit");
    await new Promise(resolve => setTimeout(resolve, 100));
    assert.equal(j.api.jobs.get(job.jobId)?.settledAt, null);
    assert.deepEqual(await terminal(), []);
  } finally { release.resolve(); await history; }
  await run;
  assert.equal(j.api.jobs.get(job.jobId)?.history?.status, "captured");
  assert.deepEqual((await terminal()).map(receipt => receipt.outcome), ["stopped"]);
});

test("a job that outlives its turn wakes its Chat once with its exit, History, and output", async (t) => {
  const j = await startJourney(t);
  let wake = "";
  j.script([
    starts({ command: "sleep 0.8; echo build ok; echo built > out.txt; exit 0", name: "Build the site", wait: 0 }, "Started the build; I will report when it finishes."),
    (turn) => { wake = turn.text; return "The build finished: build ok."; },
  ]);
  const { connectedFolder, conversationId, taskId } = await startTurn(j, "Build the site.");
  await turnSettled(j, connectedFolder.id, taskId);

  // The turn ended; the job did not. The request is still working on it.
  const running = j.api.requests.byTaskId(taskId)!;
  assert.equal(running.state, "working");
  assert.equal(running.jobs?.length, 1);
  const jobId = running.jobs![0]!.jobId;
  assert.equal(j.api.jobs.get(jobId)?.state, "running");
  assert.equal(j.api.jobs.get(jobId)?.cwd, connectedFolder.connectedFolderRoot);
  const line = await work(j.api, connectedFolder.id, conversationId);
  assert.equal(line?.label, "Running in the background");
  assert.match(line?.detail ?? "", /Build the site/);
  assert.equal(line?.canStop, true);
  assert.equal(running.actions.some((action) => action.command === "jobs.start"), true);

  await waitFor(() => j.api.requests.byTaskId(taskId)?.state === "done", "the follow-up turn to finish the request");
  const settled = j.api.requests.byTaskId(taskId)!;
  assert.equal(settled.turns.length, 2, "exactly one follow-up turn");
  assert.equal(settled.turns[1]!.role, "continuation");
  assert.deepEqual(settled.deliveredJobIds, [jobId]);
  const job = j.api.jobs.get(jobId)!;
  assert.equal(job.state, "exited");
  assert.equal(job.exitCode, 0);
  assert.equal(job.delivery?.by, "follow_up");
  assert.equal(job.delivery?.taskId, settled.turns[1]!.taskId);
  assert.equal(job.history?.status, "captured");

  assert.match(wake, /a background job this Chat started has finished/);
  assert.match(wake, /exited with code 0/);
  assert.match(wake, /build ok/);
  assert.match(wake, /History: checkpoint /);
  assert.match(wake, /Nobody typed this message/);

  // History covers what the job wrote after its turn's own checkpoint.
  const checkpoints = await listConnectedFolderCheckpoints(connectedFolder.connectedFolderRoot);
  const after = checkpoints.find((checkpoint) => checkpoint.label === "After background job: Build the site");
  assert.ok(after, "a checkpoint after the job ended");
  assert.ok(after.files.some((file) => file.path === "out.txt"));
  assert.equal(job.history?.status === "captured" && job.history.checkpointId, after.checkpointId);
  assert.equal(await readFile(join(connectedFolder.connectedFolderRoot, "out.txt"), "utf8"), "built\n");

  // The Chat holds one quiet host continuation carrying what was released.
  const continuations = (await transcript(j.api, connectedFolder.id, conversationId)).filter((message) => message.kind === "assistant_continuation");
  assert.equal(continuations.length, 1);
  assert.match(continuations[0]!.content, /build ok/);
  await new Promise((resolve) => setTimeout(resolve, 300));
  assert.equal(j.api.requests.byTaskId(taskId)!.turns.length, 2, "no second follow-up");
});

test("reading a finished job inside its turn delivers it, so no follow-up starts", async (t) => {
  const j = await startJourney(t);
  let read: unknown;
  j.script([async (turn) => { read = await turn.callTool("job_start", { command: "echo quick", wait: 10 }); return "It printed quick."; }]);
  const { connectedFolder, taskId } = await startTurn(j, "Run the quick one.");
  await turnSettled(j, connectedFolder.id, taskId);
  const record = j.api.requests.byTaskId(taskId)!;
  const job = j.api.jobs.get(record.jobs![0]!.jobId)!;
  assert.equal(job.state, "exited");
  assert.equal(job.delivery?.by, "read");
  assert.match(JSON.stringify(read), /quick/, "the tool's own answer carries the output");
  await new Promise((resolve) => setTimeout(resolve, 400));
  assert.equal(j.api.requests.byTaskId(taskId)!.turns.length, 1);
  assert.equal(j.api.requests.byTaskId(taskId)!.state, "done");
});

test("a finished job reaches the next turn's context when follow-ups are off", async (t) => {
  const j = await startJourney(t);
  await j.api.requests.setContinuationsEnabled(false);
  j.script([starts({ command: "sleep 0.3; echo exported", name: "Export", wait: 0 }, "Export started.")]);
  const { connectedFolder, conversationId, taskId } = await startTurn(j, "Export it.");
  await turnSettled(j, connectedFolder.id, taskId);
  const jobId = j.api.requests.byTaskId(taskId)!.jobs![0]!.jobId;
  await waitFor(() => Boolean(j.api.jobs.get(jobId)?.settledAt), "the job to settle");
  await new Promise((resolve) => setTimeout(resolve, 200));
  assert.equal(j.api.requests.byTaskId(taskId)!.turns.length, 1, "no follow-up while they are off");

  let context = "";
  j.script([(turn) => { context = turn.text; return "The export finished."; }]);
  const next = await j.api.actFacade.sendMessage({ connectedFolder: connectedFolder.id, conversationId, content: "Is it done?" });
  await turnSettled(j, connectedFolder.id, next.taskId);
  assert.match(context, /Background jobs in this Chat \(host-owned\)/);
  assert.match(context, new RegExp(`${jobId} "Export" — exited with code 0`));
  assert.match(context, /it finished since this Chat's last turn/);
  assert.equal(j.api.jobs.get(jobId)?.delivery?.by, "turn_context");
  assert.equal(j.api.jobs.get(jobId)?.delivery?.taskId, next.taskId);
});

test("Stop ends a running job and its request; deleting the Chat waits until it has", async (t) => {
  const j = await startJourney(t);
  j.script([starts({ command: "sleep 30", name: "Long server", wait: 0 }, "The server is running.")]);
  const { connectedFolder, conversationId, taskId } = await startTurn(j, "Start the server.");
  await turnSettled(j, connectedFolder.id, taskId);
  const record = j.api.requests.byTaskId(taskId)!;
  const jobId = record.jobs![0]!.jobId;
  const pid = j.api.jobs.get(jobId)!.pid!;

  const refused = await fetch(new URL(`/api/connected-folders/${connectedFolder.id}/conversations/${conversationId}`, j.api.origin), { method: "DELETE" });
  assert.equal(refused.status, 409);
  assert.match(await refused.text(), /outstanding work/);

  const stop = await fetch(new URL(`/api/requests/${record.requestId}/stop`, j.api.origin), {
    method: "POST", headers: { "content-type": "application/json" }, body: "{}",
  });
  assert.equal(stop.status, 200);
  await waitFor(() => j.api.jobs.get(jobId)?.settledAt !== null, "the job to stop");
  const stopped = j.api.jobs.get(jobId)!;
  assert.equal(stopped.state, "stopped");
  assert.equal(stopped.stoppedBy, "request");
  assert.throws(() => process.kill(pid, 0));
  assert.equal(j.api.requests.byTaskId(taskId)!.state, "stopped");
  await new Promise((resolve) => setTimeout(resolve, 300));
  assert.equal(j.api.requests.byTaskId(taskId)!.turns.length, 1, "a stopped request never wakes");

  const deleted = await fetch(new URL(`/api/connected-folders/${connectedFolder.id}/conversations/${conversationId}`, j.api.origin), { method: "DELETE" });
  assert.equal(deleted.status, 200);
});

test("a whole-connected-folder restore waits for a running job", async (t) => {
  const j = await startJourney(t);
  j.script([starts({ command: "sleep 30", name: "Watcher", wait: 0 }, "Watching.")]);
  const { connectedFolder, taskId } = await startTurn(j, "Watch it.");
  await turnSettled(j, connectedFolder.id, taskId);
  const [checkpoint] = await listConnectedFolderCheckpoints(connectedFolder.connectedFolderRoot);
  await assert.rejects(j.api.actFacade.historyRestore({ connectedFolder: connectedFolder.id, checkpointId: checkpoint!.checkpointId }),
    /Stop or wait for the background job "Watcher"/);
  await j.api.jobs.stop(j.api.requests.byTaskId(taskId)!.jobs![0]!.jobId, "cli");
});

test("quitting interrupts a running job; after a restart it is recorded failed and never wakes", async (t) => {
  const j = await startJourney(t);
  j.script([starts({ command: "sleep 30", name: "Overnight export", wait: 0 }, "Exporting.")]);
  const { connectedFolder, conversationId, taskId } = await startTurn(j, "Export overnight.");
  await turnSettled(j, connectedFolder.id, taskId);
  const jobId = j.api.requests.byTaskId(taskId)!.jobs![0]!.jobId;
  const pid = j.api.jobs.get(jobId)!.pid!;
  await j.reopen();
  assert.throws(() => process.kill(pid, 0), "quitting stopped the process group");
  const job = j.api.jobs.get(jobId)!;
  assert.equal(job.state, "interrupted");
  assert.equal(job.delivery, null);
  const record = j.api.requests.byTaskId(taskId)!;
  assert.equal(record.state, "failed");
  assert.equal(record.turns.length, 1);
  const line = await work(j.api, connectedFolder.id, conversationId);
  assert.match(line?.detail ?? "", /background job was interrupted/);
  await new Promise((resolve) => setTimeout(resolve, 300));
  assert.equal(j.api.requests.byTaskId(taskId)!.turns.length, 1, "a restart never replays");
});

test("the AmpleFile Agent's own job wakes its own Chat, and its tools reach only its own jobs", async (t) => {
  const j = await startJourney(t);
  // A Worker job first, so the agent has something it must not reach.
  j.script([starts({ command: "sleep 30", name: "Worker server", wait: 0 }, "Running.")]);
  const worker = await startTurn(j, "Start the server.");
  await turnSettled(j, worker.connectedFolder.id, worker.taskId);
  const workerJobId = j.api.requests.byTaskId(worker.taskId)!.jobs![0]!.jobId;

  let wake = "";
  let reached: unknown;
  j.script([
    async (turn) => {
      reached = await turn.callTool("job_output", { job: workerJobId });
      await turn.callTool("job_start", { command: "sleep 0.4; echo tidied", name: "Tidy downloads", wait: 0 });
      return "Tidying in the background.";
    },
    (turn) => { wake = turn.text; return "Tidied."; },
  ]);
  const sent = await j.api.actFacade.agentSend({ newConversation: true, content: "Tidy my downloads." });
  await waitFor(async () => (await j.api.actFacade.agentTurnStatus({ taskId: sent.taskId })).task.state !== "running", "the agent turn to settle");
  assert.match(JSON.stringify(reached), /not one of the AmpleFile Agent's/);

  // The request never reads done while the follow-up is still owed, so done means it ran.
  await waitFor(() => j.api.requests.byTaskId(sent.taskId)?.state === "done", "the agent's follow-up");
  const record = j.api.requests.byTaskId(sent.taskId)!;
  assert.equal(record.owner.connectedFolderId, undefined);
  assert.equal(record.turns.length, 2);
  const job = j.api.jobs.get(record.jobs![0]!.jobId)!;
  assert.equal(job.connectedFolderId, undefined);
  assert.equal(job.history?.status, "not_applicable");
  assert.equal(job.delivery?.by, "follow_up");
  assert.match(wake, /tidied/);
  assert.match(wake, /AmpleFile Agent's working folder has no History/);
  // The Worker's job is untouched by any of this.
  assert.equal(j.api.jobs.get(workerJobId)?.state, "running");
  await j.api.jobs.stop(workerJobId, "cli");
});
