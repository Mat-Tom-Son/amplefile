import assert from "node:assert/strict";
import test from "node:test";

import { EngineLink } from "../src/local/engine/engine-chats.js";
import type { EngineRpc } from "../src/local/engine/engine-rpc.js";
import type { RunningEngine } from "../src/local/engine/engine-supervisor.js";

/** Engines that can be ended and connections that can be dropped, counting what the link asks of them. */
function engines() {
  const log: string[] = [];
  const running: Array<{ end: () => void; connections: Array<{ drop: () => void }> }> = [];
  let failing = false;
  const start = async (): Promise<RunningEngine> => {
    log.push("start");
    if (failing) throw new Error("The engine will not start.");
    let end!: () => void;
    const exited = new Promise<number | null>(resolve => { end = () => resolve(0); });
    const connections: Array<{ drop: () => void }> = [];
    const number = running.length + 1;
    running.push({ end, connections });
    return {
      origin: `http://engine-${number}`, exited, stop: async () => { log.push("stop"); end(); },
      connect: async () => {
        log.push("connect");
        let connected = true;
        connections.push({ drop: () => { connected = false; } });
        return {
          get connected() { return connected; },
          call: async (tag: string) => `${tag} on engine ${number}`,
          stream: (tag: string) => ({ done: Promise.resolve(`${tag} on engine ${number}`), cancel() {} }),
          close() { log.push("close"); },
        } as unknown as EngineRpc;
      },
    };
  };
  return { log, running, start, fail: (value: boolean) => { failing = value; } };
}

test("the engine is started and told its settings once, and one connection serves every request", async () => {
  const { log, start } = engines();
  const link = new EngineLink(start, async () => { log.push("configure"); }, () => {});
  await link.ready();
  assert.equal(await link.call("a"), "a on engine 1");
  assert.equal(await link.stream("b", {}, () => {}).done, "b on engine 1");
  assert.deepEqual(log, ["start", "connect", "configure"]);
  await link.close();
  assert.deepEqual(log.slice(3), ["close", "stop"]);
});

test("a dropped connection is opened again on the same engine, without telling it its settings twice", async () => {
  const { log, running, start } = engines();
  const link = new EngineLink(start, async () => { log.push("configure"); }, () => {});
  await link.ready();
  running[0]!.connections[0]!.drop();
  assert.equal(await link.call("a"), "a on engine 1");
  assert.deepEqual(log, ["start", "connect", "configure", "connect"]);
});

test("a turn reconnects to its original Engine and ends when that process exits", async () => {
  const { running, start } = engines();
  const link = new EngineLink(start, async () => {}, () => {});
  const turn = await link.bindTurn();
  running[0]!.connections[0]!.drop();
  assert.equal(await (await turn.reconnect()).call("status"), "status on engine 1");
  running[0]!.end();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(await link.call("new"), "new on engine 2");
  await assert.rejects(turn.reconnect(), /stopped during this turn/);
  await link.close();
});

test("an engine that ended is started again for the next request and told its settings again", async () => {
  const { log, running, start } = engines();
  const warnings: string[] = [];
  const link = new EngineLink(start, async () => { log.push("configure"); }, message => warnings.push(message));
  await link.ready();
  running[0]!.connections[0]!.drop();
  running[0]!.end();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(await Promise.all([link.call("a"), link.call("b")]), ["a on engine 2", "b on engine 2"], "requests made together share one restart");
  assert.deepEqual(log, ["start", "connect", "configure", "start", "connect", "configure"]);
  assert.deepEqual(warnings, ["The AmpleFile Engine stopped; starting it again."]);
});

test("an engine that will not start fails each request with the reason, and is not started again for every one", async () => {
  const { log, start, fail } = engines();
  fail(true);
  const link = new EngineLink(start, async () => {}, () => {});
  await assert.rejects(link.call("a"), /will not start/);
  await assert.rejects(link.stream("b", {}, () => {}).done, /will not start/);
  assert.deepEqual(log, ["start"]);
});

test("a request cancelled before the connection opened is never made", async () => {
  const { start } = engines();
  const asked: string[] = [];
  const slow = async () => {
    const engine = await start();
    return { ...engine, connect: async () => {
      const rpc = await engine.connect();
      return { connected: true, call: rpc.call, stream: (tag: string) => { asked.push(tag); return { done: Promise.resolve(), cancel() {} }; }, close() {} } as unknown as EngineRpc;
    } };
  };
  const link = new EngineLink(slow, async () => {}, () => {});
  link.stream("watch", {}, () => {}).cancel();
  await link.ready();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(asked, []);
});

test("a surviving process retries configuration after its first connection fails to configure", async () => {
  const { start, running } = engines();
  let fail = true;
  let ready = false;
  const link = new EngineLink(start, async () => {
    if (fail) throw new Error("Configuration failed.");
    ready = true;
  });
  try {
    await assert.rejects(link.ready(), /Configuration failed/);
    fail = false;
    assert.equal(await link.call("status"), "status on engine 1");
    assert.equal(ready, true);
    assert.equal(running.length, 1);
  } finally { await link.close(); }
});

test("Quit disconnects a cold engine still waiting for readiness and stops its process", { timeout: 2000 }, async () => {
  const { log, start } = engines();
  const waiting = Promise.withResolvers<void>();
  const disconnected = Promise.withResolvers<void>();
  const link = new EngineLink(async () => {
    const engine = await start();
    return { ...engine, connect: async () => {
      const rpc = await engine.connect();
      return { ...rpc, close() { disconnected.resolve(); rpc.close(); } } as EngineRpc;
    } };
  }, async () => {
    waiting.resolve();
    await disconnected.promise;
    throw new Error("connection closed during setup");
  });
  const ready = assert.rejects(link.ready(), /closed during setup/);
  await waiting.promise;
  await link.close();
  await ready;
  assert.equal(log.at(-1), "stop");
});
