import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { enginePackageDigest } from "./engine-package.mjs";
import {
  FileCredentialStore,
  DefaultResourceLoader,
  ModelRuntime,
  SessionManager,
  SettingsManager,
  createAgentSession,
} from "@earendil-works/pi-coding-agent";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const failures = [];

assertSupportedNode();
assertPath("package.json");
assertPath("dist/web-local/index.html");
assertPath("dist/web-local/popover.html");
assertPath("dist/desktop/desktop/src/bootstrap.js");
assertPath("dist/desktop/desktop/src/main.js");
assertPath("dist/desktop/src/local/agent/computer-control.js");
assertPath("resources/computer-control/index.ts");
assertPath("resources/guides/set-up-connected-folder.md");
assertPath("dist/desktop/desktop/src/preload.cjs");
assertPath("dist/desktop/desktop/src/model-context-preload.cjs");
assertPath("dist/desktop/desktop/src/model-context-window.js");
assertPath("dist/desktop/desktop/src/amplefile-agent-popover-preload.cjs");
assertPath("desktop/assets/icon.ico");
assertPath("desktop/assets/icon.png");
assertPath("desktop/assets/iconTemplate.png");
assertPath("desktop/assets/iconTemplate@2x.png");
if (desktopReleasePlatform() === "darwin") {
  assertPath("desktop/assets/icon.icns");
  assertPath("out/generated-assets/dmg-background.png");
  assertPath("desktop/cli/amplefile-cli.jxa.js");
  assertPath("out/included-tools/computer-helper/amplefile Computer.app/Contents/MacOS/bridge");
  assertPath("out/included-tools/computer-helper/amplefile Computer.app/Contents/Resources/source.json");
  // The AmpleFile Engine and the Node that runs it (npm run engine:build).
  assertPath("out/engine/package/bin.mjs");
  assertPath("out/engine/package/node");
  assertPath("out/engine/package/LICENSE");
  assertPath("out/engine/package/LICENSE-node");
  assertPath("out/engine/package/THIRD_PARTY_LICENSES.md");
  // The folder about to be shipped is the one the build finished and recorded.
  try {
    const built = JSON.parse(readFileSync(join(rootDir, "out", "engine", "build.json"), "utf8"));
    if (built.packageDigest !== enginePackageDigest(join(rootDir, "out", "engine", "package"))) {
      failures.push("out/engine/package is not the AmpleFile Engine its build recorded; run npm run engine:build.");
    }
  } catch (error) {
    failures.push(`The AmpleFile Engine build record cannot be read; run npm run engine:build: ${error instanceof Error ? error.message : String(error)}`);
  }
}

verifyPiDependencyNormalization();
await verifyIndexRuntime();
await verifyNativePiResources();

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

