import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { engineBundleEnvironment, engineNodeDigest, enginePackageDigest, verifyUnsignedEngine } from "../scripts/engine-package.mjs";
import { engineExternalSpecifiers } from "../scripts/engine-runtime-dependencies.mjs";

test("external discovery includes emitted imports, exports and named require calls", () => {
  const source = `
    import { createRequire } from "node:module";
    import "first";
    export * from "@scope/second/subpath";
    const load = createRequire(import.meta.url);
    load("third");
    createRequire(import.meta.url)("inline");
    load.resolve("third/package.json");
    __require("fourth");
    import("fifth");
    import("./chunk.mjs");
    require("fs");
    Symbol.for("@scope/second.startupPhase");
  `;
  assert.deepEqual(engineExternalSpecifiers("chunk.mjs", source).sort(), ["@scope/second/subpath", "fifth", "first", "fourth", "inline", "third", "third/package.json"]);
});

test("the bundle version, mode and embedded endpoints are independent of the invoking shell", () => {
  const workstation = { PATH: "/bin", HOME: "/home/build", TMPDIR: "/tmp" };
  const env = engineBundleEnvironment("0.1.13", {
    ...workstation, APP_VERSION: "9.9.9", AMPLEFILE_ENGINE_TELEMETRY_CHANNEL: "preview",
    AMPLEFILE_ENGINE_PACK_EXE: "1", AMPLEFILE_ENGINE_PACK_EXE_TARGET: "win-x64",
    AMPLEFILE_ENGINE_RELAY_URL: "https://example.invalid", AMPLEFILE_ENGINE_RELAY_CLIENT_OTLP_TRACES_TOKEN: "test-token",
  });
  assert.deepEqual(env, engineBundleEnvironment("0.1.13", workstation));
  assert.equal(env.APP_VERSION, "0.1.13");
  assert.equal(env.AMPLEFILE_ENGINE_RELAY_URL, "");
  assert.equal(env.AMPLEFILE_ENGINE_RELAY_CLIENT_OTLP_TRACES_TOKEN, "");
});

test("a built engine folder is identified by every file in it but the Node that signing rewrites", async t => {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-engine-package-"));
  t.after(() => rm(folder, { recursive: true, force: true }));
  await mkdir(join(folder, "chunks"));
  await writeFile(join(folder, "bin.mjs"), "one");
  await writeFile(join(folder, "chunks", "a.mjs"), "two");
  await writeFile(join(folder, "node"), "as downloaded");
  const built = enginePackageDigest(folder);

  await writeFile(join(folder, "node"), "as signed");
  assert.equal(enginePackageDigest(folder), built);

  await writeFile(join(folder, "chunks", "a.mjs"), "changed");
  const changed = enginePackageDigest(folder);
  assert.notEqual(changed, built);

  await writeFile(join(folder, "chunks", "a.mjs"), "two");
  await writeFile(join(folder, "extra.mjs"), "");
  assert.notEqual(enginePackageDigest(folder), built);
  await rm(join(folder, "extra.mjs"));
  assert.equal(enginePackageDigest(folder), built);
});

test("the signed resource check retains native module paths and all JavaScript bytes", async t => {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-engine-signed-"));
  t.after(() => rm(folder, { recursive: true, force: true }));
  const module = join(folder, "node_modules", "example");
  await mkdir(module, { recursive: true });
  const addon = join(module, "example.node");
  const macho = Buffer.from([0xcf, 0xfa, 0xed, 0xfe]);
  await writeFile(addon, macho);
  await writeFile(join(module, "index.js"), "original");
  const before = enginePackageDigest(folder);
  const signed = () => enginePackageDigest(folder, { afterSigning: true });
  const expected = signed();

  await writeFile(addon, Buffer.concat([macho, Buffer.from("signature")]));
  assert.notEqual(enginePackageDigest(folder), before);
  assert.equal(signed(), expected);
  await writeFile(join(module, "index.js"), "altered");
  assert.notEqual(signed(), expected);
  await writeFile(join(module, "index.js"), "original");
  await rm(addon);
  assert.notEqual(signed(), expected);
});

test("packaging refuses a substituted Node or a Node that requires a newer Mac", async t => {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-engine-node-"));
  t.after(() => rm(folder, { recursive: true, force: true }));
  const node = Buffer.alloc(56);
  node.writeUInt32LE(0xfeedfacf, 0);
  node.writeUInt32LE(1, 16);
  node.writeUInt32LE(0x32, 32);
  node.writeUInt32LE(24, 36);
  node.writeUInt32LE(1, 40);
  node.writeUInt32LE(0x0d0500, 44);
  await writeFile(join(folder, "node"), node);
  const built = { nodeSha256: engineNodeDigest(folder), packageDigest: enginePackageDigest(folder) };
  verifyUnsignedEngine(folder, built, "13.5");
  assert.throws(() => verifyUnsignedEngine(folder, built, "12.0"), /Mach-O minimum is 13.5/);
  await writeFile(join(folder, "node"), Buffer.concat([node, Buffer.from("changed")]));
  assert.throws(() => verifyUnsignedEngine(folder, built, "13.5"), /differs from its build record/);
  const other = await mkdtemp(join(tmpdir(), "amplefile-other-node-"));
  t.after(() => rm(other, { recursive: true, force: true }));
  await writeFile(join(folder, "node"), node);
  await symlink(other, join(folder, "unexpected"));
  assert.throws(() => verifyUnsignedEngine(folder, built, "13.5"), /unexpected/i);
  await rm(join(folder, "unexpected"));
  await rm(join(folder, "node"));
  await writeFile(join(other, "node"), node);
  await symlink(join(other, "node"), join(folder, "node"));
  assert.throws(() => verifyUnsignedEngine(folder, built, "13.5"), /differs from its build record/);
});
