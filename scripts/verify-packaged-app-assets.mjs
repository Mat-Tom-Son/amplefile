import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { createHash } from "node:crypto";
import { join, resolve } from "node:path";
import { enginePackageDigest, matchesUnsignedEngine } from "./engine-package.mjs";
import { fileURLToPath } from "node:url";
import { extractFile, listPackage } from "@electron/asar";
import electronFuses from "@electron/fuses";
import { verifyAsarFileIntegrity } from "./asar-integrity.mjs";
import { verifyPackagedRenderer } from "./verify-packaged-renderer.mjs";
import indexRuntimeFiles from "./index-runtime-files.cjs";

const { nodeLlamaCppBuildKit, nodeLlamaCppPlatformPackage, nodeLlamaCppUnusedPackages, verifyMinimumSystemVersion } = indexRuntimeFiles;

const { FuseV1Options, getCurrentFuseWire } = electronFuses;

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const identity = JSON.parse(readFileSync(join(rootDir, "src", "shared", "product-identity.json"), "utf8"));
const outDir = join(rootDir, "out");
const failures = [];
const WasmTrapHandlersFuse = 8;
const fuseDisabled = "0".charCodeAt(0);
const fuseEnabled = "1".charCodeAt(0);

const packageDirArgument = readArgument("--package-dir");
const packageDir = packageDirArgument ? resolve(rootDir, packageDirArgument) : findPackageDir();
if (!packageDir) {
  console.error(`${identity.productName} package verification failed: no unpacked app was found under out/.`);
  process.exit(1);
}
if (!existsSync(packageDir)) failures.push(`Packaged app directory does not exist: ${packageDir}.`);

const packagedPlatform = readArgument("--platform") ?? inferPackagedPlatform(packageDir);
const macAppBundleName = process.env.AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD === "1"
  ? `${identity.macSmokeProductName}.app`
  : `${identity.productName}.app`;
const macExecutableName = process.env.AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD === "1"
  ? identity.macSmokeProductName
  : identity.productName;
const appDir = packagedPlatform === "darwin" && !packageDir.endsWith(".app")
  ? join(packageDir, macAppBundleName)
  : packageDir;
const resourcesDir = packagedPlatform === "darwin"
  ? join(appDir, "Contents", "Resources")
  : join(appDir, "resources");
const binDir = packagedPlatform === "darwin" ? join(appDir, "Contents", "bin") : join(appDir, "bin");
const asarPath = join(resourcesDir, "app.asar");
const executablePath = packagedPlatform === "darwin"
  ? join(appDir, "Contents", "MacOS", macExecutableName)
  : join(appDir, packagedPlatform === "linux" ? identity.packageName : identity.productName);

