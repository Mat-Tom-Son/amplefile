import test from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { createComputerControl } from "../src/local/computer-control/index.js";
import type { SharedScreenAction, ComputerHostFacilities, SharedScreenObservation } from "../src/shared/computer-session.js";

test("Engine Chat tools use a genuine shared-screen target without an accessible window", { skip: process.platform !== "linux" }, async () => {
  const computer = createComputerControl({ helperAppPath: "/missing", stateRoot: "/tmp" });
  const target = randomUUID();
  const sent: SharedScreenAction[][] = [];
  let calls = 0;
  const observe = (): SharedScreenObservation => ({ targetId: target, observationId: randomUUID(), kind: "shared_screen",
    frame: { width: 100, height: 80, capturedAtMs: Date.now(), sha256: "a".repeat(64) },
    inputAvailable: true, image: { mimeType: "image/png", data: "fixture" } });
  const backend: ComputerHostFacilities = {
    releaseSharedScreenSession: async () => {},
    listSharedScreens: async () => [{ id: target, title: "Shared screen", kind: "shared_screen" }],
    observeSharedScreen: async () => { calls++; return observe(); },
    actOnSharedScreen: async (_target, _observation, actions) => { sent.push(actions); return { ...observe(), inputSent: true, actionCount: actions.length }; },
  };
  async function session() {
    const chat = await computer.tools({ cwd: "/tmp", sharedScreens: backend });
    return { call: (name: string, args: any) => chat.tools.find(tool => tool.name === name)!.execute(args, { cwd: "/tmp", signal: new AbortController().signal }),
      close: () => chat.close() };
  }
  const a = await session(), b = await session();
  try {
    assert.equal(calls, 0, "factory/catalog loading is inert");
    const found = await a.call("find_roots", {});
    const root = found.details.windows[0];
    assert.equal(root.kind, "shared_screen"); assert.equal("pid" in root, false); assert.equal("windowId" in root, false);
    await assert.rejects(a.call("observe_ui", { root: root.windowRef, mode: "semantic" }), /visual-only/);
    const observed = await a.call("observe_ui", { root: root.windowRef, mode: "visual" });
    assert.equal(observed.content[1].type, "image");
    const stateId = observed.details.stateId;
    await assert.rejects(b.call("act_ui", { stateId, actions: [{ action: "click", x: 20, y: 20 }] }), /state is unavailable/);
    await assert.rejects(a.call("act_ui", { stateId, actions: [{ action: "click", x: 20, y: 20 }, { action: "press", ref: "@e1" }] }), /accessibility refs/);
    assert.equal(sent.length, 0, "a later invalid action cannot admit an earlier click");
    const acted = await a.call("act_ui", { stateId, actions: [{ action: "click", x: 20, y: 20, clickCount: 2 },
      { action: "typeText", text: "hello" }, { action: "scroll", scrollY: 120 }] });
    assert.deepEqual(sent[0], [{ action: "click", x: 20, y: 20, count: 2, button: undefined },
      { action: "typeText", text: "hello" }, { action: "scroll", x: 20, y: 20, scrollX: 0, scrollY: 120 }]);
    await assert.rejects(a.call("act_ui", { stateId, actions: [{ action: "click", x: 20, y: 20 }] }), /stale/);
    assert.notEqual(acted.details.stateId, stateId);
    await assert.rejects(a.call("search_ui", { stateId: acted.details.stateId, text: "hello" }), /no semantic UI tree/);
    await a.close();
    await assert.rejects(a.call("observe_ui", { root: root.windowRef }), /abort/i);
    assert.equal((await b.call("find_roots", { kind: "shared_screen" })).details.windows.length, 1);
  } finally { await a.close(); await b.close(); await computer.shutdown(); }
});
