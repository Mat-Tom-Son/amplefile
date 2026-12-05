import { createHash } from "node:crypto";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { pathToFileURL } from "node:url";
import { extractFile } from "@electron/asar";

const root = fileURLToPath(new URL("..", import.meta.url));

/** Reject a release whose package differs from its reviewed patch. */
async function verifyPackagedPatch(archivePath, packageName, label) {
  const manifest = JSON.parse(await readFile(join(root, "patches/included-tools/manifest.json"), "utf8"));
  const entry = manifest.find(item => item.package === packageName);
  if (!entry?.files?.length) throw new Error(`Missing ${label} patch manifest.`);
  const prefix = `node_modules/${packageName}`;
  const read = path => {
    try { return extractFile(resolve(archivePath), `${prefix}/${path}`); }
    catch { throw new Error(`Packaged ${label} verification failed: missing ${path}`); }
  };
  const metadata = JSON.parse(read("package.json").toString("utf8"));
  if (metadata.name !== entry.package || metadata.version !== entry.version) throw new Error(`Packaged ${label} verification failed: expected ${entry.package}@${entry.version}`);
  // Electron Builder prunes compile-time declarations from dependency payloads.
  // The install lane verifies every patched file, including those declarations;
  // the distribution guard requires every reviewed runtime file and its hash.
  const runtimeFiles = entry.files.filter(file => !file.path.endsWith(".d.ts"));
  if (!runtimeFiles.length) throw new Error(`Missing ${label} runtime patch manifest.`);
  for (const file of runtimeFiles) {
    const digest = createHash("sha256").update(read(file.path)).digest("hex");
    if (digest !== file.after) throw new Error(`Packaged ${label} verification failed: ${file.path} does not match the reviewed patch`);
  }
  return { ...entry, files: runtimeFiles };
}

export async function verifyPackagedPiRecovery(archivePath) {
  const entry = await verifyPackagedPatch(archivePath, "@earendil-works/pi-coding-agent", "Pi recovery");
  return `PASS packaged Pi ${entry.version}: reviewed overflow recovery runtime`;
}

export async function verifyPackagedPiIdentity(archivePath) {
  const entry = await verifyPackagedPatch(archivePath, "@earendil-works/pi-ai", "Pi identity");
  return `PASS packaged Pi identity ${entry.version}: reviewed ID-token validation and Codex reasoning`;
}

/**
 * The reviewed runtime bytes every packaged app must carry, on every
 * platform: both patched Pi packages (scripts/sign-computer-helper.cjs).
 */
export async function verifyPackagedReviewedPatches(archivePath) {
  return [
    await verifyPackagedPiRecovery(archivePath),
    await verifyPackagedPiIdentity(archivePath),
  ];
}

/** Verify the signed helper's actual materialization path without starting it or
 * requesting OS permissions. The implementation comes from the built archive. */
export async function verifyPackagedNativeHelpers(resourcesPath) {
  const temporary = await mkdtemp(join(tmpdir(), "amplefile-built-native-helpers-"));
  try {
    const implementation = extractFile(join(resourcesPath, "app.asar"), "dist/desktop/desktop/src/computer-helper-installation.js");
    const modulePath = join(temporary, "installation.mjs"); await writeFile(modulePath, implementation);
    const { ComputerHelperInstallation } = await import(pathToFileURL(modulePath).href);
    const sourceAppPath = join(resourcesPath, "computer-helper", "AmpleFile Computer.app");
    const installation = await ComputerHelperInstallation.create({ sourceAppPath, stateRoot: join(temporary, "state") });
    await installation.prepare();
    if (!installation.helperAppPath.startsWith(join(temporary, "state", "native-helpers", "computer"))) throw new Error("Packaged Computer helper did not materialize outside the app bundle.");
    return "PASS signed native helper: exact standalone Computer copy; no Computer launch or permissions";
  } finally { await rm(temporary, { recursive: true, force: true }); }
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (!process.argv[2]) throw new Error("Pass the complete built app.asar path.");
  console.log((await verifyPackagedReviewedPatches(process.argv[2])).join("\n"));
}