assertPath(executablePath, `${identity.productName} executable`);
assertPath(asarPath, "app.asar");
assertPath(join(resourcesDir, "assets", "icon.png"), "desktop icon");
assertPath(join(resourcesDir, "assets", "iconTemplate.png"), "menu-bar template icon");
assertPath(join(resourcesDir, "assets", "iconTemplate@2x.png"), "menu-bar template icon (2x)");
assertPath(join(binDir, identity.cliCommand), `${identity.productName} CLI shell shim`);
if (packagedPlatform === "darwin") {
  assertPath(join(binDir, `${identity.cliCommand}-cli.jxa.js`), `${identity.productName} CLI macOS helper`);
  assertPath(join(resourcesDir, "Assets.car"), "macOS Icon Composer asset catalog");
  assertPath(join(resourcesDir, "icon.icns"), "legacy macOS application icon");
  try {
    const iconName = execFileSync("/usr/bin/plutil", ["-extract", "CFBundleIconName", "raw", join(appDir, "Contents", "Info.plist")], { encoding: "utf8" }).trim();
    if (iconName !== "Icon") failures.push(`Unexpected macOS asset catalog icon name: ${iconName}.`);
  } catch (error) { failures.push(`Could not verify the macOS asset catalog icon name: ${formatError(error)}`); }
  const computerHelper = join(resourcesDir, "computer-helper", "AmpleFile Computer.app", "Contents");
  assertPath(join(computerHelper, "MacOS", "bridge"), "included computer helper");
  assertPath(join(computerHelper, "Info.plist"), "computer helper identity");
  assertPath(join(computerHelper, "Resources", "icon.icns"), "computer helper icon");
  assertPath(join(computerHelper, "Resources", "LICENSE"), "computer helper license");
  assertPath(join(computerHelper, "Resources", "source.json"), "computer helper build record");
  try {
    // The helper was built from exactly the sources in this tree.
    const source = JSON.parse(readFileSync(join(computerHelper, "Resources", "source.json"), "utf8"));
    if (source.schema !== "amplefile.computer-helper-source.v2" || source.protocolVersion !== 7 || source.target !== "arm64-apple-macosx14.0") {
      failures.push("Computer helper build record is not the current schema; run npm run desktop:computer-helper.");
    }
    const paths = readdirSync(join(rootDir, "native", "computer-control")).filter((name) => name.endsWith(".swift")).map((name) => `native/computer-control/${name}`).sort();
    if (!Array.isArray(source.sources) || JSON.stringify(source.sources.map((item) => item.path).sort()) !== JSON.stringify(paths)
      || source.sources.some((item) => item.sha256 !== createHash("sha256").update(readFileSync(join(rootDir, item.path))).digest("hex"))) {
      failures.push("The computer helper was not built from this tree's native/computer-control sources.");
    }
    if (!readFileSync(join(computerHelper, "Resources", "LICENSE")).equals(readFileSync(join(rootDir, "native", "computer-control", "LICENSE")))) {
      failures.push("Computer helper license does not match native/computer-control/LICENSE.");
    }
    const plist = readFileSync(join(computerHelper, "Info.plist"), "utf8");
    for (const [key, value] of [["CFBundleIdentifier", "com.amplefile.desktop.computer"], ["CFBundleExecutable", "bridge"], ["CFBundleDisplayName", "AmpleFile Computer"], ["CFBundleIconFile", "icon.icns"]]) {
      if (!plist.includes(`<key>${key}</key><string>${value}</string>`)) failures.push(`Computer helper has an unexpected ${key}.`);
    }
    if (!readFileSync(join(computerHelper, "Resources", "icon.icns")).equals(readFileSync(join(rootDir, "desktop", "assets", "icon.icns")))) {
      failures.push("Computer helper icon does not match the AmpleFile application icon.");
    }
  } catch (error) { failures.push(`Could not verify computer helper provenance: ${formatError(error)}`); }
  if (existsSync(join(binDir, identity.cliCommand)) && !(statSync(join(binDir, identity.cliCommand)).mode & 0o111)) {
    failures.push(`${identity.productName} CLI shell shim is not executable.`);
  }
}

if (packagedPlatform === "linux") {
  assertPath(join(binDir, `${identity.cliCommand}-cli`), "native Linux CLI");
  if (existsSync(join(resourcesDir, "chrome-native-host"))) failures.push("Linux packages must not contain the removed Chrome host.");
  for (const [directory, binary, schema, protocolVersion] of [
    [binDir, `${identity.cliCommand}-cli`, "amplefile.linux-cli-source.v1", undefined],
    [join(resourcesDir, "computer-helper"), "linux-bridge", "amplefile.computer-helper-source.v1", 4],
    [join(resourcesDir, "wayland-helper"), "amplefile-wayland", "amplefile.wayland-helper-source.v1", 1],
    [join(resourcesDir, "clipboard-helper"), "amplefile-clipboard", "amplefile.clipboard-helper-source.v1", 1],
  ]) {
    try {
      const source = JSON.parse(readFileSync(join(directory, "source.json"), "utf8"));
      const bytes = readFileSync(join(directory, binary));
      if (source.schema !== schema || source.target !== "x86_64-unknown-linux-gnu"
        || (protocolVersion !== undefined && source.protocolVersion !== protocolVersion)
        || source.binarySha256 !== createHash("sha256").update(bytes).digest("hex")
        || !(statSync(join(directory, binary)).mode & 0o111)) failures.push(`Invalid Linux helper provenance: ${binary}.`);
    } catch (error) { failures.push(`Could not verify Linux helper ${binary}: ${formatError(error)}`); }
    assertPath(join(directory, "THIRD-PARTY-LICENSES.txt"), `${binary} dependency licenses`);
  }
  try {
    const manifest = JSON.parse(readFileSync(join(rootDir, "patches/included-tools/manifest.json"), "utf8"));
    const probe = manifest.find(entry => entry.package === "node-llama-cpp");
    for (const file of probe.files) {
      const bytes = extractFile(asarPath, `node_modules/${probe.package}/${file.path}`);
      if (createHash("sha256").update(bytes).digest("hex") !== file.after) failures.push(`Unreviewed index binding probe: ${file.path}.`);
    }
  } catch (error) { failures.push(`Could not verify the Linux index binding probe: ${formatError(error)}`); }
  if (existsSync(join(resourcesDir, "app-update.yml"))) failures.push("Linux candidates must not inherit the Mac update feed.");
}

