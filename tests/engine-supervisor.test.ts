import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { EngineCallError } from "../src/local/engine/engine-rpc.js";
import { startEngine } from "../src/local/engine/engine-supervisor.js";

const fakeEngine = fileURLToPath(new URL("./fixtures/fake-engine.mjs", import.meta.url));

async function withEngineHome<Result>(body: (home: string, recorded: () => Promise<Array<Record<string, any>>>) => Promise<Result>): Promise<Result> {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-engine-"));
  const recordFile = join(folder, "record.jsonl");
  process.env.FAKE_ENGINE_RECORD = recordFile;
  try {
    return await body(join(folder, "engine"), async () => (await readFile(recordFile, "utf8")).trim().split("\n").map(line => JSON.parse(line)));
  } finally {
    delete process.env.FAKE_ENGINE_RECORD;
    delete process.env.FAKE_ENGINE_FAILS;
    delete process.env.FAKE_ENGINE_SHORT_SESSION;
    delete process.env.FAKE_ENGINE_WRONG_LAUNCH;
    delete process.env.FAKE_ENGINE_WARMING_UP;
    delete process.env.FAKE_ENGINE_NO_TOKEN;
    await rm(folder, { recursive: true, force: true });
  }
}

test("the engine starts on loopback with its own home, a private PATH, reporting off, and provider update checks on", async () => {
  await withEngineHome(async (home, recorded) => {
    const directory = join(home, "userdata");
    await mkdir(directory, { recursive: true });
    await writeFile(join(directory, "settings.json"), JSON.stringify({
      enableProviderUpdateChecks: false,
      continueThreadsAfterServerUpdate: true,
      providerInstances: { codex: { driver: "codex", enabled: true, config: { setupMode: "managed" } } },
      projectSettingsOverrides: { existing: { continueThreadsAfterServerUpdate: true, threadTitleInstructions: "Use short titles." } },
    }));
    const hostPath = process.env.PATH;
    const engine = await startEngine({ entry: fakeEngine, home });
    try {
      assert.match(engine.origin, /^http:\/\/127\.0\.0\.1:\d+$/);
      const settings = JSON.parse(await readFile(join(directory, "settings.json"), "utf8"));
      assert.equal(settings.providerInstances.copilot.driver, "acpRegistry");
      assert.equal(settings.providerInstances.copilot.enabled, true);
      assert.equal(settings.providerInstances.copilot.config.agentId, "github-copilot-cli");
      assert.equal(settings.providerInstances.copilot.config.distribution, "auto");
      assert.equal(settings.providerInstances.copilot.config.commandPath, undefined);
      assert.equal(settings.providerInstances.codex.config.setupMode, "managed");
      const [start] = await recorded();
      if (["darwin", "linux"].includes(process.platform)) assert.deepEqual(start.started.path.split(":").slice(0, 2),
        [join(dirname(fakeEngine), "bin"), join(home, "tools", "pi", "bin")]);
      assert.equal(process.env.PATH, hostPath);
      assert.equal(start.started.home, home);
      assert.equal(start.started.cliState, dirname(home));
      assert.equal(start.started.resumesThreads, false);
      assert.deepEqual(start.started.project, { threadTitleInstructions: "Use short titles." });
      assert.equal(start.started.telemetry, "false");
      assert.deepEqual([start.started.mode, start.started.host, start.started.tailscale, start.started.updates], ["desktop", "127.0.0.1", false, true]);
    } finally {
      await engine.stop();
    }
  });
});

test("the engine is told where the app's tool server is, so it can send each Chat's tool traffic there", async () => {
  await withEngineHome(async (home, recorded) => {
    const engine = await startEngine({ entry: fakeEngine, home, hostTools: { url: "http://127.0.0.1:9/", token: "tool-token" } });
    try {
      const [start] = await recorded();
      assert.deepEqual([start.started.hostTools, start.started.hostToolsToken], ["http://127.0.0.1:9/", "tool-token"]);
    } finally {
      await engine.stop();
    }
  });
});

