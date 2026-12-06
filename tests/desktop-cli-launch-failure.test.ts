import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { chmod, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { type TestContext } from "node:test";

import { desktopCliTest, testCli } from "./support/desktop-cli.js";

const answer = `${JSON.stringify({ ok: true, data: { connectedFolder: null } })}\n`;

/**
 * A stand-in for the AmpleFile executable whose launch ends as FAKE_END says:
 * `exit 1` or `signal` without answering, `answer then exit 1`, or `exit 0`
 * without answering, as a launch that handed its request over does.
 */
const fakeApp = `#!${process.execPath}
const fs = require("node:fs");
const path = require("node:path");
const end = process.env.FAKE_END;
if (end === "stalled") setTimeout(() => process.exit(0), 12000);
if (end === "signal") process.kill(process.pid, "SIGKILL");
const id = process.argv[process.argv.indexOf("--amplefile-cli-request") + 1];
const cli = path.join(process.env.FAKE_STATE, "cli");
if (end === "claimed") {
  fs.mkdirSync(path.join(cli, "claims"), { recursive: true });
  fs.renameSync(path.join(cli, "requests", id + ".json"), path.join(cli, "claims", id + ".json"));
  setTimeout(answerRequest, 10500);
}
if (end === "answer then exit 1") answerRequest();
function answerRequest() {
  const responses = path.join(cli, "responses");
  const response = { protocolVersion: 1, id, exitCode: 0, stdout: ${JSON.stringify(answer)}, stderr: "" };
  fs.writeFileSync(path.join(responses, id + ".tmp"), JSON.stringify(response), { mode: 0o600 });
  fs.renameSync(path.join(responses, id + ".tmp"), path.join(responses, id + ".json"));
}
if (end !== "stalled" && end !== "claimed") process.exit(end === "exit 0" ? 0 : 1);
`;

async function stateFolder(t: TestContext): Promise<string> {
  const state = await mkdtemp(join(tmpdir(), "amplefile-cli-launch-failure-"));
  t.after(() => rm(state, { recursive: true, force: true }));
  await mkdir(join(state, "cli", "requests"), { recursive: true });
  await mkdir(join(state, "cli", "responses"), { recursive: true });
  await writeFile(join(state, "cli", "act-token.json"), JSON.stringify({ version: 1, actToken: "t".repeat(32) }), { mode: 0o600 });
  await writeFile(join(state, "fake-app"), fakeApp, "utf8");
  await chmod(join(state, "fake-app"), 0o755);
  return state;
}

/**
 * Runs the command with a transport wait far longer than the test allows, so
 * a command that waits for it instead of stopping fails here.
 */
async function runCli(state: string, end: string, args: string[], timeoutMs = 600_000): Promise<{ code: number; stdout: string; stderr: string }> {
  const run = new Promise<{ code: number; stdout: string; stderr: string }>((resolveRun) => {
    execFile(testCli!, args, {
      env: { ...process.env, FAKE_STATE: state, FAKE_END: end, AMPLEFILE_CLI_APP: join(state, "fake-app"), AMPLEFILE_CLI_STATE_DIR: state, AMPLEFILE_CLI_TIMEOUT_MS: String(timeoutMs) },
      timeout: 60_000,
    }, (error, stdout, stderr) => resolveRun({ code: error ? Number((error as { code?: number }).code ?? 1) : 0, stdout, stderr }));
  });
  let waited: NodeJS.Timeout | undefined;
  return Promise.race([
    run,
    new Promise<never>((_resolve, reject) => {
      waited = setTimeout(() => reject(new Error("the command kept waiting on an app that had failed")), 20_000);
    }),
  ]).finally(() => clearTimeout(waited));
}

function assertUnavailable(run: { code: number; stdout: string; stderr: string }, message: RegExp): void {
  assert.equal(run.code, 6, run.stderr);
  assert.equal(run.stdout, "");
  const value = JSON.parse(run.stderr) as { ok: boolean; error: { code: string; message: string } };
  assert.equal(value.ok, false);
  assert.equal(value.error.code, "unavailable");
  assert.match(value.error.message, message);
}

test("a command stops at once when the app it started exits non-zero without answering", desktopCliTest, async (t) => {
  const state = await stateFolder(t);
  assertUnavailable(await runCli(state, "exit 1", ["context", "--json"]), /^AmpleFile exited with status 1 before answering CLI request [0-9a-f-]{36}\.$/);
  assertUnavailable(await runCli(state, "signal", ["context", "--json"]), /^AmpleFile was stopped by signal 9 before answering CLI request /);
  // An act may have run before the app failed, so the caller learns how to ask.
  const id = "5a6f0c1e-2b3d-4e5f-8a9b-0c1d2e3f4a5b";
  assertUnavailable(
    await runCli(state, "exit 1", ["files", "mkdir", "--connected-folder", "Inbox", "--path", "Sorted", "--request-id", id, "--json"]),
    new RegExp(`^AmpleFile exited with status 1 before answering act ${id}\\. 'amplefile receipts show --id ${id}' tells whether it ran\\.$`),
  );
  const human = await runCli(state, "exit 1", ["context"]);
  assert.equal(human.code, 6);
  assert.match(human.stderr, /^AmpleFile: AmpleFile exited with status 1 before answering CLI request /);
});

test("an answer the app wrote before it failed is still the answer", desktopCliTest, async (t) => {
  const state = await stateFolder(t);
  const run = await runCli(state, "answer then exit 1", ["context", "--json"]);
  assert.equal(run.code, 0, run.stderr);
  assert.equal(run.stdout, answer);
  assert.equal(run.stderr, "");
});

test("a launch that exits 0 has handed its request over, and the command waits on", desktopCliTest, async (t) => {
  const state = await stateFolder(t);
  const run = await runCli(state, "exit 0", ["context", "--json"], 1_500);
  assert.equal(run.code, 124, run.stderr);
  assert.match(JSON.parse(run.stderr).error.message, /did not answer CLI request [0-9a-f-]{36} within 1500 ms/);
});

test("an app stalled before claiming the request gets a short startup deadline", { skip: process.platform !== "darwin" }, async t => {
  const state = await stateFolder(t);
  const run = await runCli(state, "stalled", ["context", "--json"]);
  assert.equal(run.code, 124, run.stderr);
  assert.match(JSON.parse(run.stderr).error.message, /within 10000 ms.*Open AmpleFile/);
});

test("a request the app claimed can finish after the startup deadline", { skip: process.platform !== "darwin" }, async t => {
  const state = await stateFolder(t);
  const run = await runCli(state, "claimed", ["context", "--json"]);
  assert.equal(run.code, 0, run.stderr);
  assert.equal(run.stdout, answer);
});
