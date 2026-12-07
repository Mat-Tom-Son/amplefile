/**
 * Builds the AmpleFile Engine: the server that runs Pi, Codex, Claude Code and
 * other agent harnesses as outside processes, behind one protocol.
 *
 * The engine is T3 Code's server (MIT, T3 Tools Inc.) at one pinned commit,
 * renamed and with its Chat tools scoped to AmpleFile. This script is the whole
 * fork: it fetches that commit, applies the rename in scripts/engine-rename.mjs,
 * the module replacements in scripts/engine-overrides/ and the edits in
 * scripts/engine-edits.mjs, builds the server with upstream's own tooling, and
 * refuses a build that still carries an upstream product name.
 * Moving to a newer upstream is a change to UPSTREAM_COMMIT.
 *
 * The engine ships with the Node that runs it. A packaged app is locked so it
 * cannot act as Node itself, and the engine starts Node for its own helpers, so
 * the build fetches the official Node upstream pins, checks it against the
 * SHA-256 below, and puts Node and its npm beside the server.
 *
 * A build whose inputs have not changed is kept: the script says so and stops.
 *
 * Output, all under the ignored out/engine/:
 *   upstream/                      the renamed checkout and its dependencies
 *   upstream/apps/server/dist/     the built server, with its source maps
 *   node-<version>.tar.gz          the verified Node download, kept between builds
 *   package/                       the engine as the app runs and ships it:
 *                                  the built server, its runtime dependencies, `node`, and
 *                                  their licenses; bin.mjs is the entry
 *   build.json                     what was built, for the app to find and the
 *                                  packaging checks to compare against
 *
 * Usage: npm run engine:build
 */
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { applyEngineEdit, engineEdits } from "./engine-edits.mjs";
import { engineBundleEnvironment, engineNodeDigest, enginePackageDigest, matchesUnsignedEngine } from "./engine-package.mjs";
import { stageEngineDependencies } from "./engine-runtime-dependencies.mjs";
import { forbiddenNamesIn, renameEngineSource } from "./engine-rename.mjs";

const UPSTREAM_REPOSITORY = "https://github.com/pingdotgg/t3code.git";
const UPSTREAM_COMMIT = "b341950939111e0803ed6e4b4912dcdc303e38f8";
/** Upstream pins its package manager; the build uses that exact one. */
const UPSTREAM_PNPM = "pnpm@12.14.0";

/** SHA-256 of the official Node archive for each supported desktop. */
const nodeArchives = {
  "darwin-arm64": "aec2514ea1ceb2ba52455e9ec65986f6749a06dd759e5db2a72e6889668c9735",
  "linux-x64": "518674de2b621728a5e4486f5fb3b7d2900bb3cc4aa97969edaa463db99f9778",
};
const target = `${process.platform}-${process.arch}`;
if (!Object.hasOwn(nodeArchives, target)) throw new Error(`Unsupported AmpleFile Engine platform: ${target}.`);
const nodeVersion = "26.13.1";
const NODE = { version: nodeVersion, archive: `node-v${nodeVersion}-${target}`, sha256: nodeArchives[target] };

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const engineRoot = join(root, "out", "engine");
const checkout = join(engineRoot, "upstream");
const server = join(checkout, "apps", "server");
const packaged = join(engineRoot, "package");
const record = join(engineRoot, "build.json");

const TEXT_FILE = /\.(?:[cm]?[jt]sx?|json|md|mdx|sql|txt|html|css|ya?ml|toml|sh|rs|swift|kt|plist)$/;
/** Lockfiles name packages by their published names; a rename there breaks the install. */
const LEFT_ALONE = /(?:^|\/)(?:pnpm-lock\.yaml|package-lock\.json|LICENSE|TRADEMARK\.md)$/;

function run(command, args, cwd, env = process.env) {
  execFileSync(command, args, { cwd, env, stdio: "inherit" });
}

