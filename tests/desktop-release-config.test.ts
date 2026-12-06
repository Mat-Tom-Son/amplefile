import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import macUpdate from "../scripts/mac-update-metadata.cjs";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));

test("the Mac app ships the AmpleFile Engine with its own Node, and the app's program never acts as Node", () => {
  const builder = createRequire(import.meta.url)(join(rootDir, "electron-builder.desktop.cjs"));
  assert.deepEqual(builder.mac.extraResources.find((entry: { to: string }) => entry.to === "engine"), { from: "out/engine/package", to: "engine" });
  assert.equal(builder.electronFuses.runAsNode, false);
});

test("Electron Builder copies the Engine's runtime node_modules into Resources", async t => {
  const require = createRequire(import.meta.url);
  const builder = require(join(rootDir, "electron-builder.desktop.cjs"));
  const { getFileMatchers, copyFiles } = require("app-builder-lib/out/fileMatcher.js");
  const root = await mkdtemp(join(tmpdir(), "amplefile-engine-builder-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const source = join(root, "out/engine/package");
  const resources = join(root, "Resources");
  const nested = "node_modules/@scope/example/node_modules/helper";
  await mkdir(join(source, nested), { recursive: true });
  await writeFile(join(source, "bin.mjs"), "entry");
  await writeFile(join(source, nested, "index.js"), "dependency");
  const npmFiles = ["bin/npm", "bin/npx", "LICENSE-npm", "lib/node_modules/npm/bin/npm-cli.js",
    "lib/node_modules/npm/node_modules/@npmcli/config/lib/index.js"];
  for (const file of npmFiles) {
    await mkdir(dirname(join(source, file)), { recursive: true });
    await writeFile(join(source, file), file);
  }
  const matchers = getFileMatchers(builder, "extraResources", resources, {
    defaultSrc: root, customBuildOptions: builder.mac, macroExpander: (path: string) => path, globalOutDir: join(root, "out"),
  });
  await copyFiles(matchers.filter((matcher: { from: string }) => matcher.from === source || matcher.from.startsWith(source + "/")));
  for (const file of npmFiles) assert.equal(await readFile(join(resources, "engine", file), "utf8"), file);
  assert.equal(await readFile(join(resources, "engine/bin.mjs"), "utf8"), "entry");
  assert.equal(await readFile(join(resources, "engine", nested, "index.js"), "utf8"), "dependency");
});

test("the public update is offered only on Macs that can start the bundled Engine", t => {
  const require = createRequire(import.meta.url);
  const { AppUpdater } = require("electron-updater/out/AppUpdater");
  const builder = require(join(rootDir, "electron-builder.desktop.cjs"));
  const manifest = { files: [{ url: "AmpleFile.dmg", sha512: "unsigned", size: 1 }] };
  macUpdate.finalizeMacUpdateMetadata(manifest, "AmpleFile.dmg", { sha512: "signed", size: 2 });
  assert.deepEqual(manifest.files, [{ url: "AmpleFile.dmg", sha512: "signed", size: 2 }]);
  assert.equal(builder.mac.minimumSystemVersion, "13.5");
  const osVersion = t.mock.method(require("node:os"), "release", () => "22.5.0"); // macOS 13.4
  const isSupported = () => AppUpdater.prototype.checkIfUpdateSupported.call({ _logger: { info() {} } }, manifest);
  assert.equal(isSupported(), false);
  osVersion.mock.mockImplementation(() => "22.6.0"); // macOS 13.5
  assert.equal(isSupported(), true);
});

test("update verification binds each archive to its own size and digest", () => {
  const zip = { url: "AmpleFile.zip", size: 10, sha512: "zip digest" };
  const dmg = { url: "AmpleFile.dmg", size: 20, sha512: "dmg digest" };
  const expected = { version: "1.2.3", zip, dmg, releaseBuild: true };
  const manifest = { version: expected.version, minimumSystemVersion: "22.6.0", path: zip.url, sha512: zip.sha512, files: [dmg, zip] };
  macUpdate.verifyMacUpdateMetadata(manifest, expected);
  for (const files of [
    [{ ...dmg, sha512: zip.sha512 }, { ...zip, sha512: dmg.sha512 }],
    [{ ...dmg, size: zip.size }, { ...zip, size: dmg.size }],
    [zip, zip],
  ]) assert.throws(() => macUpdate.verifyMacUpdateMetadata({ ...manifest, files }, expected), /size and SHA-512/);
  assert.throws(() => macUpdate.verifyMacUpdateMetadata({ ...manifest, sha512: dmg.sha512 }, expected), /must match AmpleFile.zip/);
});

// Data-loss guard: the reset deletes Keychain items and app data, so it must stay pinned to AmpleFile's own names.
test("the macOS Safe Storage reset can target only the AmpleFile identity", () => {
  const reset = read("scripts/reset-mac-safe-storage.mjs");

  assert.match(reset, /src", "shared", "product-identity\.json"/);
  assert.match(reset, /Application Support", identity\.productName/);
  assert.match(reset, /`\/Applications\/\$\{identity\.productName\}\.app`/);
  assert.match(reset, /`\$\{identity\.productName\} Key`/);
  assert.match(reset, /`\$\{identity\.productName\} Safe Storage`/);
  assert.doesNotMatch(reset, /security[\s\S]{0,300}["']-g["']/);
});

function read(path: string): string {
  return readFileSync(join(rootDir, path), "utf8");
}
