/**
 * Preflight and the pre-sign hook compare every payload byte against the build record.
 * Node has its own pinned checksum. For the signed app, the resource digest retains each
 * native module's path and type and hashes the other files in full. Release verification
 * checks the signatures of Node and the native modules.
 */
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, readdirSync } from "node:fs";
import runtimeFiles from "./index-runtime-files.cjs";
import { join } from "node:path";

/** The pinned bundler reads public settings from its environment and from checkout .env files.
 * Supply the version from the pinned server manifest and explicitly disable those endpoints. */
export function engineBundleEnvironment(version, environment = process.env) {
  return {
    PATH: environment.PATH, HOME: environment.HOME, TMPDIR: environment.TMPDIR,
    APP_VERSION: version,
    NODE_ENV: "production",
    AMPLEFILE_ENGINE_TELEMETRY_CHANNEL: "dev",
    AMPLEFILE_ENGINE_RELAY_URL: "",
    AMPLEFILE_ENGINE_CLERK_PUBLISHABLE_KEY: "",
    AMPLEFILE_ENGINE_CLERK_CLI_OAUTH_CLIENT_ID: "",
    AMPLEFILE_ENGINE_RELAY_CLIENT_OTLP_TRACES_URL: "",
    AMPLEFILE_ENGINE_RELAY_CLIENT_OTLP_TRACES_DATASET: "",
    AMPLEFILE_ENGINE_RELAY_CLIENT_OTLP_TRACES_TOKEN: "",
  };
}

export function enginePackageDigest(folder, { afterSigning = false } = {}) {
  const hash = createHash("sha256");
  if (!lstatSync(folder).isDirectory()) throw new Error("Expected an ordinary Engine package directory.");
  const entries = readdirSync(folder, { recursive: true, withFileTypes: true });
  for (const entry of entries) {
    if (!entry.isDirectory() && !entry.isFile()) throw new Error(`Unexpected Engine package entry: ${join(entry.parentPath, entry.name)}`);
  }
  const files = entries.filter(entry => entry.isFile())
    .map(entry => join(entry.parentPath, entry.name).slice(folder.length + 1))
    .filter(file => file !== "node")
    .sort();
  for (const file of files) {
    const path = join(folder, file);
    if (file.startsWith("lib/node_modules/npm/") && runtimeFiles.isMachO(path)) {
      throw new Error(`The bundled npm contains a native Mac executable: ${file}`);
    }
    hash.update(`${file}\0`);
    // Signing rewrites native addons and helpers. Their paths and type still count after
    // signing; their original bytes are checked in full immediately before signing.
    if (afterSigning && runtimeFiles.isMachO(path)) hash.update("mach-o\0");
    else hash.update("file\0").update(readFileSync(path));
    hash.update("\0");
  }
  return hash.digest("hex");
}

export function engineNodeDigest(folder) {
  return createHash("sha256").update(readFileSync(join(folder, "node"))).digest("hex");
}

export function matchesUnsignedEngine(folder, built) {
  return lstatSync(join(folder, "node"), { throwIfNoEntry: false })?.isFile() === true
    && built.nodeSha256 === engineNodeDigest(folder) && built.packageDigest === enginePackageDigest(folder);
}

export function verifyUnsignedEngine(folder, built, minimumSystemVersion) {
  if (!matchesUnsignedEngine(folder, built)) {
    throw new Error("The AmpleFile Engine differs from its build record. Run npm run engine:build.");
  }
  const minimum = runtimeFiles.machOMinimumSystemVersion(join(folder, "node"));
  if (!minimum || runtimeFiles.compareVersions(minimum, minimumSystemVersion) > 0) {
    throw new Error(`The Engine Node must run on macOS ${minimumSystemVersion}. Its Mach-O minimum is ${minimum ?? "missing"}.`);
  }
}
