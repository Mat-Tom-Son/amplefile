import assert from "node:assert/strict";
import { test } from "node:test";

import { piModelProviderConnected, settlePiModelAvailability } from "../src/local/agent/pi-runtime-config.js";

/** A model runtime whose snapshot a later full pass overwrites in every round. */
function overwrittenRuntime() {
  let refreshes = 0;
  return {
    refreshes: () => refreshes,
    runtime: {
      getProviders: () => [{ id: "late-provider" }],
      refresh: async () => { refreshes++; },
      hasConfiguredAuth: () => false,
      checkAuth: async (id: string) => id === "late-provider" ? { type: "api_key" } : undefined,
    },
  };
}

test("an availability snapshot that never settles is reported, and the provider is then asked directly", async (t) => {
  const warnings: string[] = [];
  const warn = console.warn;
  console.warn = (message: string) => { warnings.push(message); };
  t.after(() => { console.warn = warn; });
  const { runtime, refreshes } = overwrittenRuntime();
  const settled = await settlePiModelAvailability(runtime as never, 3);
  assert.equal(settled, false);
  assert.equal(refreshes(), 3, "three rounds, then it stops");
  assert.equal(warnings.length, 1, "one warning");
  assert.equal(await piModelProviderConnected(runtime as never, "late-provider"), true, "the model's provider is checked directly");
  assert.equal(await piModelProviderConnected(runtime as never, "other"), false);
});

test("a settled snapshot is trusted as it is", async () => {
  const runtime = {
    getProviders: () => [{ id: "a" }],
    refresh: async () => undefined,
    hasConfiguredAuth: (id: string) => id === "a",
    checkAuth: async () => { throw new Error("not asked"); },
  };
  assert.equal(await settlePiModelAvailability(runtime as never, 3), true);
  assert.equal(await piModelProviderConnected(runtime as never, "a"), true);
  assert.equal(await piModelProviderConnected(runtime as never, "b"), false, "no direct check once the snapshot is settled");
});
