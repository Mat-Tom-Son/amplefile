import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { chmod, cp, mkdir, mkdtemp, readFile, rm, stat, symlink, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { computeReleaseFingerprint } from "../scripts/mac-release-state.mjs";
import { LOCAL_VERIFICATION_STAGES } from "../scripts/local-release-verification.mjs";
import { readNativeUpdateFeed, readPublicUpdateFeed } from "../scripts/verify-mac-feed.mjs";
import { releaseNotes } from "../scripts/mac-release-publication.mjs";
import { configuredTeam, identity, macAssetTarget, macTarget, minimum, nativeEnvironment, nestedPrograms, signing, updater, version } from "../scripts/mac-native/config.mjs";
import { distributionArguments, normalizeBundlePermissions, updaterSource, verifyUpdaterSource } from "../scripts/mac-native/build.mjs";
import {
  bundleInventory, verifyDeveloperSignature, verifyLoadCommands, verifyMountedDmg, verifyNativeIdentity,
  verifySearchResponse, verifySearchSessions, verifySignature,
} from "../scripts/mac-native/verify.mjs";
import metadata from "../scripts/mac-update-metadata.cjs";
import feeds from "../scripts/mac-release-feed.cjs";

const require = createRequire(import.meta.url);
const signed = macTarget("distribution", "arm64");
const smoke = macTarget("smoke", "arm64");
const candidate = macTarget("candidate", "arm64");

test("icon generation keeps release source modes across different checkout and build permissions", {
  skip: process.platform === "win32",
}, async (t) => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-icons-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  for (const path of ["scripts/generate-desktop-icons.mjs", "desktop/assets/brand", "web-local/index.html", "web-local/popover.html"]) {
    await cp(path, join(root, path), { recursive: true });
  }
  await symlink(join(process.cwd(), "node_modules"), join(root, "node_modules"), "dir");
  const png = join(root, "desktop/assets/brand/png");
  const mark = join(png, "amplefile-mark-32.png");
  const other = join(png, "unrelated.txt");
  const stale = join(png, "amplefile-mark-108.png");
  await chmod(mark, 0o600);
  await writeFile(mark, "out of date");
  await writeFile(other, "keep");
  await writeFile(stale, "obsolete");

  execFileSync(process.execPath, ["--input-type=module", "-e",
    'process.umask(0o022); await import("./scripts/generate-desktop-icons.mjs");',
  ], { cwd: root });
  assert.equal((await stat(mark)).mode & 0o777, 0o600);
  assert.deepEqual(await readFile(mark), await readFile(join(root, "desktop/assets/icon-32.png")));
  assert.equal(await readFile(other, "utf8"), "keep");
  await assert.rejects(stat(stale), { code: "ENOENT" });
});

test("release notes disclose platform requirements and the affected 0.4.0 workflows", () => {
  const notes = releaseNotes({ productName: identity.productName, version, arch: "arm64", teamId: "TESTABC123" });
  assert(notes.includes(`Apple silicon and macOS ${minimum.macOS} or later`));
  assert(notes.includes("Browser pane") && notes.includes("snoozed Chats"));
  assert(notes.includes("Image Providers") && notes.includes("Keychain"));
  assert(notes.includes("Check for Updates") && notes.includes("AI Providers"));
});

test("the packaged Smart Search worker must return a unit vector and both calibrations", () => {
  const vector = [1, ...Array<number>(383).fill(0)];
  const baseline = [[0.4, 0.05], [0.5, 0.1]];
  verifySearchResponse({ vector, baseline });
  for (const bad of [vector.slice(1), vector.map(() => 0), vector.map(() => 1), [NaN, ...vector.slice(1)]]) {
    assert.throws(() => verifySearchResponse({ vector: bad, baseline }), /invalid embedding/);
  }
  for (const bad of [null, [], [baseline[0]], [baseline[0], [0, 0]], [baseline[0], [null, 0.02]]]) {
    assert.throws(() => verifySearchResponse({ vector, baseline: bad }), /invalid calibration/);
  }
});

