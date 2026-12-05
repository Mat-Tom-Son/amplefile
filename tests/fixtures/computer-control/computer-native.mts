import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { release, tmpdir } from "node:os";
import { join } from "node:path";
import { createJiti } from "jiti";
const root = await mkdtemp(join(tmpdir(), "amplefile-computer-native-"));
const jiti = createJiti(import.meta.url, { moduleCache: true, fsCache: false });
const computer = await jiti.import<any>(new URL("../../../resources/computer-control/index.ts", import.meta.url).pathname);
let prepared = 0, reservations = 0, repairs = 0;
let preparationWait: Promise<void> | undefined;
const observations: any[] = [];
const config = { stateRoot: root, helperAppPath: join(root, "Missing Helper.app"), repairComputerHelper: async () => { repairs++; throw new Error("Unexpected helper repair"); }, prepareComputerHelper: async () => { prepared++; await preparationWait; throw new Error("Synthetic preparation boundary"); } };
const created: Array<{ tools: any[]; close(): Promise<void> }> = [];
const find = (chat: { tools: any[] }) => chat.tools.find(tool => tool.name === "find_roots");
try {
  const beginObservation = () => { reservations++; return (status: any) => { observations.push(status); }; };
  for (let chat = 0; chat < 2; chat++) {
    const offered = await computer.computerTools(config, { cwd: root, beginObservation });
    created.push(offered);
    assert.equal(offered.tools.length, 8);
    assert.equal(offered.tools.some(tool => tool.name === "browser_navigate"), false);
  }
  assert.notEqual(find(created[0]!).execute, find(created[1]!).execute, "each Chat has its own tools");
  if (process.platform !== "darwin") {
    const unavailable = await find(created[0]!).execute("unsupported", {});
    assert.equal(unavailable.details.error, "unsupported_platform");
    assert.equal((await computer.setupComputer(config, "request-permissions")).state, "unavailable");
  }
  const result = await computer.probeComputer(config, { launch: false });
  assert.equal(prepared, 0, "handing out tools and a non-launching probe never materialize the helper");
  assert.equal(observations.length, 0, "handing out tools cannot claim readiness");
  assert.ok(["unknown", "unavailable"].includes(result.state), JSON.stringify(result));
  await assert.rejects(() => computer.probeComputer({ ...config, stateRoot: join(root, "other") }, { launch: false }), /another AmpleFile profile/);
  if (process.platform === "darwin" && Number.parseInt(release(), 10) >= 23) {
    await assert.rejects(() => computer.probeComputer(config, { launch: true }), /Synthetic preparation boundary/);
    assert.equal(prepared, 1);
    assert.equal(repairs, 0, "a deliberate start checks the immutable helper without entering the repair path");
    const aborted = new AbortController(); aborted.abort();
    await assert.rejects(() => find(created[0]!).execute("cancelled", {}, aborted.signal), /abort/i);
    assert.equal(prepared, 1, "cancelled tools never materialize or launch");
    assert.equal(observations.length, 0, "cancelled tools cannot claim readiness");
    await assert.rejects(() => find(created[0]!).execute("explicit", {}), /Synthetic preparation boundary/);
    assert.equal(prepared, 2, "native execution waits for the verified helper before effects");
    assert.equal(observations.at(-1)?.state, "unavailable", "failed helper verification cannot leave a healthy badge");
    let release!: () => void;
    preparationWait = new Promise<void>(resolve => { release = resolve; });
    const before = reservations;
    const held = find(created[0]!).execute("held", {});
    const rejected = assert.rejects(held, /Synthetic preparation boundary/);
    assert.equal(reservations, before, "starting a tool cannot supersede an explicit Check or another Chat's pending probe");
    release(); await rejected;
    assert.equal(reservations, before + 1, "a preparation failure reserves and publishes its actual observation together");
  }
  console.log("PASS computer wrapper: tools without helper, private native factories, read-only missing-helper probe, immutable host identity");
} finally {
  for (const chat of created) await chat.close();
  await computer.shutdownComputer(config);
  await rm(root, { recursive: true, force: true });
}
