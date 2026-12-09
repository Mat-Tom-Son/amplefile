// Run the 0.4.1 monitor against a replacement in a disposable directory.
import assert from "node:assert/strict";
import { copyFile, link, mkdir, readFile, rename } from "node:fs/promises";
import { join, resolve } from "node:path";
import { releaseModules } from "./release-types.mjs";

const [source, oldArchive, bundle, scratch] = process.argv.slice(2).map(path => resolve(path));
const legacy = releaseModules(source);
const { identifyInstalledFile, installedAsarVersion, SystemPackageUpdates } =
  await legacy("desktop/src/system-package-updates.ts");
await mkdir(scratch, { recursive: true, mode: 0o700 });
const watchedFile = join(scratch, "app.asar");
await link(oldArchive, watchedFile);
const oldVersion = installedAsarVersion(watchedFile);
assert.equal(oldVersion, "0.4.1");
const { productVersion } = JSON.parse(await readFile(join(bundle, "manifest.json"), "utf8"));
assert.match(productVersion, /^\d+\.\d+\.\d+$/);
const handoff = [];
const watcher = new SystemPackageUpdates({
  installation: { repositoryFile: join(scratch, "amplefile.repo"), watchedFile },
  automaticChecks: false,
  prepareToRestart: async () => { handoff.push("settle Electron"); },
  relaunch: () => { handoff.push("relaunch"); },
  host: {
    identify: identifyInstalledFile,
    installedVersion: installedAsarVersion,
    currentVersion: () => oldVersion,
    emitStatus() {},
  },
});
watcher.start();
assert.equal((await watcher.check()).phase, "unsupported");
const stage = join(scratch, "next.asar");
await copyFile(join(bundle, "resources/app.asar"), stage);
await rename(stage, watchedFile);
assert.equal((await watcher.check()).phase, "unsupported");
const available = await watcher.check();
assert.equal(available.phase, "ready");
assert.equal(available.availableVersion, productVersion);
assert.equal(available.message, productVersion === oldVersion
  ? "AmpleFile was updated. Restart AmpleFile to use the update."
  : `AmpleFile ${productVersion} was installed. Restart AmpleFile to use it.`);
assert.deepEqual(handoff, []);
await watcher.updateNow();
assert.deepEqual(handoff, ["settle Electron", "relaunch"]);
console.log(JSON.stringify({ oldVersion, version: available.availableVersion, handoff, result: "passed" }));
