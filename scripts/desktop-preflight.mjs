import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import builder from "../electron-builder.desktop.cjs";
import { matchesUnsignedEngine, verifyUnsignedEngine } from "./engine-package.mjs";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const failures = [];

assertSupportedNode();
assertPath("package.json");
assertPath("dist/web-local/index.html");
assertPath("dist/web-local/popover.html");
assertPath("dist/desktop/desktop/src/bootstrap.js");
assertPath("dist/desktop/desktop/src/main.js");
assertPath("dist/desktop/src/local/computer-control/index.js");
assertPath("resources/guides/set-up-connected-folder.md");
assertPath("dist/desktop/desktop/src/preload.cjs");
assertPath("dist/desktop/desktop/src/amplefile-agent-popover-preload.cjs");
assertPath("desktop/assets/icon.ico");
assertPath("desktop/assets/icon.png");
assertPath("desktop/assets/iconTemplate.png");
assertPath("desktop/assets/iconTemplate@2x.png");
if (desktopReleasePlatform() === "darwin") {
  assertPath("desktop/assets/icon.icns");
  assertPath("out/generated-assets/dmg-background.png");
  assertPath("desktop/cli/amplefile-cli.jxa.js");
  assertPath("out/computer-helper/AmpleFile Computer.app/Contents/MacOS/bridge");
  assertPath("out/computer-helper/AmpleFile Computer.app/Contents/Resources/source.json");
}
if (["darwin", "linux"].includes(desktopReleasePlatform())) {
  // The AmpleFile Engine and the Node that runs it (npm run engine:build).
  assertPath("out/engine/package/bin.mjs");
  assertPath("out/engine/package/node");
  assertPath("out/engine/package/LICENSE");
  assertPath("out/engine/package/LICENSE-node");
  assertPath("out/engine/package/LICENSE-npm");
  assertPath("out/engine/package/bin/npm");
  assertPath("out/engine/package/bin/npx");
  assertPath("out/engine/package/THIRD_PARTY_LICENSES.md");
  // The folder about to be shipped is the one the build finished and recorded.
  try {
    const built = JSON.parse(readFileSync(join(rootDir, "out", "engine", "build.json"), "utf8"));
    const engine = join(rootDir, "out", "engine", "package");
    if (desktopReleasePlatform() === "darwin") verifyUnsignedEngine(engine, built, builder.mac.minimumSystemVersion);
    else if (!matchesUnsignedEngine(engine, built)) failures.push("The Linux Engine differs from its build record.");
  } catch (error) {
    failures.push(`AmpleFile Engine preflight failed: ${error instanceof Error ? error.message : String(error)}`);
  }
}

await verifyIndexRuntime();

if (failures.length) {
  console.error("AmpleFile desktop preflight failed:\n");
  for (const failure of failures) console.error(`- ${failure}`);
  process.exit(1);
}

console.log("AmpleFile desktop preflight passed.");

function assertSupportedNode() {
  const [major = 0, minor = 0] = process.versions.node.split(".").map(Number);
  if (major < 22 || (major === 22 && minor < 19)) {
    failures.push(`Node ${process.versions.node} is unsupported; use Node 22.19.0 or newer.`);
  }
}

function assertPath(relativePath) {
  if (!existsSync(join(rootDir, relativePath))) failures.push(`Missing ${relativePath}.`);
}

function desktopReleasePlatform() {
  const configured = process.env.AMPLEFILE_DESKTOP_RELEASE_PLATFORM?.trim();
  return configured || process.platform;
}

/**
 * The index's model is in the build cache and is the pinned one, and
 * node-llama-cpp is the pinned version with the prebuilt binary for the
 * platform being packaged (docs/index-and-recall.md).
 */
async function verifyIndexRuntime() {
  const { indexEmbeddingModel, indexModelCachePath, indexModelMatches } = await import("./prepare-index-model.mjs");
  if (!await indexModelMatches(indexModelCachePath)) {
    failures.push(`The index model ${indexEmbeddingModel.file} is missing from out/index-model or does not match its pinned SHA-256; run npm run desktop:index-model.`);
  }
  const { nodeLlamaCppPlatformPackage, verifyMinimumSystemVersion } = createRequire(import.meta.url)("./index-runtime-files.cjs");
  const indexRuntime = JSON.parse(readFileSync(join(rootDir, "src", "shared", "index-runtime.json"), "utf8"));
  const packageVersion = (name) => JSON.parse(readFileSync(join(rootDir, "node_modules", name, "package.json"), "utf8")).version;
  try {
    const version = packageVersion("node-llama-cpp");
    if (version !== indexRuntime.nodeLlamaCpp) failures.push(`node-llama-cpp is ${version}; the index needs exactly ${indexRuntime.nodeLlamaCpp} (3.22.2 and 3.22.3 compute this model wrongly).`);
    const arch = process.env.AMPLEFILE_DESKTOP_RELEASE_ARCH?.trim() || process.arch;
    const platformPackage = nodeLlamaCppPlatformPackage(desktopReleasePlatform(), arch);
    if (platformPackage && packageVersion(platformPackage) !== version) failures.push(`${platformPackage} is ${packageVersion(platformPackage)}, not ${version}.`);
    // The system the binaries need is recorded beside the pinned version, and must be what they declare.
    if (platformPackage) failures.push(...verifyMinimumSystemVersion(join(rootDir, "node_modules", ...platformPackage.split("/"), "bins"), desktopReleasePlatform(), arch));
  } catch (error) {
    failures.push(`node-llama-cpp or its prebuilt binary package is missing: ${formatError(error)}`);
  }
}

function formatError(error) {
  return error instanceof Error ? error.message : String(error);
}