test("the packaged search probe handles a long passage, first query and indexing first", () => {
  const axis = (index: number) => Array.from({ length: 384 }, (_, i) => Number(i === index));
  const query = { vector: axis(0), baseline: [[0.4, 0.05], [0.5, 0.1]] };
  const passage = { vector: axis(1), baseline: null };
  const first = [query, passage, query];
  const indexed = [passage, query];
  verifySearchSessions(first, indexed);
  assert.throws(() => verifySearchSessions(first.slice(1), indexed), /three Smart Search replies/);
  assert.throws(() => verifySearchSessions(first, []), /two Smart Search replies/);
  assert.throws(() => verifySearchSessions(first, [query, query]), /Document embeddings/);
  assert.throws(() => verifySearchSessions(first, [passage, { ...query, vector: axis(2) }]), /Query embedding changed/);
  assert.throws(() => verifySearchSessions(first, [{ ...passage, vector: axis(2) }, query]), /Document embedding changed/);
  const stale = { ...passage, vector: query.vector };
  assert.throws(() => verifySearchSessions([query, stale, query], [stale, query]), /reused/);
});

test("the Mac loader only searches system locations and the packaged updater", () => {
  const library = "/usr/lib/libSystem.B.dylib";
  const commands = `Load command 1
           cmd LC_LOAD_WEAK_DYLIB
       cmdsize 64
          name ${library} (offset 24)
Load command 2
           cmd LC_RPATH
       cmdsize 48
          path @executable_path/../Frameworks (offset 12)`;
  const check = (listing: string) => verifyLoadCommands(`MacOS/${smoke.name}`, smoke.name, listing);
  assert.deepEqual(check(commands).libraries, [library]);
  check(commands.replace(library, "@rpath/Mantle.framework/Mantle"));
  for (const file of ["/opt/homebrew/lib/libexample.dylib", "/usr/lib/../../tmp/example", "@rpath/libcustom.dylib"]) {
    assert.throws(() => check(commands.replace(library, file)), /Unexpected library/);
  }
  assert.throws(() => check(commands.replace("@executable_path/../Frameworks", "/tmp/Build Output")), /search paths/);
  assert.throws(() => check(commands.split("Load command 2")[0]!), /search paths/);
  assert.throws(() => check(commands.replace("name ", "missing ")), /Unreadable/);
  assert.throws(() => check(""), /No loader information/);
});

test("the native latest endpoint must resolve to the same Mac release as the installed Electron updater", async () => {
  const feed = feeds.macReleaseRepository(identity);
  const { productName } = identity;
  const path = `${productName}-${version}-mac-arm64.zip`;
  const dmg = path.replace(/\.zip$/, ".dmg");
  const sha512 = Buffer.alloc(64, 10).toString("base64");
  const update = {
    path, version, sha512, minimumSystemVersion: minimum.darwin,
    files: [{ url: path, size: 1234, sha512 }, { url: dmg, size: 3456, sha512 }],
  };
  const published = async (change = {}) => {
    const responses = ["<feed><entry></entry></feed>",
      JSON.stringify({ tag_name: `v${version}` }), JSON.stringify({ ...update, ...change })];
    return readPublicUpdateFeed({ feed, fetch: async () => new Response(responses.shift()) });
  };
  const served = await published();
  const artifact = { name: path, bytes: 1234, sha256: "e".repeat(64) };
  const image = { name: dmg, bytes: 3456, sha256: "a".repeat(64) };
  const metadata = { name: "latest-mac.yml", bytes: served.metadata.bytes, sha256: served.metadata.sha256 };
  const base = { feed, productName, artifacts: [artifact], version, arch: "arm64", platform: "darwin", unsignedSmokeBuild: false };
  const read = (manifest: object, source = served, requireNative = false) => readNativeUpdateFeed({
    feed, productName, served: source, requireNative,
    fetch: async (url: string) => {
      assert.equal(url, `https://github.com/${feed.owner}/${feed.repo}/releases/latest/download/${productName}-mac-release-manifest.json`);
      return new Response(JSON.stringify(manifest));
    },
  });
  assert.equal((await read(base)).runtime, "electron");
  await assert.rejects(read(base, served, true), /runtime/);
  const next = { ...base, runtime: "rust", minimumSystemVersion: minimum.macOS, artifacts: [artifact, image, metadata] };
  await assert.rejects(read(next, await published({ extra: "different YAML" })), /does not match/);
  for (const change of [
    { minimumSystemVersion: undefined }, { minimumSystemVersion: "14.0" }, { sha512: "wrong" },
    { files: update.files.slice(1) }, { files: update.files.map(f => ({ ...f, size: 99 })) },
    { files: update.files.map(f => ({ ...f, sha512: "wrong" })) },
  ]) {
    // Even a byte-identical manifest entry cannot make malformed metadata valid.
    const bytes = Buffer.from(JSON.stringify({ ...update, ...change }));
    const entry = { ...metadata, bytes: bytes.length, sha256: createHash("sha256").update(bytes).digest("hex") };
    await assert.rejects(read({ ...next, artifacts: [artifact, image, entry] }, await published(change)), /latest-mac.yml/);
  }
  assert.deepEqual((await read(next)).archive, artifact);
  for (const change of [
    { minimumSystemVersion: "13.5" }, { arch: "x64" }, { unsignedSmokeBuild: true },
    { runtime: "unknown" }, { feed: { repo: "other" } }, { version: "99.2.1" },
    { artifacts: [artifact, image] }, { artifacts: [artifact, image, metadata, metadata] },
    { artifacts: [artifact, artifact] }, { artifacts: [{ ...artifact, sha256: "wrong" }] },
  ]) await assert.rejects(read({ ...next, ...change }));
});

