import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { chmod, mkdir, mkdtemp, open, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { type TestContext } from "node:test";

import { desktopCliTest, testCli } from "./support/desktop-cli.js";

const answer = `${JSON.stringify({ ok: true, data: { connectedFolder: null } })}\n`;

/**
 * A stand-in for the AmpleFile executable as the first command on a new
 * profile finds it: it becomes the headless host, prints its startup
 * diagnostics on both streams, answers, and is still running when the
 * command returns, as the real host is through its idle grace.
 */
const fakeApp = `#!${process.execPath}
const fs = require("node:fs");
const path = require("node:path");
fs.writeFileSync(path.join(process.env.FAKE_STATE, "app.pid"), String(process.pid));
console.log("AmpleFile: Login shell environment imported 4 variables from /bin/zsh. (346 ms)");
console.error("AmpleFile: a startup warning");
const id = process.argv[process.argv.indexOf("--amplefile-cli-request") + 1];
const responses = path.join(process.env.FAKE_STATE, "cli", "responses");
const response = { protocolVersion: 1, id, exitCode: 0, stdout: ${JSON.stringify(answer)}, stderr: "" };
fs.writeFileSync(path.join(responses, id + ".tmp"), JSON.stringify(response), { mode: 0o600 });
fs.renameSync(path.join(responses, id + ".tmp"), path.join(responses, id + ".json"));
setInterval(() => {}, 1000);
`;

async function stateFolder(t: TestContext): Promise<string> {
  const state = await mkdtemp(join(tmpdir(), "amplefile-cli-launch-output-"));
  t.after(async () => {
    const pid = Number(await readFile(join(state, "app.pid"), "utf8").catch(() => ""));
    if (pid) try { process.kill(pid); } catch { /* already gone */ }
    await rm(state, { recursive: true, force: true });
  });
  await mkdir(join(state, "cli", "requests"), { recursive: true });
  await mkdir(join(state, "cli", "responses"), { recursive: true });
  await writeFile(join(state, "fake-app"), fakeApp, "utf8");
  await chmod(join(state, "fake-app"), 0o755);
  return state;
}

function cliEnvironment(state: string): NodeJS.ProcessEnv {
  return { ...process.env, FAKE_STATE: state, AMPLEFILE_CLI_APP: join(state, "fake-app"), AMPLEFILE_CLI_STATE_DIR: state };
}

test("a command's output written to a file is its answer alone, though the app it starts prints", desktopCliTest, async (t) => {
  const state = await stateFolder(t);
  // `amplefile context --json > out.json 2> err.txt`
  const [out, err] = await Promise.all([open(join(state, "out.json"), "w"), open(join(state, "err.txt"), "w")]);
  try {
    const code = await new Promise<number | null>((resolveExit, rejectExit) => {
      const child = spawn(testCli!, ["context", "--json"], { env: cliEnvironment(state), stdio: ["ignore", out.fd, err.fd] });
      child.once("error", rejectExit);
      child.once("exit", resolveExit);
    });
    assert.equal(code, 0, await readFile(join(state, "err.txt"), "utf8"));
  } finally {
    await Promise.all([out.close(), err.close()]);
  }
  assert.equal(await readFile(join(state, "out.json"), "utf8"), answer);
  assert.equal(await readFile(join(state, "err.txt"), "utf8"), "");
});

test("a command's streams close when it returns, though the app it starts keeps running", desktopCliTest, async (t) => {
  const state = await stateFolder(t);
  // The caller reads both streams to their end, as a script or an agent's
  // shell tool does; a stream the app still held would keep it waiting.
  const run = new Promise<{ code: number; stdout: string; stderr: string }>((resolveRun) => {
    execFile(testCli!, ["context", "--json"], { env: cliEnvironment(state) }, (error, stdout, stderr) => {
      resolveRun({ code: error ? Number((error as { code?: number }).code ?? 1) : 0, stdout, stderr });
    });
  });
  let held: NodeJS.Timeout | undefined;
  const result = await Promise.race([
    run,
    new Promise<never>((_resolve, reject) => {
      held = setTimeout(() => reject(new Error("the command's streams stayed open while the app it started ran")), 20_000);
    }),
  ]).finally(() => clearTimeout(held));

  assert.equal(result.code, 0, result.stderr);
  assert.equal(result.stdout, answer);
  assert.equal(result.stderr, "");
  assert.deepEqual(JSON.parse(result.stdout), { ok: true, data: { connectedFolder: null } });
});