function git(...args) {
  return execFileSync("git", args, { cwd: checkout, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
}

function checkOutUpstream() {
  mkdirSync(checkout, { recursive: true });
  if (!existsSync(join(checkout, ".git"))) {
    git("init", "--quiet");
    git("remote", "add", "origin", UPSTREAM_REPOSITORY);
  }
  try {
    git("cat-file", "-e", `${UPSTREAM_COMMIT}^{commit}`);
  } catch {
    run("git", ["fetch", "--quiet", "--depth", "1", "origin", UPSTREAM_COMMIT], checkout);
  }
  // Back to the pinned source exactly, so the rename always starts from upstream's own text.
  git("checkout", "--quiet", "--force", "--detach", UPSTREAM_COMMIT);
}

function renameCheckout() {
  let changed = 0;
  // The server and the workspace packages it is built from; upstream's other apps are never built.
  for (const file of git("ls-files", "-z", "--", "apps/server", "packages").split("\0")) {
    if (!file || !TEXT_FILE.test(file) || LEFT_ALONE.test(file)) continue;
    const path = join(checkout, file);
    const before = readFileSync(path, "utf8");
    const after = renameEngineSource(before);
    if (after === before) continue;
    writeFileSync(path, after);
    changed += 1;
  }
  return changed;
}

function leftoverNames() {
  const found = [];
  const dist = join(server, "dist");
  for (const file of readdirSync(dist)) {
    if (!file.endsWith(".mjs")) continue;
    for (const name of forbiddenNamesIn(readFileSync(join(dist, file), "utf8"))) found.push(`${file}: ${name}`);
  }
  return found;
}

const sha256 = bytes => createHash("sha256").update(bytes).digest("hex");

/** Everything the build is made from: the pins above and the files that define the fork. */
function buildInputs() {
  const hash = createHash("sha256").update(JSON.stringify([UPSTREAM_COMMIT, UPSTREAM_PNPM, NODE]));
  const scripts = join(root, "scripts");
  const files = ["build-engine.mjs", "engine-package.mjs", "engine-runtime-dependencies.mjs", "check-engine-start.ts", "../src/local/engine/engine-supervisor.ts", "../src/local/engine/copilot.ts", "../src/local/engine/pi-install.ts", "../src/shared/harness-setup.ts", "engine-rename.mjs", "engine-edits.mjs", ...readdirSync(join(scripts, "engine-overrides"), { recursive: true }).map(file => join("engine-overrides", file)).sort()];
  for (const file of files) {
    const path = join(scripts, file);
    if (statSync(path).isFile()) hash.update(file).update(readFileSync(path));
  }
  return hash.digest("hex");
}

/** The official Node archive, downloaded once and checked against its pinned SHA-256 every time. */
async function verifiedNodeArchive() {
  const archive = join(engineRoot, `${NODE.archive}.tar.gz`);
  if (existsSync(archive) && sha256(readFileSync(archive)) === NODE.sha256) return archive;
  const url = `https://nodejs.org/dist/v${NODE.version}/${NODE.archive}.tar.gz`;
  console.log(`Fetching ${url}…`);
  const response = await fetch(url, { signal: AbortSignal.timeout(10 * 60_000) });
  if (!response.ok) throw new Error(`Could not fetch Node ${NODE.version}: nodejs.org answered ${response.status}.`);
  const bytes = Buffer.from(await response.arrayBuffer());
  if (sha256(bytes) !== NODE.sha256) throw new Error(`The Node ${NODE.version} download does not match its pinned SHA-256 ${NODE.sha256}.`);
  writeFileSync(archive, bytes);
  return archive;
}

/**
 * The license of every package the server is built from, as pnpm reads them from the installed
 * packages: the built server carries their code inside its own files.
 */
function thirdPartyLicenses() {
  const listed = JSON.parse(execFileSync("npx", ["--yes", UPSTREAM_PNPM, "licenses", "list", "--prod", "--json", "--filter", "t3..."], { cwd: checkout, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 }));
  const packages = Object.values(listed).flat().sort((left, right) => left.name.localeCompare(right.name));
  const sections = packages.map(entry => {
    const folder = entry.paths?.[0];
    const file = folder && existsSync(folder) ? readdirSync(folder).filter(name => /^(?:licen[sc]e|copying|notice)/i.test(name)).sort()[0] : undefined;
    const text = file ? readFileSync(join(folder, file), "utf8").trim() : "This package ships no license file. See its page for its terms.";
    return [`## ${entry.name} ${entry.versions.join(", ")}`, "", `License: ${entry.license}${entry.homepage ? `\nPage: ${entry.homepage}` : ""}`, "", text].join("\n");
  });
  return `# Licenses of the packages built into the AmpleFile Engine\n\n${sections.join("\n\n")}\n`;
}

/** Stage only Node, its npm distribution and their licenses from the verified archive. */
async function addNode(packaged) {
  const archive = await verifiedNodeArchive();
  const unpacked = join(engineRoot, "node-unpacked");
  rmSync(unpacked, { recursive: true, force: true });
  mkdirSync(unpacked);
  run("tar", ["-xzf", archive, "-C", unpacked, "--strip-components", "1", `${NODE.archive}/bin/node`, `${NODE.archive}/LICENSE`, `${NODE.archive}/lib/node_modules/npm`], engineRoot);
  const nodeSha256 = engineNodeDigest(join(unpacked, "bin"));
  cpSync(join(unpacked, "bin", "node"), join(packaged, "node"));
  cpSync(join(unpacked, "LICENSE"), join(packaged, "LICENSE-node"));
  const npm = "lib/node_modules/npm";
  cpSync(join(unpacked, npm), join(packaged, npm), { recursive: true });
  cpSync(join(unpacked, npm, "LICENSE"), join(packaged, "LICENSE-npm"));
  mkdirSync(join(packaged, "bin"));
  for (const command of ["node", "npm", "npx"]) {
    // Resolve from the launcher so moving or renaming the .app works, including paths with spaces.
    const cli = command === "node" ? "" : ` "\${0%/*}/../${npm}/bin/${command}-cli.js"`;
    writeFileSync(join(packaged, "bin", command), `#!/bin/sh\nexec "\${0%/*}/../node"${cli} "$@"\n`, { mode: 0o755 });
  }
  rmSync(unpacked, { recursive: true, force: true });
  return nodeSha256;
}

/** The record of a finished build whose folder is still exactly what was built, or null. */
function finishedBuild(inputs) {
  if (!existsSync(record)) return null;
  try {
    const built = JSON.parse(readFileSync(record, "utf8"));
    return built.inputs === inputs && matchesUnsignedEngine(packaged, built) ? built : null;
  } catch {
    // An unreadable record or unexpected package entry is a cache miss.
    return null;
  }
}

const inputs = buildInputs();
if (finishedBuild(inputs)) {
  console.log(`AmpleFile Engine is already built from ${UPSTREAM_COMMIT.slice(0, 12)}: ${join(packaged, "bin.mjs")}`);
  process.exit(0);
}

mkdirSync(engineRoot, { recursive: true });
// From here until the new record is written there is no finished build: a run that stops midway leaves none to mistake for one.
rmSync(record, { force: true });
checkOutUpstream();
const renamedFiles = renameCheckout();
console.log(`Renamed ${renamedFiles} upstream files.`);

// Whole modules AmpleFile replaces, then the single-spot edits. Both come after the rename, so they are written against the renamed text.
cpSync(join(root, "scripts", "engine-overrides"), checkout, { recursive: true });
for (const edit of engineEdits) {
  const path = join(checkout, edit.file);
  writeFileSync(path, applyEngineEdit(readFileSync(path, "utf8"), edit));
}
console.log(`Applied ${engineEdits.length} edits and the module overrides.`);

// Only the server and the workspace packages it uses; upstream's own apps are not built.
run("npx", ["--yes", UPSTREAM_PNPM, "install", "--filter", "t3...", "--frozen-lockfile"], checkout);
const serverVersion = JSON.parse(readFileSync(join(server, "package.json"), "utf8")).version;
run("npx", ["--yes", UPSTREAM_PNPM, "run", "build:bundle"], server, engineBundleEnvironment(serverVersion));

const leftovers = leftoverNames();
if (leftovers.length) {
  throw new Error(`The built engine still carries an upstream product name:\n  ${leftovers.slice(0, 20).join("\n  ")}`);
}

// Assemble beside the finished payload. Only publish its record after an isolated desktop start.
const staged = `${packaged}.new`;
rmSync(staged, { recursive: true, force: true });
cpSync(join(server, "dist"), staged, { recursive: true, filter: source => !source.endsWith(".map") });
cpSync(join(checkout, "LICENSE"), join(staged, "LICENSE"));
// Node looks for the nearest package.json above each module. One here ends that search inside the payload, so an
// app kept in Downloads, Desktop or Documents never waits on macOS's folder-access prompt before the engine listens.
writeFileSync(join(staged, "package.json"), `${JSON.stringify({ name: "amplefile-engine", version: serverVersion, private: true, type: "module" }, null, 2)}\n`);
const runtimeLicenses = await stageEngineDependencies(checkout, staged, directory => {
  run("npx", ["--yes", UPSTREAM_PNPM, "install", "--prod", "--frozen-lockfile", "--ignore-scripts"], directory);
});
writeFileSync(join(staged, "THIRD_PARTY_LICENSES.md"), thirdPartyLicenses() + runtimeLicenses);
const nodeSha256 = await addNode(staged);
run(process.execPath, ["--import", "tsx", "scripts/check-engine-start.ts", staged], root);
rmSync(packaged, { recursive: true, force: true });
renameSync(staged, packaged);

const entry = join(packaged, "bin.mjs");
const built = {
  upstreamRepository: UPSTREAM_REPOSITORY, upstreamCommit: UPSTREAM_COMMIT, nodeVersion: NODE.version, nodeSha256, inputs,
  packageDigest: enginePackageDigest(packaged),
  signedResourceDigest: enginePackageDigest(packaged, { afterSigning: true }),
};
writeFileSync(record, `${JSON.stringify(built, null, 2)}\n`);
console.log(`AmpleFile Engine built from ${UPSTREAM_COMMIT.slice(0, 12)}, with Node ${NODE.version}: ${entry}`);
