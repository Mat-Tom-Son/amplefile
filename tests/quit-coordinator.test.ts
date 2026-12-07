import assert from "node:assert/strict";
import test from "node:test";

import { GracefulQuitCoordinator } from "../desktop/src/quit-coordinator.js";

function nativeEvent() {
  return { defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
}

function desktop() {
  const services = { api: true, engine: true, actToken: true };
  const windows = new Set(["file manager", "popover"]);
  const drained = Promise.withResolvers<void>();
  const exiting = Promise.withResolvers<void>();
  let exits = 0;
  let drains = 0;
  const coordinator = new GracefulQuitCoordinator({
    installOnQuit: async () => false,
    shutdown: async () => {
      drains++;
      // A live renderer can reopen its event stream and keep API close waiting.
      assert.equal(windows.size, 0);
      services.api = services.engine = services.actToken = false;
      await drained.promise;
    },
    exit() { exits++; exiting.resolve(); },
    onError: assert.fail,
  });
  function quit(veto?: "before-quit" | "close" | "beforeunload") {
    const before = nativeEvent();
    coordinator.beforeQuit(before);
    if (veto === "before-quit") before.preventDefault();
    if (before.defaultPrevented) return;
    for (const window of windows) {
      const close = nativeEvent();
      coordinator.observeVeto(close);
      if (veto === "close") close.preventDefault();
      if (close.defaultPrevented) return;
      if (veto === "beforeunload") {
        coordinator.observeVeto(nativeEvent(), true);
        return;
      }
      windows.delete(window);
    }
    const will = nativeEvent();
    coordinator.willQuit(will);
    assert.ok(will.defaultPrevented, "wait for accepted work and journals to drain");
  }
  return { coordinator, windows, services, quit, drained, exiting, exits: () => exits, drains: () => drains };
}

test("native Quit closes every window before teardown and requests exit exactly once", async () => {
  const app = desktop();
  app.quit();
  assert.equal(app.windows.size, 0);
  app.quit();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(app.drains(), 1);
  assert.deepEqual(app.services, { api: false, engine: false, actToken: false });
  assert.equal(app.exits(), 0);
  app.drained.resolve();
  await app.exiting.promise;
  app.coordinator.exit();
  assert.equal(app.exits(), 1);
});

for (const veto of ["before-quit", "close", "beforeunload"] as const) {
  test(`a ${veto} veto leaves the window, API, engine and act token serving until the next Quit`, async () => {
    const app = desktop();
    app.quit(veto);
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(app.coordinator.quitting, false);
    assert.equal(app.windows.size, 2);
    assert.deepEqual(app.services, { api: true, engine: true, actToken: true });
    assert.equal(app.drains(), 0);
    assert.equal(app.exits(), 0);
    app.quit();
    app.drained.resolve();
    await app.exiting.promise;
    assert.equal(app.exits(), 1);
  });
}

test("an already staged update owns termination after one shared shutdown", async () => {
  let drains = 0;
  let exits = 0;
  const handedOff = Promise.withResolvers<void>();
  const coordinator = new GracefulQuitCoordinator({
    installOnQuit: async () => {
      await coordinator.prepareForUpdate();
      const before = nativeEvent();
      coordinator.beforeQuit(before);
      const will = nativeEvent();
      coordinator.willQuit(will);
      assert.equal(before.defaultPrevented || will.defaultPrevented, false);
      handedOff.resolve();
      return true;
    },
    shutdown: async () => { drains++; },
    exit: () => { exits++; },
    onError: assert.fail,
  });
  coordinator.beforeQuit(nativeEvent());
  coordinator.willQuit(nativeEvent());
  await handedOff.promise;
  assert.equal(drains, 1);
  assert.equal(exits, 0);
});

test("cleanup failure after the windows have closed still exits", async () => {
  const exited = Promise.withResolvers<void>();
  const failure = new Error("cleanup failed");
  const errors: unknown[] = [];
  const coordinator = new GracefulQuitCoordinator({
    installOnQuit: async () => false, shutdown: async () => { throw failure; },
    onError: error => errors.push(error), exit: exited.resolve,
  });
  coordinator.willQuit(nativeEvent());
  await exited.promise;
  assert.deepEqual(errors, [failure]);
});