// The AmpleFile Engine ships whole, as its build recorded it, beside the Node that runs it and
// its licenses, and that Node is the pinned version and runs from inside the bundle.
if (["darwin", "linux"].includes(packagedPlatform)) {
  const engineDir = join(resourcesDir, "engine");
  for (const [file, label] of [["bin.mjs", "AmpleFile Engine entry"], ["node", "AmpleFile Engine Node"], ["LICENSE", "AmpleFile Engine upstream license"], ["LICENSE-node", "Node license"], ["LICENSE-npm", "npm license"], ["bin/npm", "Engine npm launcher"], ["bin/npx", "Engine npx launcher"], ["THIRD_PARTY_LICENSES.md", "AmpleFile Engine package licenses"]]) {
    assertPath(join(engineDir, file), label);
  }
  if (existsSync(join(engineDir, "node")) && existsSync(join(engineDir, "bin.mjs"))) {
    const built = JSON.parse(readFileSync(join(rootDir, "out", "engine", "build.json"), "utf8"));
    if (packagedPlatform === "linux" ? !matchesUnsignedEngine(engineDir, built) : built.signedResourceDigest !== enginePackageDigest(engineDir, { afterSigning: true })) {
      failures.push("The packaged AmpleFile Engine is not the one its build recorded: a file was added, changed or left out.");
    } else {
      const ran = spawnSync(join(engineDir, "node"), ["--version"], { encoding: "utf8" });
      if (ran.status !== 0 || ran.stdout.trim() !== `v${built.nodeVersion}`) {
        failures.push(`The packaged AmpleFile Engine Node is not the pinned ${built.nodeVersion}: ${ran.error?.message ?? (ran.stdout.trim() || ran.stderr.trim())}.`);
      }
      if (spawnSync(join(engineDir, "node"), [join(engineDir, "bin.mjs"), "--version"], { encoding: "utf8" }).status !== 0) {
        failures.push("The packaged AmpleFile Engine does not start on its own Node.");
      }
    }
  }
}

// The index's model ships outside the archive, beside its licence, and is
// exactly the pinned file (docs/index-and-recall.md).
{
  const model = JSON.parse(readFileSync(join(rootDir, "src", "shared", "index-embedding-model.json"), "utf8"));
  const modelPath = join(resourcesDir, "index-model", model.file);
  assertPath(join(resourcesDir, "index-model", "LICENSE"), "index model licence");
  assertPath(join(resourcesDir, "index-model", "NOTICE.md"), "index model attribution");
  // The licences of the embedding and OCR runtimes and their vendored code.
  for (const name of ["llama.cpp-and-ggml.txt", "nlohmann-json.txt", "cpp-httplib.txt", "sheredom-subprocess.txt", "node-llama-cpp.txt", "onnxruntime.txt", "onnxruntime-third-party.txt"]) {
    assertPath(join(resourcesDir, "index-model", "licenses", name), `index runtime licence ${name}`);
  }
  if (!existsSync(modelPath)) failures.push(`Missing index model: ${modelPath}.`);
  else if (statSync(modelPath).size !== model.bytes || createHash("sha256").update(readFileSync(modelPath)).digest("hex") !== model.sha256) {
    failures.push(`The packaged index model does not match its pinned SHA-256: ${modelPath}.`);
  }
  // llama.cpp's prebuilt binary is unpacked, where native code can load it.
  const platformPackage = nodeLlamaCppPlatformPackage(packagedPlatform, process.env.AMPLEFILE_DESKTOP_RELEASE_ARCH?.trim() || process.arch);
  if (platformPackage) {
    const bins = join(resourcesDir, "app.asar.unpacked", "node_modules", ...platformPackage.split("/"), "bins");
    const addons = existsSync(bins) ? readdirSync(bins, { recursive: true }).map(String).filter((path) => path.endsWith("llama-addon.node")) : [];
    if (!addons.length) failures.push(`llama.cpp's prebuilt addon is not unpacked under ${bins}.`);
    // The shipped binaries need exactly the system recorded for them (src/shared/index-runtime.json).
    failures.push(...verifyMinimumSystemVersion(bins, packagedPlatform, process.env.AMPLEFILE_DESKTOP_RELEASE_ARCH?.trim() || process.arch));
  }
}