function verifyPiDependencyNormalization() {
  const piDir = join(rootDir, "node_modules", "@earendil-works", "pi-coding-agent");
  const expectedVersions = new Map([
    ["brace-expansion", "5.0.12"],
    ["protobufjs", "7.6.5"],
    ["undici", "8.12.4"],
  ]);
  for (const [name, expectedVersion] of expectedVersions) {
    try {
      const piRequire = createRequire(join(piDir, "package.json"));
      const resolvedPackage = piRequire(`${name}/package.json`);
      if (resolvedPackage.version !== expectedVersion) {
        failures.push(`Pi resolves ${name} ${resolvedPackage.version}; expected the reviewed ${expectedVersion} fix.`);
      }
    } catch (error) {
      failures.push(`Pi ${name} normalization check failed: ${formatError(error)}`);
    }
  }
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

async function verifyNativePiResources() {
  const fixtureRoot = await mkdtemp(join(tmpdir(), "amplefile-pi-preflight-"));
  const projectDir = join(fixtureRoot, "project");
  const agentDir = join(fixtureRoot, "agent");
  try {
    await Promise.all([
      mkdir(join(projectDir, ".pi", "extensions"), { recursive: true }),
      mkdir(join(projectDir, ".pi", "skills", "project-preflight"), { recursive: true }),
      mkdir(join(projectDir, ".agents", "skills", "portable-preflight"), { recursive: true }),
      mkdir(join(agentDir, "extensions"), { recursive: true }),
      mkdir(join(agentDir, "skills", "global-preflight"), { recursive: true }),
    ]);

    await Promise.all([
      writeFile(
        join(projectDir, ".pi", "extensions", "project-preflight.js"),
        `export default function (pi) { pi.registerCommand("project-preflight", { description: "Project extension fixture", handler: async () => {} }); }\n`,
        "utf8",
      ),
      writeFile(
        join(agentDir, "extensions", "global-preflight.js"),
        `export default function (pi) { pi.registerCommand("global-preflight", { description: "Global extension fixture", handler: async () => {} }); }\n`,
        "utf8",
      ),
      writeFile(
        join(projectDir, ".pi", "skills", "project-preflight", "SKILL.md"),
        `---\nname: project-preflight\ndescription: Confirms trusted project skill discovery.\n---\n\nProject skill fixture.\n`,
        "utf8",
      ),
      writeFile(
        join(projectDir, ".agents", "skills", "portable-preflight", "SKILL.md"),
        `---\nname: portable-preflight\ndescription: Confirms portable Agent Skill discovery.\n---\n\nPortable skill fixture.\n`,
        "utf8",
      ),
      writeFile(
        join(agentDir, "skills", "global-preflight", "SKILL.md"),
        `---\nname: global-preflight\ndescription: Confirms global skill discovery.\n---\n\nGlobal skill fixture.\n`,
        "utf8",
      ),
      writeFile(join(projectDir, "AGENTS.md"), "# Project context fixture\n", "utf8"),
    ]);

    const settingsManager = SettingsManager.create(projectDir, agentDir, { projectTrusted: true });
    const resourceLoader = new DefaultResourceLoader({ cwd: projectDir, agentDir, settingsManager });
    await resourceLoader.reload();

    const extensions = resourceLoader.getExtensions();
    if (extensions.errors.length) {
      failures.push(`Pi extension discovery failed: ${extensions.errors.map((item) => `${item.path}: ${item.error}`).join("; ")}`);
    }
    const commandNames = new Set(
      extensions.extensions.flatMap((extension) => Array.from(extension.commands.keys())),
    );
    for (const expected of ["global-preflight", "project-preflight"]) {
      if (!commandNames.has(expected)) failures.push(`Pi did not load the ${expected} extension command.`);
    }

    const skillNames = new Set(resourceLoader.getSkills().skills.map((skill) => skill.name));
    for (const expected of ["global-preflight", "project-preflight", "portable-preflight"]) {
      if (!skillNames.has(expected)) failures.push(`Pi did not discover the ${expected} skill.`);
    }
    if (!resourceLoader.getAgentsFiles().agentsFiles.some((file) => file.path.endsWith("AGENTS.md"))) {
      failures.push("Pi did not load trusted project context files.");
    }

    const authStorage = FileCredentialStore.inMemory({});
    const modelRuntime = await ModelRuntime.create({ credentials: authStorage, modelsPath: join(agentDir, "models.json") });
    const result = await createAgentSession({
      cwd: projectDir,
      agentDir,
      credentials: authStorage,
      modelRuntime,
      resourceLoader,
      settingsManager,
      sessionManager: SessionManager.inMemory(projectDir),
    });
    const activeTools = new Set(result.session.getActiveToolNames());
    for (const expected of ["read", "bash", "edit", "write"]) {
      if (!activeTools.has(expected)) failures.push(`Pi built-in tool ${expected} is not active by default.`);
    }
    result.session.dispose();
  } catch (error) {
    failures.push(`Native Pi resource smoke failed: ${formatError(error)}`);
  } finally {
    await rm(fixtureRoot, { recursive: true, force: true });
  }
}

function formatError(error) {
  return error instanceof Error ? error.message : String(error);
}
