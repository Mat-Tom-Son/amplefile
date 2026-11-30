import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { access, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { AmpleFileDesktopCliHost } from "../desktop/src/amplefile-cli-host.js";
import { AmpleFileCliKernelAdapter } from "../src/local/amplefile-cli-adapter.js";
import { ampleFileAutomationContractVersion } from "../src/local/automations/automation-declarations.js";
import { AmpleFileCliExitCode, createAmpleFileCliActRequest } from "../src/local/cli/index.js";
import { startLocalApi } from "../src/local/server.js";

const exists = (path: string) => access(path).then(() => true, () => false);
const pause = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** Resolves false after `ms` unless `work` finishes first, and leaves no timer behind. */
async function within(work: Promise<unknown>, ms: number): Promise<boolean> {
  let timer: NodeJS.Timeout | undefined;
  try {
    return await Promise.race([
      work.then(() => true),
      new Promise<boolean>((resolve) => { timer = setTimeout(() => resolve(false), ms); }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * The rule this guards is general: no `amplefile` command may hold the CLI
 * host while it waits on agent work, because that work uses the same
 * command. Here a run started from the CLI has a step whose turn renames a
 * file with `amplefile files rename` through the same host, as a Worker
 * would. The rename must finish while the run is still going.
 */
test("a run started from the CLI never holds up its own steps' amplefile commands", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-run-cli-reentry-"));
  // A Pi extension command ends the step's turn without a model call.
  await mkdir(join(sandbox, "agent", "extensions"), { recursive: true });
  await writeFile(join(sandbox, "agent", "extensions", "tidy.ts"), `export default function (pi) {
    pi.registerCommand("tidy", { description: "Stand in for the Worker", handler: async () => {} });
  }\n`, "utf8");

  const token = "c".repeat(64);
  let host: AmpleFileDesktopCliHost | null = null;
  const cli = async (argv: string[], withinMs = 20_000) => {
    const request = createAmpleFileCliActRequest({ id: randomUUID(), argv, cwd: sandbox, actToken: token });
    await host!.broker.writeActRequest(request);
    if (!await within(host!.processRequest(request.id), withinMs)) return null;
    return host!.broker.readResponse(request.id);
  };

  let stepRename: Awaited<ReturnType<typeof cli>> | undefined;
  let runSettledBeforeRename = false;
  let followedRun: { automationId: string; runId: string } | null = null;
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
    piRuntimeProvider: { async resolveRuntime() { return { agentDir: join(sandbox, "agent") }; } },
    async beforeAgentPrompt(event) {
      if (!event.automation) return;
      // What a Worker does with `amplefile files rename` while its turn runs.
      stepRename = await cli([
        "files", "rename", "--connected-folder", event.connectedFolderId,
        "--path", "Screenshot 1.png", "--name", "Renamed.png", "--json",
      ]);
      if (followedRun) {
        runSettledBeforeRename = api.automations.runStatus(followedRun.automationId, followedRun.runId)?.state === "settled";
      }
    },
  });
  host = new AmpleFileDesktopCliHost({
    stateRoot: join(sandbox, "cli-state"),
    kernel: new AmpleFileCliKernelAdapter(api.kernel),
    version: "1.0.0",
    getActFacade: () => ({ facade: api.actFacade, token }),
  });
  await host.initialize();
  t.after(async () => {
    // A regression leaves the step's rename stuck behind the run; never let
    // cleanup wait on it forever.
    await within(host?.whenIdle() ?? Promise.resolve(), 5_000);
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  });

  const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Screenshot inbox" });
  await writeFile(join(connectedFolder.connectedFolderRoot, "Screenshot 1.png"), "not really a picture", "utf8");
  const proposalPath = join(sandbox, "tidy.amplefile-automation.json");
  await writeFile(proposalPath, JSON.stringify({
    kind: "amplefile.automation-proposal",
    version: ampleFileAutomationContractVersion,
    name: "Tidy screenshots",
    createdBy: "assistant",
    createdAt: new Date().toISOString(),
    automation: {
      title: "Tidy screenshots",
      trigger: { kind: "manual" },
      steps: [{ id: "tidy", kind: "chat", connectedFolder: connectedFolder.id, message: "/tidy" }],
    },
  }), "utf8");
  const { automationId } = await api.actFacade.automationsEnable({ proposalPath, cwd: sandbox, requestId: "req-enable" });

  // run answers as soon as the run is admitted; it never waits for the step.
  const started = await cli(["automations", "run", "--automation", automationId, "--json"]);
  assert.ok(started, "automations run must answer without waiting for the run it started");
  assert.equal(started.exitCode, 0, started.stderr);
  const run = (JSON.parse(started.stdout) as { data: { run: { runId: string; state: string } } }).data.run;
  assert.ok(["queued", "running"].includes(run.state), `a run just started is queued or running, not ${run.state}`);
  followedRun = { automationId, runId: run.runId };

  // What `automations wait` does in the shim: poll the quick status read.
  let status: { state: string; outcome?: string; error?: string } = run;
  const deadline = Date.now() + 60_000;
  while (status.state !== "settled") {
    assert.ok(Date.now() < deadline, "the run settles");
    await pause(50);
    const read = await cli(["automations", "status", "--automation", automationId, "--run", run.runId, "--json"]);
    assert.ok(read, "automations status answers while the run is going");
    assert.equal(read.exitCode, 0, read.stderr);
    status = (JSON.parse(read.stdout) as { data: { run: typeof status } }).data.run;
  }

  assert.ok(stepRename, "the step's own amplefile command must not wait behind the run that started it");
  assert.equal(stepRename.exitCode, 0, stepRename.stderr);
  assert.equal(runSettledBeforeRename, false, "the rename finished while the run was still going");
  assert.equal(status.outcome, "success", status.error);
  assert.equal(await exists(join(connectedFolder.connectedFolderRoot, "Renamed.png")), true);
  assert.equal(await exists(join(connectedFolder.connectedFolderRoot, "Screenshot 1.png")), false);

  // Status polls are reads: they go to the reads journal, never the acts journal.
  const { readFile } = await import("node:fs/promises");
  const actLines = (await readFile(host.receipts.path, "utf8")).trim().split("\n").map((line) => JSON.parse(line) as { command?: string });
  const readLines = (await readFile(host.receipts.readsPath, "utf8")).trim().split("\n").map((line) => JSON.parse(line) as { command?: string });
  assert.equal(actLines.some((line) => line.command === "automations.status"), false, "a wait's polls never crowd the acts journal");
  assert.ok(readLines.some((line) => line.command === "automations.status"));

  // A run the app does not know is not found, never a run that waits forever.
  const unknown = await cli(["automations", "status", "--automation", automationId, "--run", "run-unknown", "--json"]);
  assert.equal(unknown?.exitCode, AmpleFileCliExitCode.notFound, unknown?.stderr);
  // Waiting is the shim's: the host refuses to hold a request open for it.
  const hostWait = await cli(["automations", "wait", "--automation", automationId, "--run", run.runId, "--json"]);
  assert.equal(hostWait?.exitCode, AmpleFileCliExitCode.usage);
  assert.match(hostWait?.stderr ?? "", /runs inside the AmpleFile shim/);
});

test("a run refused at admission says it did not start, and its receipt says so", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-run-refused-"));
  await mkdir(join(sandbox, "agent", "extensions"), { recursive: true });
  await writeFile(join(sandbox, "agent", "extensions", "hold.ts"), `export default function (pi) {
    pi.registerCommand("hold", { description: "Stand in for the Worker", handler: async () => {} });
  }\n`, "utf8");
  let release = () => {};
  const held = new Promise<void>((resolve) => { release = resolve; });
  let stepStarted = false;
  const token = "d".repeat(64);
  const api = await startLocalApi({
    port: 0,
    stateBase: join(sandbox, "state"),
    connectedFolderBase: join(sandbox, "content"),
    loadEnv: false,
    piRuntimeProvider: { async resolveRuntime() { return { agentDir: join(sandbox, "agent") }; } },
    async beforeAgentPrompt(event) {
      if (!event.automation) return;
      stepStarted = true;
      await held;
    },
  });
  const host = new AmpleFileDesktopCliHost({
    stateRoot: join(sandbox, "cli-state"),
    kernel: new AmpleFileCliKernelAdapter(api.kernel),
    version: "1.0.0",
    getActFacade: () => ({ facade: api.actFacade, token }),
  });
  await host.initialize();
  t.after(async () => {
    release();
    await within(host.whenIdle(), 5_000);
    await api.close();
    await rm(sandbox, { recursive: true, force: true });
  });
  const cli = async (argv: string[]) => {
    const request = createAmpleFileCliActRequest({ id: randomUUID(), argv, cwd: sandbox, actToken: token });
    await host.broker.writeActRequest(request);
    await host.processRequest(request.id);
    return { id: request.id, response: await host.broker.readResponse(request.id) };
  };
  const { connectedFolder } = await api.actFacade.createConnectedFolder({ name: "Held" });
  const proposalPath = join(sandbox, "held.amplefile-automation.json");
  await writeFile(proposalPath, JSON.stringify({
    kind: "amplefile.automation-proposal", version: ampleFileAutomationContractVersion, name: "Held", createdBy: "assistant", createdAt: new Date().toISOString(),
    automation: { title: "Held", trigger: { kind: "manual" }, steps: [{ id: "hold", kind: "chat", connectedFolder: connectedFolder.id, message: "/hold" }] },
  }), "utf8");
  const { automationId } = await api.actFacade.automationsEnable({ proposalPath, cwd: sandbox, requestId: "req-enable-held" });

  const first = await cli(["automations", "run", "--automation", automationId, "--json"]);
  assert.equal(first.response.exitCode, 0, first.response.stderr);
  for (let attempt = 0; attempt < 400 && !stepStarted; attempt += 1) await pause(25);
  assert.ok(stepStarted, "the first run is going");

  const second = await cli(["automations", "run", "--automation", automationId, "--json"]);
  assert.equal(second.response.exitCode, 0, second.response.stderr);
  const refused = (JSON.parse(second.response.stdout) as { data: { run: { state: string; outcome?: string; error?: string } } }).data.run;
  assert.equal(refused.state, "settled", "a refused admission is reported as settled, not queued");
  assert.equal(refused.outcome, "skipped");
  assert.match(refused.error ?? "", /already pending or active/);
  const human = await cli(["automations", "run", "--automation", automationId]);
  assert.match(human.response.stdout, /did not start a run: run .* settled skipped\. Another run of this automation is already pending or active\./);
  assert.doesNotMatch(human.response.stdout, /Started automation/);
  const { readFile } = await import("node:fs/promises");
  const receipt = (await readFile(host.receipts.path, "utf8")).trim().split("\n").map((line) => JSON.parse(line) as { requestId?: string; outcome?: string; detail?: string })
    .find((line) => line.requestId === second.id && line.outcome === "ok");
  assert.match(receipt?.detail ?? "", /not started \(skipped\)/);

  // The CLI has already replied, but the first run still owns a Worker turn.
  // Let it finish writing its state before teardown removes the sandbox.
  const { runId } = JSON.parse(first.response.stdout).data.run as { runId: string };
  release();
  await t.waitFor(() => assert.equal(api.automations.runStatus(automationId, runId)?.state, "settled"), { timeout: 20_000 });
});