if (existsSync(executablePath) && ["darwin", "linux"].includes(packagedPlatform)) {
  try {
    const wire = await getCurrentFuseWire(executablePath);
    const expectedFuses = new Map([
      [FuseV1Options.RunAsNode, fuseDisabled],
      [FuseV1Options.EnableCookieEncryption, fuseEnabled],
      [FuseV1Options.EnableNodeOptionsEnvironmentVariable, fuseDisabled],
      [FuseV1Options.EnableNodeCliInspectArguments, fuseDisabled],
      [FuseV1Options.EnableEmbeddedAsarIntegrityValidation, fuseEnabled],
      [FuseV1Options.OnlyLoadAppFromAsar, fuseEnabled],
      [FuseV1Options.LoadBrowserProcessSpecificV8Snapshot, fuseDisabled],
      [FuseV1Options.GrantFileProtocolExtraPrivileges, fuseDisabled],
      [WasmTrapHandlersFuse, fuseEnabled],
    ]);
    for (const [fuse, expected] of expectedFuses) {
      const name = fuse === WasmTrapHandlersFuse ? "WasmTrapHandlers" : FuseV1Options[fuse];
      if (wire[fuse] !== expected) failures.push(`Electron fuse ${name} is not in the required state.`);
    }
  } catch (error) {
    failures.push(`Could not inspect Electron security fuses: ${formatError(error)}`);
  }
}

