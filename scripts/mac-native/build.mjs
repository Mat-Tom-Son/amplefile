import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { chmod, cp, lstat, mkdir, mkdtemp, readdir, rename, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { frameworks, installer, json, macTarget, model, nativeEnvironment, root, signing, tool, updater } from "./config.mjs";
import { bundleInventory, verifyNativeApp } from "./verify.mjs";

const require = createRequire(import.meta.url);

function run(command, args, env) {
  execFileSync(command, args, { cwd: root, env, stdio: "inherit" });
}

function notaryCredentials(env) {
  if (env.APPLE_KEYCHAIN_PROFILE) return { keychainProfile: env.APPLE_KEYCHAIN_PROFILE, keychain: env.APPLE_KEYCHAIN };
  if (env.APPLE_API_KEY && env.APPLE_API_KEY_ID && env.APPLE_API_ISSUER) {
    return { appleApiKey: env.APPLE_API_KEY, appleApiKeyId: env.APPLE_API_KEY_ID, appleApiIssuer: env.APPLE_API_ISSUER };
  }
  if (env.APPLE_ID && env.APPLE_APP_SPECIFIC_PASSWORD && env.APPLE_TEAM_ID) {
    return { appleId: env.APPLE_ID, appleIdPassword: env.APPLE_APP_SPECIFIC_PASSWORD, teamId: env.APPLE_TEAM_ID };
  }
  throw new Error("Configure the Apple notary profile before building a signed Mac candidate.");
}

function sign(target, path) {
  const { signer } = signing(target.channel);
  const options = target.channel === "smoke" ? ["--timestamp=none"] : ["--timestamp", "--options", "runtime"];
  tool("/usr/bin/codesign", ["--force", "--sign", signer, ...options, path], { timeout: 180_000 });
  tool("/usr/bin/codesign", ["--verify", "--strict", path]);
}

// A developer may use a private umask. The copy in Applications still needs
// to be readable and runnable by other local accounts. Never follow a link.
export async function normalizeBundlePermissions(path) {
  const info = await lstat(path);
  if (info.isSymbolicLink()) return;
  if (info.isDirectory()) {
    await chmod(path, 0o755);
    for (const name of await readdir(path)) await normalizeBundlePermissions(join(path, name));
  } else {
    assert(info.isFile(), "Unexpected special file in the staged Mac app.");
    await chmod(path, info.mode & 0o111 ? 0o755 : 0o644);
  }
}

export function updaterSource() {
  // A clean npm ci defers extraction of the pinned Apple-silicon distribution
  // until first use. The Rust app only ships the three Cocoa frameworks.
  require("electron");
  const dist = join(root, "node_modules/electron/dist");
  const locked = json(join(root, "package-lock.json")).packages["node_modules/electron"].version;
  if (readFileSync(join(dist, "version"), "utf8").trim() !== locked) throw new Error("Unexpected Squirrel.Mac distribution. Run npm ci.");
  return { version: locked, source: join(dist, "Electron.app/Contents/Frameworks") };
}

// Pin resources, executable bits, links and programs, including ShipIt. Check
// the actual staged copies before signing any third-party code with our name.
export function updaterInventory(source, version) {
  const bundles = {};
  for (const name of frameworks) {
    const files = Object.entries(bundleInventory(join(source, `${name}.framework`))).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0);
    bundles[name] = createHash("sha256").update(JSON.stringify(files)).digest("hex");
  }
  return { version, arch: "arm64", bundles };
}

export function verifyUpdaterSource(source, version) {
  assert.deepEqual(updaterInventory(source, version), json(join(root, "packaging/native/macos-frameworks.json")),
    "The native updater differs from the reviewed distribution. Restore the pinned Apple-silicon dependencies.");
}

