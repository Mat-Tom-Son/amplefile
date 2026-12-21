import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, readFileSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import feedModule from "./mac-release-feed.cjs";
import macUpdate from "./mac-update-metadata.cjs";
import yaml from "js-yaml";
import { releaseManifestFeedFailures } from "./mac-release-publication.mjs";
import { macTarget, minimum } from "./mac-native/config.mjs";
import { verifyArchive, verifyDmgContents, verifyNativeApp, verifySignedDmg } from "./mac-native/verify.mjs";

const run = promisify(execFile);
const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const packageJson = JSON.parse(readFileSync(join(rootDir, "package.json"), "utf8"));
const identity = JSON.parse(readFileSync(join(rootDir, "src", "shared", "product-identity.json"), "utf8"));
const version = packageJson.version;
const arch = process.env.AMPLEFILE_DESKTOP_RELEASE_ARCH?.trim() || (process.arch === "x64" ? "x64" : "arm64");
const releaseBuild = process.env.AMPLEFILE_MAC_RELEASE_BUILD === "1";
const unsignedSmokeBuild = process.env.AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD === "1";
const builderDir = join(rootDir, "out", "builder");
if (releaseBuild === unsignedSmokeBuild) throw new Error("Select exactly one Mac verification mode.");
const target = macTarget(releaseBuild ? "distribution" : "smoke", arch);
const expectedProductName = target.name;
const appPath = target.app;
const artifactStem = `${identity.productName}-${version}-mac-${arch}`;
const dmgPath = join(builderDir, `${artifactStem}.dmg`);
const zipPath = join(builderDir, `${artifactStem}.zip`);
const updatePath = join(builderDir, "latest-mac.yml");
const manifestPath = join(builderDir, `${identity.productName}-mac-release-manifest.json`);
const textManifestPath = join(builderDir, `${identity.productName}-mac-release-manifest.txt`);
// The feed the packaged app must check.
const feed = feedModule.macReleaseRepository(identity);
const failures = [];

for (const [path, label] of [
  [appPath, "packaged application"],
  [dmgPath, "DMG"],
  [`${dmgPath}.blockmap`, "DMG blockmap"],
  [zipPath, "ZIP"],
  [`${zipPath}.blockmap`, "ZIP blockmap"],
  [updatePath, "latest-mac.yml"],
  [manifestPath, "JSON release manifest"],
  [textManifestPath, "text release manifest"],
]) {
  if (!existsSync(path)) failures.push(`Missing ${label}: ${path}.`);
}

const reference = await verifyNativeApp(target);
if (existsSync(zipPath)) await verifyArchive(zipPath, target, reference);
if (existsSync(updatePath)) verifyUpdateManifest();
if (existsSync(manifestPath)) verifyReleaseManifest();
if (existsSync(dmgPath)) await verifyDmg();

if (failures.length) {
  console.error(`${identity.productName} macOS release verification failed:\n`);
  for (const failure of failures) console.error(`- ${failure}`);
  process.exit(1);
}

const checksumPaths = [dmgPath, `${dmgPath}.blockmap`, zipPath, `${zipPath}.blockmap`, updatePath];
const checksumText = checksumPaths
  .map((path) => `${digest(path, "sha256", "hex")}  ${path.slice(builderDir.length + 1)}`)
  .join("\n");
await writeFile(join(builderDir, "SHA256SUMS-mac.txt"), `${checksumText}\n`, "utf8");
console.log(`Verified ${identity.productName} ${version} macOS ${arch} artifacts in ${builderDir}.`);

function verifyUpdateManifest() {
  try {
    const manifest = yaml.load(readFileSync(updatePath, "utf8"));
    const archive = path => ({ url: basename(path), sha512: digest(path, "sha512", "base64"), size: lstatSync(path).size });
    macUpdate.verifyMacUpdateMetadata(manifest, { version, zip: archive(zipPath), dmg: archive(dmgPath), releaseBuild: true, minimum });
  } catch (error) {
    failures.push(`Could not verify latest-mac.yml: ${errorMessage(error)}`);
  }
}

function verifyReleaseManifest() {
  try {
    const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
    if (manifest.runtime !== "rust" || manifest.minimumSystemVersion !== minimum.macOS) failures.push("Wrong Mac runtime or minimum system version.");
    if (manifest.productName !== expectedProductName) failures.push(`Release manifest product name ${manifest.productName || "missing"} does not match ${expectedProductName}.`);
    if (manifest.version !== version) failures.push(`Release manifest version ${manifest.version || "missing"} does not match ${version}.`);
    if (manifest.platform !== "darwin" || manifest.arch !== arch) failures.push("Release manifest platform or architecture is incorrect.");
    if (manifest.unsignedSmokeBuild !== !releaseBuild) failures.push("Release manifest signed/unsigned mode does not match the current verification mode.");
    failures.push(...releaseManifestFeedFailures(manifest, feed));
    const artifacts = new Map((manifest.artifacts ?? []).map((artifact) => [artifact.name, artifact]));
    if (artifacts.size !== 5 || manifest.artifacts.length !== 5) failures.push("Expected exactly five unique Mac downloads.");
    for (const path of [dmgPath, `${dmgPath}.blockmap`, zipPath, `${zipPath}.blockmap`, updatePath]) {
      if (!existsSync(path)) continue;
      const name = path.slice(builderDir.length + 1);
      const artifact = artifacts.get(name);
      if (!artifact) {
        failures.push(`Release manifest is missing ${name}.`);
        continue;
      }
      const bytes = readFileSync(path);
      const sha256 = createHash("sha256").update(bytes).digest("hex");
      if (artifact.bytes !== bytes.length || artifact.sha256 !== sha256) failures.push(`Release manifest metadata does not match ${name}.`);
    }
  } catch (error) {
    failures.push(`Could not verify the ${identity.productName} release manifest: ${errorMessage(error)}.`);
  }
}

async function verifyDmg() {
  try {
    if (releaseBuild) {
      verifySignedDmg(dmgPath);
      await run("/usr/bin/xcrun", ["stapler", "validate", dmgPath]);
      await run("/usr/sbin/spctl", ["--assess", "--type", "open", "--context", "context:primary-signature", "--verbose=4", dmgPath]);
    }
    await verifyDmgContents(dmgPath, target, reference);
  } catch (error) {
    failures.push(`DMG inspection failed: ${errorMessage(error)}.`);
  }
}

function digest(path, algorithm, encoding) {
  return createHash(algorithm).update(readFileSync(path)).digest(encoding);
}

function errorMessage(error) {
  if (error && typeof error === "object" && "stderr" in error && typeof error.stderr === "string" && error.stderr.trim()) return error.stderr.trim();
  return error instanceof Error ? error.message : String(error);
}
