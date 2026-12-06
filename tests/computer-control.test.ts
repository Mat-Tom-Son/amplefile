import assert from "node:assert/strict";
import test from "node:test";

import { createComputerControl, type NativeComputer } from "../src/local/computer-control/index.js";
import { createComputerSession } from "../src/local/computer-control/session.js";
import { ResourceScheduler } from "../src/local/computer-control/state.js";
import type { ComputerHelper } from "../src/local/computer-control/helper.js";
import { parseLookResponse } from "../src/local/computer-control/outline.js";
import type { ComputerControlStatus } from "../src/shared/computer-control.js";

/** A stand-in for the computer: it answers with what `script` holds. */
function withComputer() {
  const script = {
    shutdowns: 0,
    probe: async (): Promise<ComputerControlStatus> => ({ state: "setup_required", detail: "Allow it.", checkedAt: "", facts: { accessibility: false } }),
    setup: async (): Promise<ComputerControlStatus> => ({ state: "ready", detail: "Ready.", checkedAt: "" }),
  };
  const native: NativeComputer = {
    probe: () => script.probe(),
    setup: () => script.setup(),
    tools: (chat) => ({ tools: [{ name: "find_roots", description: "", parameters: {}, execute: async () => { chat.observe()({ state: "ready", detail: "Seen while working.", checkedAt: "" }); return { content: [] }; } }], close: async () => {} }),
    shutdown: async () => { script.shutdowns += 1; },
  };
  return { computer: createComputerControl({ helperAppPath: "/nowhere/Helper.app", stateRoot: "/nowhere" }, native), script };
}

test("Computer Control says it is unchecked until a check runs, then keeps the last check's result", async () => {
  const { computer, script } = withComputer();
  assert.equal(computer.status().state, "unknown");
  await computer.shutdown();
  assert.equal(script.shutdowns, 0, "nothing was started, so nothing is stopped");

  const checked = await computer.setup("check");
  assert.deepEqual({ state: checked.state, detail: checked.detail, facts: checked.facts, stale: checked.stale }, { state: "setup_required", detail: "Allow it.", facts: { accessibility: false }, stale: false });
  assert.equal((await computer.setup("request-permissions")).state, "ready");
  assert.equal(computer.status().state, "ready");
  await assert.rejects(computer.setup("install" as any), /Unknown Computer Control setup action/);
  await computer.shutdown();
  assert.equal(script.shutdowns, 1);
});

test("a check that fails leaves no earlier result standing, and a check that started earlier never replaces a later one", async () => {
  const { computer, script } = withComputer();
  await computer.setup("request-permissions");
  script.probe = async () => { throw new Error("The helper did not answer."); };
  await assert.rejects(computer.setup("check"), /did not answer/);
  assert.equal(computer.status().state, "unknown");

  let finishSlow!: (status: ComputerControlStatus) => void;
  script.probe = () => new Promise(resolve => { finishSlow = resolve; });
  const slow = computer.setup("check");
  await new Promise(resolve => setTimeout(resolve, 20));
  await computer.setup("request-permissions");
  finishSlow({ state: "unavailable", detail: "Old news.", checkedAt: "" });
  await slow;
  assert.equal(computer.status().state, "ready");
});

test("what a Chat's tools learn while working becomes the status the window reads", async () => {
  const { computer } = withComputer();
  const chat = await computer.tools({ cwd: "/somewhere" });
  await chat.tools[0]!.execute({}, { cwd: "/somewhere", signal: new AbortController().signal });
  assert.deepEqual({ state: computer.status().state, detail: computer.status().detail }, { state: "ready", detail: "Seen while working." });
});

function windowSession(t: test.TestContext) {
  const window = (id: number) => ({
    pid: 22, appName: "Editor", kind: "window", title: "Untitled", windowId: id, windowRef: `w${id}`,
    framePoints: { x: 0, y: 0, w: 100, h: 100 }, metadata: {},
  });
  const desktop = { windows: [window(1), window(2)], presses: 0, refuseSecond: false };
  const helper = {
    ensureProtocol: async () => ({ pid: 42 }),
    checkPermissions: async () => ({ accessibility: true, screenRecording: true }),
    listRoots: async () => desktop.windows,
    look: async () => parseLookResponse({ lookId: "look", outline: { ref: "button", role: "AXButton", title: "Add", canPress: true } }),
    act: async () => {
      if (desktop.refuseSecond && desktop.presses === 1) throw new Error("The button disappeared.");
      desktop.presses++;
      return { outcome: "worked", performed: { delivery: "ax" } };
    },
  };
  const session = createComputerSession(helper as unknown as ComputerHelper, new ResourceScheduler());
  t.after(() => session.close());
  const ask = async (tool: string, args: object) => (await session.execute(tool, args)).content.map(part => part.type === "text" ? part.text : "").join("\n");
  return { desktop, ask };
}

test("a closed document's root cannot select another document with the same title", async t => {
  const { desktop, ask } = windowSession(t);
  const roots = await ask("find_roots", {});
  const ref = roots.match(/@r\d+(?= window .*windowId 1,)/)![0];
  desktop.windows.shift();
  await assert.rejects(ask("observe_ui", { root: ref }), /stale.*find_roots/);
  const remaining = (await ask("find_roots", {})).match(/@r\d+(?= window )/)![0];
  assert.match(await ask("observe_ui", { root: remaining }), /AXButton/);
});

test("a UI batch validates every ref before acting and reports earlier effects on a native failure", async t => {
  const { desktop, ask } = windowSession(t);
  const root = (await ask("find_roots", {})).match(/@r\d+(?= window )/)![0];
  const observation = await ask("observe_ui", { root });
  const stateId = observation.match(/stateId ([a-f0-9-]+)/)![1];
  const press = { action: "press", ref: "@e1" };
  await assert.rejects(ask("act_ui", { stateId, actions: [press, { ...press, ref: "@e99" }] }), /Outline ref '@e99' is stale/);
  assert.equal(desktop.presses, 0);
  desktop.refuseSecond = true;
  const result = await ask("act_ui", { stateId, actions: [press, press, press] });
  assert.equal(desktop.presses, 1);
  assert.match(result, /stopped at action 2 of 3/);
  assert.match(result, /1 worked/);
  assert.match(result, /button disappeared/);
});
