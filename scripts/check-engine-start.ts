// Exercise the same authenticated readiness handshake as the app, on the Node we ship.
import { constants, cpSync, existsSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { startEngine } from "../src/local/engine/engine-supervisor.js";

const scratch = realpathSync(mkdtempSync(join(tmpdir(), "amplefile-engine-start-")));
try {
  for (let parent = scratch; ; parent = dirname(parent)) {
    if (existsSync(join(parent, "node_modules"))) throw new Error(`Isolated Engine check found node_modules in ${parent}`);
    if (parent === dirname(parent)) break;
  }
  const payload = join(scratch, "engine");
  cpSync(resolve(process.argv[2] ?? "out/engine/package"), payload, { recursive: true, mode: constants.COPYFILE_FICLONE });
  const engine = await startEngine({
    entry: join(payload, "bin.mjs"), nodePath: join(payload, "node"), home: join(scratch, "state"),
  }, { HOME: scratch, PATH: payload, TMPDIR: scratch, NODE_OPTIONS: "--no-global-search-paths" });
  await engine.stop();
  console.log("Isolated AmpleFile Engine reached authenticated desktop readiness.");
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
