import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { createComputerControl } from "../src/local/agent/computer-control.js";

/** A stand-in for the native module: it answers with what `globalThis.computerScript` holds. */
const nativeModule = `
const script = () => globalThis.computerScript;
export const probeComputer = (_config, options) => script().probe(options);
export const setupComputer = (_config, action) => script().setup(action);
export const computerTools = async (config, chat) => ({ tools: [{ name: "find_roots", observe: () => chat.beginObservation()({ state: "ready", detail: "Seen while working.", checkedAt: "" }) }], close: async () => {} });
export const shutdownComputer = async () => { script().shutdowns += 1; };
`;

async function withComputer(body: (computer: ReturnType<typeof createComputerControl>, script: any) => Promise<void>) {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-computer-control-"));
  const modulePath = join(folder, "native.mjs");
  await writeFile(modulePath, nativeModule);
  const script: any = { shutdowns: 0, probe: async () => ({ state: "setup_required", detail: "Allow it.", checkedAt: "", facts: { accessibility: false } }), setup: async () => ({ state: "ready", detail: "Ready.", checkedAt: "" }) };
  (globalThis as any).computerScript = script;
  try {
    await body(createComputerControl({ helperAppPath: join(folder, "Helper.app"), stateRoot: folder }, modulePath), script);
  } finally {
    delete (globalThis as any).computerScript;
    await rm(folder, { recursive: true, force: true });
  }
}

test("Computer Control says it is unchecked until a check runs, then keeps the last check's result", async () => {
  await withComputer(async (computer, script) => {
    assert.equal(computer.status().state, "unknown");
    await computer.shutdown();
    assert.equal(script.shutdowns, 0, "nothing was started, so nothing is stopped");

    const checked = await computer.setup("check");
    assert.deepEqual({ state: checked.state, detail: checked.detail, facts: checked.facts, stale: checked.stale }, { state: "setup_required", detail: "Allow it.", facts: { accessibility: false }, stale: false });
    assert.equal((await computer.setup("request-permissions")).state, "ready");
    assert.equal(computer.status().state, "ready");
    await assert.rejects(computer.setup("install" as any), /Unknown Computer Control setup action/);
  });
});

test("a check that fails leaves no earlier result standing, and a check that started earlier never replaces a later one", async () => {
  await withComputer(async (computer, script) => {
    await computer.setup("request-permissions");
    script.probe = async () => { throw new Error("The helper did not answer."); };
    await assert.rejects(computer.setup("check"), /did not answer/);
    assert.equal(computer.status().state, "unknown");

    let finishSlow!: (status: unknown) => void;
    script.probe = () => new Promise(resolve => { finishSlow = resolve; });
    const slow = computer.setup("check");
    await new Promise(resolve => setTimeout(resolve, 20));
    await computer.setup("request-permissions");
    finishSlow({ state: "unavailable", detail: "Old news.", checkedAt: "" });
    await slow;
    assert.equal(computer.status().state, "ready");
  });
});

test("what a Chat's tools learn while working becomes the status the window reads", async () => {
  await withComputer(async (computer) => {
    const chat = await computer.tools({ cwd: "/somewhere" });
    (chat.tools[0] as any).observe();
    assert.deepEqual({ state: computer.status().state, detail: computer.status().detail }, { state: "ready", detail: "Seen while working." });
  });
});