test("a connection answers calls, acknowledges streamed values, and reports the engine's failures", async () => {
  await withEngineHome(async (home, recorded) => {
    const engine = await startEngine({ entry: fakeEngine, home });
    const rpc = await engine.connect();
    try {
      assert.deepEqual(await rpc.call("server.getConfig"), { tag: "server.getConfig" });

      const values: unknown[] = [];
      assert.equal(await rpc.stream("test.count", {}, value => values.push(value)).done, "counted");
      assert.deepEqual(values, [1, 2]);
      assert.ok((await recorded()).some(entry => entry.acknowledged === "Ack"));

      await assert.rejects(rpc.call("test.never", {}, 50), /did not answer in time/);
      await assert.rejects(rpc.call("test.fails"), error => error instanceof EngineCallError && error.message === "no such thread" && /"message":"no such thread"/.test(error.detail));

      // A value its reader cannot take ends that request; the connection goes on answering.
      await assert.rejects(rpc.stream("test.count", {}, () => { throw new Error("unreadable value"); }).done, /unreadable value/);
      assert.deepEqual(await rpc.call("server.getConfig"), { tag: "server.getConfig" });
    } finally {
      rpc.close();
      await engine.stop();
    }
  });
});

test("stopping ends the engine process, and a call still waiting fails instead of hanging", async () => {
  await withEngineHome(async (home, recorded) => {
    const engine = await startEngine({ entry: fakeEngine, home });
    const rpc = await engine.connect();
    const waiting = rpc.call("test.never");
    const failed = assert.rejects(waiting, /closed the connection/);
    await engine.stop();
    assert.equal(await engine.exited, 0);
    assert.ok((await recorded()).some(entry => entry.stopped));
    await failed;
    assert.equal(rpc.connected, false);
    await assert.rejects(rpc.call("server.getConfig"), /closed the connection/, "a call made after the engine has gone fails at once");
  });
});

test("an engine whose port is open before it serves is waited for", async () => {
  await withEngineHome(async (home, recorded) => {
    process.env.FAKE_ENGINE_WARMING_UP = "1";
    const engine = await startEngine({ entry: fakeEngine, home });
    try {
      const rpc = await engine.connect();
      try { assert.deepEqual(await rpc.call("server.getConfig"), { tag: "server.getConfig" }); }
      finally { rpc.close(); }
    } finally {
      await engine.stop();
    }
  });
});

test("an engine that exits before it is ready fails the start with what it said", async () => {
  await withEngineHome(async home => {
    process.env.FAKE_ENGINE_FAILS = "1";
    await assert.rejects(startEngine({ entry: fakeEngine, home }), /stopped before it was ready.*could not open its database/s);
  });
});

test("an engine that never gives a token fails the start with its reason, and is stopped", async () => {
  await withEngineHome(async (home, recorded) => {
    process.env.FAKE_ENGINE_NO_TOKEN = "1";
    await assert.rejects(startEngine({ entry: fakeEngine, home, readyTimeoutMs: 1_500 }), /^Error: The AmpleFile Engine refused desktop sign-in \(HTTP 401\)\. Restart AmpleFile\.$/);
    assert.ok((await recorded()).some(entry => entry.stopped));
  });
});

test("a different listener at the chosen port never receives the desktop credential", async () => {
  await withEngineHome(async (home, recorded) => {
    process.env.FAKE_ENGINE_WRONG_LAUNCH = "1";
    await assert.rejects(startEngine({ entry: fakeEngine, home, readyTimeoutMs: 1000 }), /did not become ready/);
    assert.ok(!(await recorded()).some(entry => entry.exchange));
  });
});

test("concurrent connections after bearer expiry both receive a working desktop session", async () => {
  await withEngineHome(async home => {
    process.env.FAKE_ENGINE_SHORT_SESSION = "1";
    const engine = await startEngine({ entry: fakeEngine, home });
    try {
      await new Promise(resolve => setTimeout(resolve, 1100));
      const connections = await Promise.all([engine.connect(), engine.connect()]);
      try {
        for (const rpc of connections) assert.deepEqual(await rpc.call("server.getConfig"), { tag: "server.getConfig" });
      } finally { for (const rpc of connections) rpc.close(); }
    } finally { await engine.stop(); }
  });
});
