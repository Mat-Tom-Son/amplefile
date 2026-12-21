import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, readFileSync, readdirSync, readlinkSync, realpathSync } from "node:fs";
import { mkdtemp, rm, rmdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, relative } from "node:path";
import yaml from "js-yaml";
import mach from "../index-runtime-files.cjs";
import { frameworks, installer, json, minimum, model, nestedPrograms, root, signing, tool, updater, version } from "./config.mjs";

const sha256 = (path) => createHash("sha256").update(readFileSync(path)).digest("hex");
const plist = (path) => JSON.parse(tool("/usr/bin/plutil", ["-convert", "json", "-o", "-", path]));

function expectFields(actual, fields, name) {
  for (const [key, expected] of Object.entries(fields)) {
    assert.deepEqual(actual?.[key], expected, `${name} has the wrong ${key}.`);
  }
}

export function verifyNativeIdentity(target, info, inputs, expectedVersion = version) {
  expectFields(info, {
    CFBundleName: target.name, CFBundleDisplayName: target.name, CFBundleIdentifier: target.id,
    CFBundleExecutable: target.name, CFBundleShortVersionString: expectedVersion, CFBundleVersion: expectedVersion,
    CFBundlePackageType: "APPL", LSApplicationCategoryType: "public.app-category.productivity",
    LSMinimumSystemVersion: minimum.macOS, CFBundleIconName: "Icon", CFBundleIconFile: "icon.icns",
    AmpleFileBuildChannel: target.channel,
  }, "Mac Info.plist");
  // The 43.9.1 Squirrel patch rejects even "1.0.0" as an invalid current
  // version. Rust enforces strict upgrades at selection and again on handoff.
  assert(!Object.hasOwn(info, "ElectronSquirrelPreventDowngrades"), "Unexpected Squirrel version override.");
  expectFields(inputs, {
    version: 1, target: "macos-aarch64", channel: target.channel, productVersion: expectedVersion,
    appId: target.id, cliCommand: target.command,
  }, "Mac input manifest");
  assert(info.CFBundleDocumentTypes?.some((type) => type.LSHandlerRank === "Alternate"
    && type.LSItemContentTypes?.includes("public.folder")), "Finder folder support is missing.");
}

export function verifySignature(details, target, identifier, expected = signing(target.channel)) {
  if (identifier) assert(details.split("\n").includes(`Identifier=${identifier}`), `Wrong signing identifier for ${identifier}.`);
  assert(!details.includes("linker-signed"), "A binary was left with its linker signature.");
  if (target.channel === "smoke") {
    assert.match(details, /^Signature=adhoc$/m, "Expected an ad hoc smoke signature.");
    return;
  }
  verifyDeveloperSignature(details, expected);
  assert.match(details, /flags=.*\bruntime\b/, "The hardened runtime is missing.");
}

export function verifyDeveloperSignature(details, expected) {
  assert(details.split("\n").includes(`Authority=${expected.signer}`), "Expected the configured Developer ID Application signature.");
  assert(details.split("\n").includes(`TeamIdentifier=${expected.team}`), "The signing team differs.");
  assert.match(details, /^Timestamp=.+/m, "The secure timestamp is missing.");
}

function signatureDetails(path) {
  tool("/usr/bin/codesign", ["--verify", "--strict", path]);
  const result = spawnSync("/usr/bin/codesign", ["--display", "--verbose=4", path], { encoding: "utf8", timeout: 30_000 });
  assert.equal(result.status, 0, `Could not read the signature at ${path}.`);
  return result.stdout + result.stderr;
}

export function verifySignedDmg(path) {
  verifyDeveloperSignature(signatureDetails(path), signing("distribution"));
}

function inspectSignature(path, target, identifier, expected) {
  const details = signatureDetails(path);
  verifySignature(details, target, identifier, expected);
  return details.match(/^CDHash=([0-9a-f]{40})$/m)?.[1];
}

// Compare extracted bytes, relative links and executable bits. Do not
// follow links while walking the tree or accept a link out of the app.
export function bundleInventory(app) {
  const base = realpathSync(app);
  assert(lstatSync(app).isDirectory(), "Expected an application directory.");
  const tree = {};
  function visit(dir) {
    for (const item of readdirSync(dir, { withFileTypes: true })) {
      const file = join(dir, item.name);
      const name = relative(base, file);
      if (item.isSymbolicLink()) {
        const link = readlinkSync(file);
        assert(!link.startsWith("/") && realpathSync(file).startsWith(`${base}/`), `Unsafe bundle link ${name}.`);
        tree[name] = { link };
      } else if (item.isDirectory()) {
        visit(file);
      } else {
        assert(item.isFile(), `Unexpected special file ${name}.`);
        tree[name] = { sha256: sha256(file), executable: Boolean(lstatSync(file).mode & 0o111) };
      }
    }
  }
  visit(base);
  return tree;
}