async function addUpdater(target, contents) {
  const { version, source } = updaterSource();
  verifyUpdaterSource(source, version);
  const destination = join(contents, "Frameworks");
  await mkdir(destination);
  for (const name of frameworks) {
    const bundle = `${name}.framework`;
    await cp(join(source, bundle), join(destination, bundle), { recursive: true, verbatimSymlinks: true });
  }
  verifyUpdaterSource(destination, version);
  sign(target, join(destination, installer));
  for (const name of frameworks) {
    sign(target, join(destination, `${name}.framework`));
  }
  if (target.channel === "distribution") {
    // JSON is a YAML subset. Both generations can read the same sealed file.
    await writeFile(join(contents, "Resources/app-update.yml"), JSON.stringify(updater, null, 2) + "\n");
  }
}

async function stageApplication(target, scratch, env) {
  const args = ["build", "--release", "--workspace", "--locked", "--offline", "-j", "3",
    "--features", "amplefile-core/llama-cpp-2", "--bins", "--example", "local_candidate", "--example", "local_macos"];
  run("cargo", args, env);
  const bin = join(env.CARGO_TARGET_DIR, "release");
  const models = join(scratch, "models");
  await cp(join(root, "resources/index-model"), models, { recursive: true });
  await cp(join(root, "out/index-model", model.file), join(models, model.file));
  function assemble(example, args) {
    const program = join(bin, "examples", example);
    const path = tool(program, args, { env, timeout: 30 * 60_000 });
    if (!resolve(path).startsWith(`${scratch}/`)) throw new Error(`Unexpected ${example} output path.`);
    return path;
  }
  const payload = assemble("local_candidate", [bin, models, scratch]);
  const app = assemble("local_macos", [payload, scratch, "--stage-for-installer"]);
  const contents = join(app, "Contents");
  const resources = join(contents, "Resources");
  const { generateAssetCatalogForIcon } = require("app-builder-lib/out/util/macosIconComposer.js");
  const { assetCatalog } = await generateAssetCatalogForIcon(join(root, "desktop/assets/brand/AmpleFile.icon"));
  await writeFile(join(resources, "Assets.car"), assetCatalog);
  tool("/usr/bin/plutil", ["-insert", "CFBundleIconName", "-string", "Icon", join(contents, "Info.plist")]);
  await addUpdater(target, contents);
  const thirdParty = tool("python3", ["packaging/native/third-party-notices.py", "--mac"], { env, maxBuffer: 64 * 1024 * 1024 });
  await writeFile(join(resources, "THIRD-PARTY-LICENSES.txt"), thirdParty + "\n");
  sign(target, app);
  await normalizeBundlePermissions(app);
  await verifyNativeApp(target, app, { checkNotarization: false });
  if (target.channel !== "smoke") {
    const { notarize } = require("@electron/notarize");
    await notarize({ appPath: app, ...notaryCredentials(process.env) });
    await verifyNativeApp(target, app);
  }
  await rename(app, target.app);
}

export async function buildNativeApp(channel, arch) {
  const target = macTarget(channel, arch);
  if (process.platform !== "darwin" || process.arch !== "arm64") throw new Error("Use an Apple-silicon Mac.");
  if (channel !== "smoke") notaryCredentials(process.env);
  const env = nativeEnvironment(channel);
  env.CARGO_TARGET_DIR = join(root, "target/mac-package");
  if (existsSync(target.app)) throw new Error("Refusing to overwrite a staged Mac app.");
  await mkdir(dirname(target.app), { recursive: true });
  const scratch = await mkdtemp(join(target.folder, ".native-"));
  const temporary = await mkdtemp(join(tmpdir(), "af-build-"));
  try {
    await stageApplication(target, scratch, { ...env, TMPDIR: temporary });
  } finally {
    await rm(scratch, { recursive: true, force: true });
    await rm(temporary, { recursive: true, force: true });
  }
  return target;
}

export function distributionArguments(target) {
  if (target.channel === "candidate") throw new Error("An app-only candidate has no distribution artifacts.");
  return [
    join(root, "node_modules/electron-builder/out/cli/cli.js"), "--config", "scripts/mac-native/archive.cjs",
    "--prepackaged", target.app, "--mac", "dmg", "zip", "--arm64", "--publish", "never",
  ];
}
