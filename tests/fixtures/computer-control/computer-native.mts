import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { release, tmpdir } from "node:os";
import { join } from "node:path";
import { createComputerControl } from "../../../src/local/computer-control/index.js";

const root = await mkdtemp(join(tmpdir(), "amplefile-computer-native-"));
let prepared = 0, repairs = 0;
const config = {
  stateRoot: root,
  helperAppPath: join(root, "Missing Helper.app"),
  repairComputerHelper: async () => { repairs++; throw new Error("Unexpected helper repair"); },
  prepareComputerHelper: async () => { prepared++; throw new Error("Synthetic preparation boundary"); },
};
const computer = createComputerControl(config);
const created: Array<{ tools: any[]; close(): Promise<void> }> = [];
const find = (chat: { tools: any[] }) => chat.tools.find(tool => tool.name === "find_roots");
const call = (chat: { tools: any[] }, signal = new AbortController().signal) => find(chat).execute({}, { cwd: root, signal });
try {
  for (let chat = 0; chat < 2; chat++) {
    const offered = await computer.tools({ cwd: root });
    created.push(offered);
    assert.deepEqual(offered.tools.map(tool => tool.name), ["find_roots", "observe_ui", "search_ui", "expand_ui", "inspect_ui", "act_ui", "read_text", "wait_for"]);
  }
  assert.notEqual(find(created[0]!).execute, find(created[1]!).execute, "each Chat has its own tools");
  if (process.platform !== "darwin") {
    const unavailable = await call(created[0]!);
    assert.equal(unavailable.details.error, "unsupported_platform");
    assert.equal((await computer.setup("request-permissions")).state, "unavailable");
  }
  const result = await computer.setup("check");
  assert.equal(prepared, 0, "handing out tools and a plain check never put the helper in place");
  assert.ok(["unknown", "unavailable"].includes(result.state), JSON.stringify(result));
  await assert.rejects(() => createComputerControl({ ...config, stateRoot: join(root, "other") }).setup("check"), /another AmpleFile profile/);
  if (process.platform === "darwin" && Number.parseInt(release(), 10) >= 23) {
    await assert.rejects(() => computer.setup("start-check"), /Synthetic preparation boundary/);
    assert.equal(prepared, 1);
    assert.equal(repairs, 0, "a deliberate start checks the helper without entering the repair path");
    const aborted = new AbortController(); aborted.abort();
    await assert.rejects(() => call(created[0]!, aborted.signal), /abort/i);
    assert.equal(prepared, 1, "cancelled tools never put the helper in place or launch it");
    await assert.rejects(() => call(created[0]!), /Synthetic preparation boundary/);
    assert.equal(prepared, 2, "a tool waits for the verified helper before any effect");
    assert.equal(computer.status().state, "unavailable", "a failed helper verification cannot leave a healthy status");
  }
  console.log("PASS computer wrapper: tools without a helper, one session per Chat, a read-only probe of a missing helper, one helper identity per process");
} finally {
  for (const chat of created) await chat.close();
  await computer.shutdown();
  await rm(root, { recursive: true, force: true });
}