if (existsSync(asarPath)) {
  try { verifyAsarFileIntegrity(asarPath); }
  catch (error) { failures.push(formatError(error)); }
  // The renderer is code: it ships inside the archive the integrity fuse
  // validates, never as loose files in Resources, and the archive holds
  // exactly the renderer this tree built.
  try { failures.push(...verifyPackagedRenderer({ asarPath, resourcesDir, rendererBuildDir: join(rootDir, "dist", "web-local") })); }
  catch (error) { failures.push(`Could not verify the packaged renderer: ${formatError(error)}`); }
  const entries = new Set(listPackage(asarPath).map(normalizeAsarPath));
  for (const required of [
    "/package.json",
    "/LICENSE",
    "/dist/desktop/desktop/src/bootstrap.js",
    "/dist/desktop/desktop/src/main.js",
    "/dist/desktop/desktop/src/computer-helper-installation.js",
    "/dist/desktop/src/local/computer-control/index.js",
    "/dist/desktop/desktop/src/preload.cjs",
    "/dist/desktop/desktop/src/amplefile-agent-popover-preload.cjs",
    "/node_modules/electron-updater/package.json",
    "/node_modules/jszip/package.json",
    "/resources/guides/set-up-connected-folder.md",
    "/dist/desktop/src/local/computer-control/helper.js",
    "/dist/desktop/src/local/computer-control/bundle-digest.js",
    "/dist/desktop/src/local/computer-control/session.js",
    ...["pdf-lib", "pdfjs-dist", "@napi-rs/canvas"].map((name) => `/node_modules/${name}/package.json`),
    // The index worker's and the PDF reader's entries run from the archive as utility processes, under the fuses.
    "/dist/desktop/src/local/index/index-worker.js",
    "/dist/desktop/src/local/index/reader-process.js",
    "/node_modules/pdfjs-dist/legacy/build/pdf.worker.mjs",
    "/dist/desktop/src/local/index/picture-labels.js",
    "/dist/desktop/src/local/index/picture-label-process.js",
    "/node_modules/esearch-ocr/dist/esearch-ocr.js",
    "/node_modules/onnxruntime-web/dist/ort.node.min.mjs",
    "/node_modules/onnxruntime-web/dist/ort-wasm-simd-threaded.mjs",
    "/node_modules/onnxruntime-web/dist/ort-wasm-simd-threaded.wasm",
    "/node_modules/paddle-ocr-onnx-models/models/ch_PP-OCRv4_det_infer.onnx",
    "/node_modules/paddle-ocr-onnx-models/models/en_PP-OCRv4_rec.onnx",
    "/node_modules/node-llama-cpp/package.json",
    "/node_modules/node-llama-cpp/dist/index.js",
  ]) {
    if (!entries.has(required)) failures.push(`app.asar is missing ${required}.`);
  }
  if (existsSync(join(resourcesDir, "app.asar.unpacked", "dist", "desktop", "src", "local", "index", "index-worker.js"))) {
    failures.push("The index worker's entry must stay inside app.asar, not unpacked.");
  }
  for (const entry of nodeLlamaCppBuildKit) {
    const path = `/node_modules/node-llama-cpp/${entry}`;
    if (entries.has(path)) failures.push(`app.asar holds node-llama-cpp's source build kit (${path}); the app only loads the prebuilt binary.`);
  }
  for (const name of nodeLlamaCppUnusedPackages) {
    if (entries.has(`/node_modules/${name}`) || existsSync(join(resourcesDir, "app.asar.unpacked", "node_modules", name))) {
      failures.push(`The app ships ${name}, which the index never loads.`);
    }
  }
  for (const externalOnly of [
    `/bin/${identity.cliCommand}`,
    `/bin/${identity.cliCommand}-cli.jxa.js`,
    `/desktop/cli/${identity.cliCommand}`,
    `/desktop/cli/${identity.cliCommand}-cli.jxa.js`,
  ]) {
    if (entries.has(externalOnly)) failures.push(`CLI shim must remain outside app.asar: ${externalOnly}.`);
  }

  try {
    const packaged = JSON.parse(extractFile(asarPath, "package.json").toString("utf8"));
    if (packaged.name !== identity.packageName) failures.push(`Packaged npm name is ${packaged.name ?? "missing"}.`);
    if (packaged.productName !== identity.productName) failures.push(`Packaged product name is ${packaged.productName ?? "missing"}.`);
    const expectedBuildChannel = process.env.AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD === "1" ? "mac-local-smoke" : "production";
    if (packaged.ampleFileBuildChannel !== expectedBuildChannel) {
      failures.push(`Packaged build channel is ${packaged.ampleFileBuildChannel ?? "missing"}; expected ${expectedBuildChannel}.`);
    }
  } catch (error) {
    failures.push(`Could not inspect packaged package.json: ${formatError(error)}`);
  }
}

if (failures.length) {
  console.error(`${identity.productName} package verification failed:\n`);
  for (const failure of failures) console.error(`- ${failure}`);
  process.exit(1);
}

console.log(`Verified packaged ${identity.productName} app at ${packageDir}.`);

function findPackageDir() {
  const builderDir = join(outDir, "builder");
  if (!existsSync(builderDir)) return null;
  const candidates = readdirSync(builderDir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && /^mac(?:-|$)/.test(entry.name))
    .map((entry) => join(builderDir, entry.name));
  return candidates[0] ?? null;
}

function inferPackagedPlatform(packagePath) {
  if (packagePath.endsWith(".app") || existsSync(join(packagePath, `${identity.productName}.app`)) || existsSync(join(packagePath, `${identity.macSmokeProductName}.app`))) return "darwin";
  return process.platform;
}

function readArgument(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}

function assertPath(path, label) {
  if (!existsSync(path)) failures.push(`Missing ${label}: ${path}.`);
}

function normalizeAsarPath(path) {
  const normalized = path.replaceAll("\\", "/");
  return normalized.startsWith("/") ? normalized : `/${normalized}`;
}

function formatError(error) {
  return error instanceof Error ? error.message : String(error);
}