test("the Mac build honors the Rust toolchain without passing through unrelated overrides", {
  skip: process.platform !== "darwin" || process.arch !== "arm64",
}, () => {
  for (const channel of ["development", "smoke"]) {
    const env = nativeEnvironment(channel, {
      RUSTUP_TOOLCHAIN: "stable-aarch64-apple-darwin", RUSTUP_HOME: "/rustup",
      CARGO_HOME: "/cargo", CARGO_NET_OFFLINE: "false", RUSTC_WRAPPER: "/unexpected",
      APPLE_ID: "private", APPLE_APP_SPECIFIC_PASSWORD: "private",
    });
    assert.equal(env.RUSTUP_TOOLCHAIN, "stable-aarch64-apple-darwin");
    assert.equal(env.RUSTUP_HOME, "/rustup");
    assert.equal(env.CARGO_HOME, "/cargo");
    assert.equal(env.CARGO_NET_OFFLINE, "true");
    for (const key of ["RUSTC_WRAPPER", "APPLE_ID", "APPLE_APP_SPECIFIC_PASSWORD"]) {
      assert(!Object.hasOwn(env, key));
    }
  }
});

test("the native updater is pinned to the reviewed framework resources and binaries", {
  skip: process.platform !== "darwin" || process.arch !== "arm64",
}, () => {
  const { source, version } = updaterSource();
  verifyUpdaterSource(source, version);
  assert.throws(() => verifyUpdaterSource(source, "unexpected"), /reviewed distribution/);
});

test("the package, CLI and smoke profile cannot impersonate one another", () => {
  assert.equal(signed.name, identity.productName);
  assert.equal(signed.id, identity.productionAppId);
  assert.equal(signed.command, identity.cliCommand);
  assert.equal(candidate.id, signed.id);
  assert.notEqual(candidate.app, signed.app);
  assert.equal(smoke.id, identity.macSmokeAppId);
  assert.equal(smoke.name, identity.macSmokeProductName);
  assert.notEqual(smoke.command, signed.command);
  assert.notEqual(smoke.id, signed.id);
  assert.throws(() => macTarget("unexpected", "arm64"));
  assert.throws(() => macTarget("distribution", "x64"), /Apple silicon/);
  const names = [signed.name, ...nestedPrograms].map(s => s.toLowerCase());
  assert.equal(new Set(names).size, names.length, "physical programs collide on a case-insensitive volume");
});

