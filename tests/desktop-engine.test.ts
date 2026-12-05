import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { packagedEngine, startDesktopEngine } from "../desktop/src/desktop-engine.js";

test("a packaged app runs the engine in its resources, and runs none when it ships without one", async () => {
  const resources = await mkdtemp(join(tmpdir(), "amplefile-desktop-engine-"));
  try {
    const options = { packaged: true, resourcesPath: resources, userData: join(resources, "state"), environment: { AMPLEFILE_ENGINE: "1" } };
    assert.equal(await packagedEngine(resources), null);
    assert.equal(await startDesktopEngine(options), null);
    await mkdir(join(resources, "engine"));
    await writeFile(join(resources, "engine", "bin.mjs"), "");
    assert.equal(await packagedEngine(resources), null);
    await writeFile(join(resources, "engine", "node"), "");
    assert.deepEqual(await packagedEngine(resources), { entry: join(resources, "engine", "bin.mjs"), nodePath: join(resources, "engine", "node") });
  } finally {
    await rm(resources, { recursive: true, force: true });
  }
});

test("an unpackaged app runs an engine only when asked to", async () => {
  assert.equal(await startDesktopEngine({ packaged: false, resourcesPath: "/nowhere", userData: "/nowhere", environment: {} }), null);
});

test("an engine that will not start is still the app's engine: it says why, and what asks it next gets the reason", async () => {
  const resources = await mkdtemp(join(tmpdir(), "amplefile-desktop-engine-"));
  const warnings: string[] = [];
  try {
    await mkdir(join(resources, "engine"));
    await writeFile(join(resources, "engine", "bin.mjs"), "process.exit(3);\n");
    await symlink(process.execPath, join(resources, "engine", "node"));
    const engine = await startDesktopEngine({ packaged: true, resourcesPath: resources, userData: join(resources, "state") }, message => warnings.push(message));
    assert.ok(engine);
    try {
      assert.match(warnings.join("\n"), /The AmpleFile Engine did not start; it is started again when it is next needed: The AmpleFile Engine stopped before it was ready/);
      await assert.rejects(engine.chats.choices!.list(), /The AmpleFile Engine stopped before it was ready/);
    } finally {
      await engine.stop();
    }
  } finally {
    await rm(resources, { recursive: true, force: true });
  }
});
