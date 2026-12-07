import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, posix, win32 } from "node:path";
import { test } from "node:test";

import {
  createLocalDevelopmentApiOptions,
  loadLocalEnvironmentFile,
  localDevelopmentServices,
  localDevelopmentStateRoot,
} from "../src/local/server-dev-options.js";

test("local development defaults to dedicated state on every supported platform family", () => {
  const windowsAppData = "C:\\Users\\developer\\AppData\\Roaming";
  const windowsRoot = localDevelopmentStateRoot({
    environment: { APPDATA: windowsAppData },
    platform: "win32",
    homeDirectory: "C:\\Users\\developer",
    currentDirectory: "C:\\source\\amplefile",
  });
  assert.equal(windowsRoot, win32.join(windowsAppData, "AmpleFile Development"));
  assert.notEqual(
    windowsRoot.toLowerCase(),
    win32.join(windowsAppData, "amplefile").toLowerCase(),
  );

  const macRoot = localDevelopmentStateRoot({
    environment: {},
    platform: "darwin",
    homeDirectory: "/Users/developer",
    currentDirectory: "/source/amplefile",
  });
  assert.equal(macRoot, "/Users/developer/Library/Application Support/AmpleFile Development");
  assert.notEqual(macRoot, "/Users/developer/Library/Application Support/AmpleFile");

  const linuxRoot = localDevelopmentStateRoot({
    environment: { XDG_CONFIG_HOME: "/var/tmp/developer-config" },
    platform: "linux",
    homeDirectory: "/home/developer",
    currentDirectory: "/source/amplefile",
  });
  assert.equal(linuxRoot, "/var/tmp/developer-config/AmpleFile Development");
  assert.notEqual(linuxRoot, "/var/tmp/developer-config/amplefile");
});

test("local development keeps AMPLEFILE_STATE_DIR as an explicit override", () => {
  const options = createLocalDevelopmentApiOptions({
    environment: {
      AMPLEFILE_LOCAL_API_PORT: "5432",
      AMPLEFILE_STATE_DIR: "  fixtures/dev-state  ",
    },
    platform: "linux",
    homeDirectory: "/home/developer",
    currentDirectory: "/source/amplefile",
  });

  assert.deepEqual(options, {
    appMode: "dev",
    port: 5432,
    stateBase: posix.resolve("/source/amplefile", "fixtures/dev-state"),
  });
});

test("local development loads .env before resolving its state and port", async () => {
  const sandbox = await mkdtemp(join(tmpdir(), "amplefile-dev-env-"));
  const envPath = join(sandbox, ".env");
  const environment: Record<string, string | undefined> = {};
  try {
    await writeFile(envPath, [
      "AMPLEFILE_LOCAL_API_PORT=5433",
      "AMPLEFILE_STATE_DIR='fixtures/from-dot-env'",
      "AMPLEFILE_LOCAL_API_PORT=6000",
      "",
    ].join("\n"), "utf8");
    loadLocalEnvironmentFile(envPath, environment);
    assert.deepEqual(createLocalDevelopmentApiOptions({
      environment,
      platform: "linux",
      homeDirectory: "/home/developer",
      currentDirectory: "/source/amplefile",
    }), {
      appMode: "dev",
      port: 5433,
      stateBase: "/source/amplefile/fixtures/from-dot-env",
    });
  } finally {
    await rm(sandbox, { recursive: true, force: true });
  }
});

test("local development keeps the API, Engine and Computer Control in the selected profile", async t => {
  const home = await mkdtemp(join(tmpdir(), "amplefile-dev-profile-"));
  t.after(() => rm(home, { recursive: true, force: true }));
  const installed = join(home, "Library", "Application Support", "AmpleFile");
  await mkdir(installed, { recursive: true });
  const options = { platform: "darwin" as const, homeDirectory: home, environment: {} };
  const { api, engineHome, computerControlRoot } = await localDevelopmentServices(options);
  assert.equal(api.stateBase, join(home, "Library", "Application Support", "AmpleFile Development"));
  assert.equal(engineHome, join(api.stateBase, "engine"));
  assert.equal(computerControlRoot, join(api.stateBase, "assistant-tools"));
  await assert.rejects(localDevelopmentServices({ ...options, environment: { AMPLEFILE_STATE_DIR: installed } }), /separate from the installed/);
  const fixture = join(home, "fixture");
  await mkdir(fixture);
  for (const directory of ["engine", "assistant-tools"]) {
    const link = join(fixture, directory);
    await symlink(installed, link);
    await assert.rejects(localDevelopmentServices({ ...options, environment: { AMPLEFILE_STATE_DIR: fixture } }), /separate from the installed/);
    await rm(link);
  }
});