export async function verifyArchive(archive, target, reference) {
  const scratch = await mkdtemp(join(tmpdir(), "af-zip-"));
  try {
    // Pass the real archive through the code that the next app uses before
    // handing the verified ZIP to the system installer.
    tool(join(target.app, "Contents/MacOS/amplefile-engine"), ["--verify-mac-archive", archive, minimum.macOS],
      { env: { HOME: scratch, TMPDIR: scratch, PATH: "/usr/bin:/bin", AMPLEFILE_DESKTOP_STATE_DIR: join(scratch, "profile") } });
    tool("/usr/bin/ditto", ["-x", "-k", archive, scratch]);
    const name = `${target.name}.app`;
    assert.deepEqual(readdirSync(scratch), [name], "Expected one app at the ZIP root.");
    assert.deepEqual(bundleInventory(join(scratch, name)), reference, "The ZIP payload differs from the verified app.");
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}

export function verifyMountedDmg(mount, target, reference) {
  const bundle = `${target.name}.app`;
  const visible = readdirSync(mount).filter(name => !name.startsWith("."));
  assert.deepEqual(visible.sort(), [bundle, "Applications"].sort(), "Unexpected items in the DMG.");
  const applications = join(mount, "Applications");
  assert(lstatSync(applications).isSymbolicLink() && readlinkSync(applications) === "/Applications",
    "DMG does not contain the Applications link.");
  assert([".background.tiff", ".background.png"].some(name => {
    const background = lstatSync(join(mount, name), { throwIfNoEntry: false });
    return background?.isFile() && background.size > 0;
  }), "DMG does not contain the custom background.");
  assert.deepEqual(bundleInventory(join(mount, bundle)), reference, "The DMG payload differs from the verified app.");
}

// Use our own mount point so a matching volume name never identifies an
// unrelated disk. Only remove an empty directory after a successful detach.
export async function verifyDmgContents(image, target, reference) {
  const mount = realpathSync(await mkdtemp(join(tmpdir(), "af-dmg-")));
  const original = lstatSync(mount).dev;
  try {
    tool("/usr/bin/hdiutil", ["attach", "-nobrowse", "-readonly", "-mountpoint", mount, image]);
    assert.notEqual(lstatSync(mount).dev, original, "The DMG did not mount.");
    verifyMountedDmg(mount, target, reference);
  } finally {
    if (lstatSync(mount).dev !== original) tool("/usr/bin/hdiutil", ["detach", mount]);
    if (existsSync(mount)) await rmdir(mount);
  }
}

// Checking a signature and the minimum OS does not tell us whether a binary
// will launch without the SDK, a package manager or a local build directory.
// Read each loader command, including weak libraries and run-path searches.
export function verifyLoadCommands(name, main, listing) {
  const libraries = [];
  const search = [];
  const commands = listing.split(/^Load command \d+\s*$/m).slice(1);
  for (const block of commands) {
    const cmd = block.match(/^\s*cmd\s+(LC_\S+)/m)?.[1];
    if (!cmd || !/(?:_DYLIB|_DYLINKER|_RPATH)$/.test(cmd)) continue;
    const path = block.match(/^\s*(?:name|path)\s+(.+) \(offset \d+\)\s*$/m)?.[1];
    assert(path, `Unreadable ${cmd} in ${name}.`);
    if (cmd === "LC_RPATH") {
      search.push(path);
    } else {
      const system = (path.startsWith("/System/Library/") || path.startsWith("/usr/lib/"))
        && !path.split("/").includes("..");
      const bundled = frameworks.some((framework) => path === `@rpath/${framework}.framework/${framework}`);
      assert(system || bundled, `Unexpected library in ${name}: ${path}`);
      libraries.push(path);
    }
  }
  assert(libraries.length, `No loader information for ${name}.`);
  // The desktop loads Squirrel dynamically. ShipIt also runs on its own.
  const expected = name === `MacOS/${main}` ? ["@executable_path/../Frameworks"]
    : name === `Frameworks/${installer}` ? ["@executable_path/../..", "@executable_path/../../../.."] : [];
  assert.deepEqual(search, expected, `Unexpected library search paths in ${name}.`);
  return { libraries, search };
}

function verifyBinaries(target, contents, inventory, signer) {
  const helper = "Helpers/AmpleFile Computer.app";
  const expected = new Map([
    [`MacOS/${target.name}`, target.id],
    ...nestedPrograms.map((file) => [`MacOS/${file}`, file === "amplefile-engine" ? `${target.id}.engine` : `${target.id}.${file}`]),
    [`${helper}/Contents/MacOS/bridge`, `${target.id}.computer`],
    ...frameworks.map((name) => [`Frameworks/${name}.framework/Versions/A/${name}`, null]),
    [`Frameworks/${installer}`, null],
  ]);
  const binaries = Object.keys(inventory).filter((file) => !inventory[file].link && mach.isMachO(join(contents, "..", file)));
  assert.deepEqual(binaries.sort(), [...expected.keys()].map((file) => `Contents/${file}`).sort(), "Unexpected native program inventory.");
  let engineHash;
  for (const [name, id] of expected) {
    const path = join(contents, name);
    assert.equal(tool("/usr/bin/lipo", ["-archs", path]), "arm64", `Unexpected architecture for ${name}.`);
    verifyLoadCommands(name, target.name, tool("/usr/bin/otool", ["-l", path]));
    const oldest = mach.machOMinimumSystemVersion(path);
    assert(oldest && mach.compareVersions(oldest, minimum.macOS) <= 0, `${name} is incompatible with macOS ${minimum.macOS}.`);
    const hash = inspectSignature(path, target, id, signer);
    if (name === "MacOS/amplefile-engine") engineHash = hash;
  }
  assert(engineHash, "The final Engine has no CodeDirectory hash.");
  for (const name of frameworks) inspectSignature(join(contents, "Frameworks", `${name}.framework`), target, null, signer);
  inspectSignature(join(contents, helper), target, `${target.id}.computer`, signer);
  return engineHash;
}

function verifyResources(target, contents, inputs, engineHash, expectedVersion) {
  const resources = join(contents, "Resources");
  for (const name of ["icon.icns", "Assets.car", "LICENSE", "DOCUMENT-READER-NOTICES.txt", "THIRD-PARTY-LICENSES.txt"]) {
    assert(lstatSync(join(resources, name)).size > 0, `Missing ${name}.`);
  }
  const feedFile = join(resources, "app-update.yml");
  if (target.channel === "distribution") {
    assert.deepEqual(yaml.load(readFileSync(feedFile, "utf8")), updater, "Unexpected update repository or cache.");
  } else {
    assert(!existsSync(feedFile), "Local and app-only packages must not enroll in updates.");
  }
  const helper = join(contents, "Helpers/AmpleFile Computer.app/Contents");
  expectFields(plist(join(helper, "Info.plist")), {
    CFBundleIdentifier: `${target.id}.computer`, CFBundleExecutable: "bridge",
    CFBundleDisplayName: `${target.name} Computer`, CFBundleShortVersionString: expectedVersion,
    LSMinimumSystemVersion: minimum.macOS, LSUIElement: true,
  }, "Computer Control");
  expectFields(json(join(helper, "Resources/source.json")), {
    schema: "amplefile.computer-helper-source.v2", protocolVersion: 7, implementation: "rust", engineCdhash: engineHash,
  }, "Computer Control seal");
  assert.equal(sha256(join(helper, "MacOS/bridge")), json(join(resources, "computer-helper/manifest.json")).binarySha256);
  const weights = join(resources, "index-model", model.file);
  assert.equal(lstatSync(weights).size, model.bytes);
  assert.equal(sha256(weights), model.sha256, "Wrong index weights.");
  assert.equal(sha256(join(contents, "MacOS/amplefile-engine")), inputs.files["amplefile-engine"].sha256);
  for (const file of ["index-model/LICENSE", "index-model/NOTICE.md", "DOCUMENT-READER-NOTICES.txt",
    ...readdirSync(join(root, "resources/index-model/licenses")).map((name) => `index-model/licenses/${name}`)]) {
    assert.equal(sha256(join(resources, file)), inputs.files[file]?.sha256, `Missing or changed ${file}.`);
  }
}

export function verifySearchResponse({ vector, baseline }, query = true) {
  const numbers = (array, length) => Array.isArray(array) && array.length === length && array.every(Number.isFinite);
  assert(
    numbers(vector, model.dimension) && Math.abs(Math.hypot(...vector) - 1) < 0.0001,
    "Smart Search returned an invalid embedding.",
  );
  if (!query) {
    assert.equal(baseline, null, "Document embeddings must not include query calibration.");
    return;
  }
  assert(
    Array.isArray(baseline) && baseline.length === 2 && baseline.every((pair) => numbers(pair, 2) && pair[1] > 0),
    "Smart Search returned invalid calibration data.",
  );
}

// Both startup paths must produce the same vectors, including when a
// short query is repeated after encoding an entire passage.
export function verifySearchSessions(queryFirst, indexFirst) {
  assert.equal(queryFirst.length, 3, "Expected three Smart Search replies.");
  assert.equal(indexFirst.length, 2, "Expected two Smart Search replies.");
  const [query, passage, repeated] = queryFirst;
  const [indexed, search] = indexFirst;
  for (const reply of [query, repeated, search]) verifySearchResponse(reply);
  for (const reply of [passage, indexed]) verifySearchResponse(reply, false);
  const similar = (a, b) => a.vector.reduce((sum, x, i) => sum + x * b.vector[i], 0) > 0.999;
  assert(similar(query, repeated) && similar(query, search), "Query embedding changed across indexing.");
  assert(similar(passage, indexed), "Document embedding changed across queries.");
  assert(!similar(query, passage), "The worker reused the previous embedding for a different input.");
}

async function probe(target, contents, expectedVersion, signer) {
  const home = await mkdtemp(join(tmpdir(), "af-probe-"));
  const profile = join(home, "profile");
  const env = { HOME: home, TMPDIR: home, PATH: "/usr/bin:/bin", AMPLEFILE_DESKTOP_STATE_DIR: profile, AMPLEFILE_CLI_STATE_DIR: profile };
  try {
    const cli = join(contents, "bin", target.command);
    assert.equal(readlinkSync(cli), "../MacOS/amplefile-cli");
    const record = JSON.parse(tool(cli, ["version", "--json"], { env }));
    assert.equal(record.ok, true);
    assert.equal(record.data?.version, expectedVersion);
    const identity = JSON.parse(tool(join(contents, "MacOS/amplefile-engine"), ["--verify-mac-package"], { env }));
    expectFields(identity, {
      appId: target.id, channel: target.channel, profile: target.name, version: expectedVersion,
      command: target.command, team: signer.team,
    }, "Packaged Engine");
    // Start the actual encoder with the packaged weights. This also runs its
    // reference-vector checks before answering the first local query.
    const worker = join(contents, "MacOS/amplefile-index-worker");
    const weights = join(contents, "Resources/index-model", model.file);
    const query = { text: "Which folder has the meeting notes?", query: true };
    const passage = { text: "At dawn the fishing boats left the harbor for the northern islands. ".repeat(60) };
    const session = (items) => {
      const input = items.map((value) => JSON.stringify(value) + "\n").join("");
      const result = tool(worker, [weights], { env: { ...env, GGML_METAL_DEVICES: "0" }, input });
      return result.trim().split("\n").map((line) => JSON.parse(line));
    };
    verifySearchSessions(session([query, passage, query]), session([passage, query]));
  } finally {
    await rm(home, { recursive: true, force: true });
  }
}

// Status inspects the signed bundle without running any of its programs.
export function inspectNativeApp(target, app = target.app, {
  checkNotarization = true, expectedVersion = version, signer = signing(target.channel),
} = {}) {
  assert(lstatSync(app, { throwIfNoEntry: false })?.isDirectory(), `Missing packaged application ${app}.`);
  const contents = join(app, "Contents");
  const inputs = json(join(contents, "Resources/input-manifest.json"));
  verifyNativeIdentity(target, plist(join(contents, "Info.plist")), inputs, expectedVersion);
  tool("/usr/bin/codesign", ["--verify", "--deep", "--strict", app]);
  inspectSignature(app, target, target.id, signer);
  const tree = bundleInventory(app);
  const engineHash = verifyBinaries(target, contents, tree, signer);
  verifyResources(target, contents, inputs, engineHash, expectedVersion);
  if (checkNotarization && target.channel !== "smoke") {
    tool("/usr/bin/xcrun", ["stapler", "validate", app]);
    tool("/usr/sbin/spctl", ["--assess", "--type", "execute", "--verbose=4", app]);
  }
  return { tree, contents, expectedVersion, signer };
}

export async function verifyNativeApp(target, app, options) {
  const { tree, contents, expectedVersion, signer } = inspectNativeApp(target, app, options);
  await probe(target, contents, expectedVersion, signer);
  return tree;
}
