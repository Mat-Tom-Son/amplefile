// Exercise the same authenticated readiness handshake as the app, on the Node we ship.
import { execFileSync } from "node:child_process";
import { constants, cpSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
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
  const npm = JSON.parse(readFileSync(join(payload, "lib/node_modules/npm/package.json"), "utf8"));
  const options = { cwd: scratch, env: { HOME: scratch, PATH: "/usr/bin:/bin" }, encoding: "utf8" as const };
  for (const command of ["npm", "npx"]) {
    const version = execFileSync(join(payload, "bin", command), ["--version"], options).trim();
    if (version !== npm.version) throw new Error(`The Engine's ${command} did not report npm ${npm.version}.`);
  }
  writeFileSync(join(scratch, ".npmrc"), "fetch-retries=7\n");
  if (execFileSync(join(payload, "bin/npm"), ["config", "get", "fetch-retries"], options).trim() !== "7") {
    throw new Error("The Engine's npm did not load the test user's .npmrc.");
  }
  const engine = await startEngine({
    entry: join(payload, "bin.mjs"), nodePath: join(payload, "node"), home: join(scratch, "state"),
  }, { HOME: scratch, PATH: payload, TMPDIR: scratch, NODE_OPTIONS: "--no-global-search-paths" });
  await engine.stop();
  console.log("Isolated AmpleFile Engine reached authenticated desktop readiness.");
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