test("standalone asset verification selects the requested Mac channel before inspecting the app", async t => {
  const select = (directory?: string, channel?: string, env = {}) => macAssetTarget(directory, channel, env, "arm64");
  const unsigned = { AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD: "1" };
  assert.deepEqual(select(), signed);
  for (const target of [signed, candidate, smoke]) assert.deepEqual(select(undefined, target.channel), target);
  for (const directory of [candidate.folder, dirname(candidate.app), candidate.app]) {
    assert.deepEqual(select(directory), candidate);
  }
  assert.equal(select(candidate.app, "distribution").channel, "distribution");
  assert.equal(select(candidate.app, undefined, { AMPLEFILE_MAC_RELEASE_BUILD: "1" }).channel, "distribution");
  assert.deepEqual(select(undefined, undefined, unsigned), smoke);
  assert.equal(select(smoke.app).channel, "distribution");
  assert.throws(() => select(undefined, "unknown"), /channel/);
  assert.throws(() => select(undefined, "distribution", unsigned), /Conflicting/);
  assert.throws(() => select(undefined, "smoke", { AMPLEFILE_REQUIRE_CODE_SIGNING: "1" }), /Conflicting/);
  assert.throws(() => select(undefined, "smoke", { AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD: "0" }), /Conflicting/);
  assert.throws(() => select(undefined, undefined, { ...unsigned, AMPLEFILE_MAC_RELEASE_BUILD: "1" }), /Conflicting/);

  const directory = await mkdtemp(join(tmpdir(), "af-assets-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const app = join(directory, "AmpleFile.app");
  const resources = join(app, "Contents/Resources");
  await mkdir(resources, { recursive: true });
  await writeFile(join(resources, "app.asar"), "");
  assert.equal(select(directory), null);
  assert.equal(select(app, "distribution").app, app);
  assert.equal(select(app, undefined, { AMPLEFILE_MAC_RELEASE_BUILD: "1" }).channel, "distribution");
  await writeFile(join(resources, "input-manifest.json"), "{}");
  assert.equal(select(directory).channel, "distribution");
});

test("only the prebuilt app goes to the Mac archiver and publishing is off", () => {
  const archive = require("../scripts/mac-native/archive.cjs");
  assert.throws(() => archive.beforePack(), /prepackaged/);
  assert.equal(archive.mac.minimumSystemVersion, minimum.macOS);
  assert.equal(archive.mac.identity, null);
  assert.equal(archive.mac.notarize, false);
  assert.equal(archive.dmg.sign, false);
  assert.equal(archive.afterPack, undefined);
  assert.equal(archive.mac.extraResources, undefined);
  assert.equal(archive.publish[0].repo, updater.repo);
  for (const target of [signed, smoke]) {
    const args = distributionArguments(target);
    assert.equal(args[args.indexOf("--prepackaged") + 1], target.app);
    assert.equal(args[args.indexOf("--config") + 1], "scripts/mac-native/archive.cjs");
    assert.deepEqual(args.slice(-2), ["--publish", "never"]);
    assert.ok(args.includes("zip") && args.includes("dmg") && args.includes("--arm64"));
  }
  assert.throws(() => distributionArguments(candidate));
  const repo = feeds.macReleaseRepository(identity);
  assert.deepEqual(updater, {
    provider: "github", owner: repo.owner, repo: repo.repo,
    updaterCacheDirName: identity.updaterCacheDirectoryName, releaseType: "release",
  });
  const yaml = require("js-yaml");
  assert.deepEqual(yaml.load(JSON.stringify(updater)), updater);
});

test("installed Electron skips the Rust ZIP on macOS 13 and accepts it from macOS 14", t => {
  const { AppUpdater } = require("electron-updater/out/AppUpdater");
  const release = t.mock.method(require("node:os"), "release", () => "22.6.0");
  const zip = { url: "AmpleFile.zip", size: 40, sha512: "z" };
  const dmg = { url: "AmpleFile.dmg", size: 90, sha512: "d" };
  const manifest = { version, files: [zip, dmg], path: zip.url, sha512: zip.sha512, minimumSystemVersion: "22.6.0" };
  const options = { version, zip, dmg, minimum, releaseBuild: true };
  assert.throws(() => metadata.verifyMacUpdateMetadata(manifest, options), /minimum/);
  metadata.finalizeMacUpdateMetadata(manifest, dmg.url, { sha512: "stapled", size: 95 }, minimum);
  assert.equal(manifest.minimumSystemVersion, "23.0.0");
  assert.equal(minimum.macOS, "14.0");
  assert.equal(manifest.sha512, "z");
  metadata.verifyMacUpdateMetadata(manifest, options);
  const canUpdate = () => AppUpdater.prototype.checkIfUpdateSupported.call({ _logger: { info() {} } }, manifest);
  assert.equal(canUpdate(), false);
  release.mock.mockImplementation(() => "23.0.0");
  assert.equal(canUpdate(), true);
  release.mock.mockImplementation(() => "26.1.0");
  assert.equal(canUpdate(), true);
});

test("native verification binds the compiled identity to the bundle and update channel", () => {
  const info = {
    CFBundleName: signed.name, CFBundleDisplayName: signed.name, CFBundleIdentifier: signed.id,
    CFBundleShortVersionString: version, CFBundleVersion: version, CFBundleExecutable: signed.name,
    CFBundlePackageType: "APPL", LSApplicationCategoryType: "public.app-category.productivity",
    CFBundleIconName: "Icon", CFBundleIconFile: "icon.icns", AmpleFileBuildChannel: "distribution",
    LSMinimumSystemVersion: minimum.macOS,
    CFBundleDocumentTypes: [{ LSHandlerRank: "Alternate", LSItemContentTypes: ["public.folder"] }],
  };
  const inputs = { version: 1, appId: signed.id, cliCommand: signed.command, channel: signed.channel, target: "macos-aarch64", productVersion: version };
  verifyNativeIdentity(signed, info, inputs);
  for (const changed of [
    { CFBundleVersion: "0.0.0" }, { CFBundleIdentifier: smoke.id }, { LSMinimumSystemVersion: "13.5" },
    { CFBundleExecutable: "amplefile" }, { ElectronSquirrelPreventDowngrades: true }, { CFBundleDocumentTypes: [] },
  ]) assert.throws(() => verifyNativeIdentity(signed, { ...info, ...changed }, inputs));
  for (const changed of [{ channel: "candidate" }, { appId: smoke.id }, { cliCommand: smoke.command }]) {
    assert.throws(() => verifyNativeIdentity(signed, info, { ...inputs, ...changed }));
  }
});

test("the DMG must contain exactly the intended app and Applications shortcut before submission", async () => {
  const mount = await mkdtemp(join(tmpdir(), "af-layout-"));
  try {
    const bundle = join(mount, `${smoke.name}.app`);
    const link = join(mount, "Applications");
    const program = join(bundle, "program");
    await mkdir(bundle);
    await writeFile(program, "reviewed");
    const expected = bundleInventory(bundle);
    const verify = () => verifyMountedDmg(mount, smoke, expected);
    await symlink("/Applications", link);
    assert.throws(verify, /background/);
    await writeFile(join(mount, ".background.tiff"), "installer graphic");
    verify();
    assert.throws(() => verifyMountedDmg(mount, signed, expected), /Unexpected items/);
    await writeFile(join(mount, "extra"), "unrelated");
    assert.throws(verify, /Unexpected items/);
    await rm(join(mount, "extra"));
    await writeFile(program, "changed");
    assert.throws(verify, /payload differs/);
    await writeFile(program, "reviewed");
    await rm(link);
    await symlink("/tmp", link);
    assert.throws(verify, /Applications link/);
  } finally {
    await rm(mount, { recursive: true, force: true });
  }
});

test("signed Mac bundles require the configured Developer ID, team, secure timestamp and hardened runtime on every binary", () => {
  const env = { AMPLEFILE_MAC_TEAM_ID: "TESTABC123", AMPLEFILE_MAC_SIGN_IDENTITY: "Developer ID Application: Test (TESTABC123)" };
  const credentials = signing(signed.channel, env);
  const alias = { APPLE_TEAM_ID: " TESTABC123 ", CSC_NAME: env.AMPLEFILE_MAC_SIGN_IDENTITY };
  assert.equal(configuredTeam(alias), credentials.team);
  assert.deepEqual(signing(signed.channel, alias), credentials);
  assert.equal(configuredTeam({ ...env, APPLE_TEAM_ID: "OTHERAB123" }), credentials.team);
  assert.equal(signing(smoke.channel, env).signer, "-");
  assert.throws(() => signing(signed.channel, {}));
  assert.throws(() => signing(signed.channel, { ...env, AMPLEFILE_MAC_TEAM_ID: "WRONGAB123" }));
  const details = [
    `Identifier=${signed.id}`, `Authority=${credentials.signer}`, `TeamIdentifier=${credentials.team}`,
    "Timestamp=Jan 1, 2026", "flags=0x10000(runtime)",
  ];
  verifySignature(details.join("\n"), signed, signed.id, credentials);
  const dmg = details.filter(line => !line.includes("runtime") && !line.startsWith("Identifier=")).join("\n");
  verifyDeveloperSignature(dmg, credentials);
  assert.throws(() => verifyDeveloperSignature(dmg, { ...credentials, signer: `${credentials.signer}2` }));
  assert.throws(() => verifyDeveloperSignature(dmg, { ...credentials, team: "OTHERAB123" }));
  assert.throws(() => verifyDeveloperSignature(dmg.replace("Timestamp=", "Date="), credentials));
  for (const line of details) {
    assert.throws(() => verifySignature(details.filter(x => x !== line).join("\n"), signed, signed.id, credentials));
  }
  assert.throws(() => verifySignature(details.join("\n"), smoke, smoke.id));
  verifySignature(`Identifier=${smoke.id}\nSignature=adhoc`, smoke, smoke.id);
});

test("bundle comparisons cover code, resources, relative symlinks and unsafe escapes", async t => {
  const root = await mkdtemp(join(tmpdir(), "af-package-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const app = join(root, "test.app");
  await mkdir(join(app, "Contents/MacOS"), { recursive: true });
  await mkdir(join(app, "Contents/bin"));
  await writeFile(join(app, "Contents/MacOS/amplefile-cli"), "cli", { mode: 0o755 });
  await symlink("../MacOS/amplefile-cli", join(app, "Contents/bin/amplefile"));
  const original = bundleInventory(app);
  assert.equal(original["Contents/MacOS/amplefile-cli"].executable, true);
  await writeFile(join(app, "Contents/MacOS/amplefile-cli"), "new");
  assert.notDeepEqual(bundleInventory(app), original);
  await symlink("../../..", join(app, "Contents/bin/outside"));
  assert.throws(() => bundleInventory(app), /Unsafe bundle link/);
  const privateMode = (await stat(root)).mode;
  const data = join(app, "Contents/plain");
  await writeFile(data, "resource", { mode: 0o600 });
  await normalizeBundlePermissions(app);
  assert.equal((await stat(root)).mode, privateMode);
  assert.equal((await stat(data)).mode & 0o777, 0o644);
  assert.equal((await stat(join(app, "Contents/bin/amplefile"))).mode & 0o777, 0o755);
  assert.equal((await stat(app)).mode & 0o777, 0o755);
});

test("a native source or packaging edit invalidates release evidence", async t => {
  const root = await mkdtemp(join(tmpdir(), "af-fingerprint-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const descriptor = { productName: signed.name, version, arch: "arm64", mode: "release" };
  let digest = await computeReleaseFingerprint(root, descriptor);
  for (const file of ["Cargo.toml", "Cargo.lock", "crates/desktop.rs", "packaging/native/identity.rs",
    "vendor/gpui/patch.rs", "resources/reader-models/manifest.json", "native/computer-control/LICENSE"]) {
    await mkdir(join(root, file, ".."), { recursive: true });
    await writeFile(join(root, file), file);
    const next = await computeReleaseFingerprint(root, descriptor);
    assert.notEqual(next, digest, file);
    digest = next;
  }
  assert.deepEqual(LOCAL_VERIFICATION_STAGES.map((stage: { id: string }) => stage.id), ["dependencies", "check", "test", "desktop", "native"]);
});
