import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import feeds from "../mac-release-feed.cjs";
import metadata from "../mac-update-metadata.cjs";

export const root = resolve(fileURLToPath(new URL("../..", import.meta.url)));
export const json = (file) => JSON.parse(readFileSync(file, "utf8"));
export const identity = json(join(root, "src/shared/product-identity.json"));
export const { version } = json(join(root, "package.json"));
export const model = json(join(root, "src/shared/index-embedding-model.json"));
export const minimum = metadata.nativeMinimumMacVersion;
const feed = feeds.macReleaseRepository(identity);
export const updater = {
  provider: "github", owner: feed.owner, repo: feed.repo, releaseType: "release",
  updaterCacheDirName: identity.updaterCacheDirectoryName,
};
export const frameworks = ["Mantle", "ReactiveObjC", "Squirrel"];
export const installer = "Squirrel.framework/Versions/A/Resources/ShipIt";
export const nestedPrograms = ["amplefile-engine", "amplefile-cli", "amplefile-document-reader", "amplefile-index-worker"];

export function macTarget(channel, arch = process.arch) {
  if (arch !== "arm64") throw new Error("Native Mac packages require Apple silicon.");
  if (!["smoke", "candidate", "distribution"].includes(channel)) throw new Error("Unknown Mac build channel.");
  if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version)) throw new Error("Expected a stable X.Y.Z Mac version.");
  const smoke = channel === "smoke";
  const name = smoke ? identity.macSmokeProductName : identity.productName;
  const id = smoke ? identity.macSmokeAppId : identity.productionAppId;
  const command = smoke ? `${identity.cliCommand}-local-smoke` : identity.cliCommand;
  const folder = join(root, "out", channel === "candidate" ? "mac-rc" : "builder");
  return { channel, name, id, command, arch, folder, app: join(folder, "mac-arm64", `${name}.app`) };
}

// Select the expected channel independently of the bundle under inspection.
// Only an explicit smoke request can relax the signature requirements.
export function macAssetTarget(directory, channel, env = process.env, arch = process.arch) {
  const unsigned = env.AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD === "1";
  const release = env.AMPLEFILE_MAC_RELEASE_BUILD === "1";
  const signed = release || env.AMPLEFILE_REQUIRE_CODE_SIGNING === "1";
  const rc = macTarget("candidate", arch);
  const candidate = !release && [rc.folder, dirname(rc.app), rc.app].includes(directory);
  const expected = channel ?? (unsigned ? "smoke" : candidate ? "candidate" : "distribution");
  const target = macTarget(expected, arch);
  const forbidSmoke = signed || env.AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD === "0";
  if (expected === "smoke" ? forbidSmoke : unsigned) {
    throw new Error("Conflicting Mac verification channel and signing settings.");
  }
  if (!directory || directory === target.folder) return target;
  const app = directory.endsWith(".app") ? directory : join(directory, `${target.name}.app`);
  const resources = join(app, "Contents", "Resources");
  // Preserve the reference verifier for an Electron package. A native channel
  // request or a signed release check always runs the full native verifier.
  if (channel === undefined && !signed && !existsSync(join(resources, "input-manifest.json"))
      && existsSync(join(resources, "app.asar"))) return null;
  return { ...target, app };
}

export function configuredTeam(env = process.env) {
  return (env.AMPLEFILE_MAC_TEAM_ID || env.APPLE_TEAM_ID || "").trim();
}

export function signing(channel, env = process.env) {
  if (channel === "smoke") return { signer: "-", team: "" };
  if (channel !== "distribution" && channel !== "candidate") throw new Error("Unknown Mac signing mode.");
  const team = configuredTeam(env);
  const identityName = (env.AMPLEFILE_MAC_SIGN_IDENTITY || env.CSC_NAME || "").trim();
  if (!/^[A-Z0-9]{10}$/.test(team) || !identityName || !identityName.endsWith(`(${team})`)) {
    throw new Error("Set a Developer ID Application identity and its matching AMPLEFILE_MAC_TEAM_ID.");
  }
  const signer = identityName.startsWith("Developer ID Application: ") ? identityName : `Developer ID Application: ${identityName}`;
  return { signer, team };
}

// Keep machine-local signing and upload credentials away from all compiler,
// build-script and test subprocesses. Only codesign needs the public name.
export function nativeEnvironment(channel, env = process.env) {
  const { signer, team } = channel === "development" ? {} : signing(channel, env);
  const keys = ["HOME", "USER", "LOGNAME", "PATH", "LANG", "LC_ALL", "DEVELOPER_DIR",
    "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN", "XDG_CACHE_HOME", "AMPLEFILE_READER_MODEL_CACHE"];
  const result = Object.fromEntries(keys.flatMap((key) => env[key] ? [[key, env[key]]] : []));
  return {
    ...result, MACOSX_DEPLOYMENT_TARGET: minimum.macOS,
    SDKROOT: tool("/usr/bin/xcrun", ["--sdk", "macosx", "--show-sdk-path"]),
    LIBCLANG_PATH: join(tool("/usr/bin/xcode-select", ["-p"]), "Toolchains/XcodeDefault.xctoolchain/usr/lib"),
    CARGO_NET_OFFLINE: "true",
    ...(channel === "development" ? {} : { AMPLEFILE_MAC_BUILD: channel }),
    ...(team ? { AMPLEFILE_MAC_TEAM_ID: team, AMPLEFILE_MAC_SIGN_IDENTITY: signer } : {}),
  };
}

export function tool(command, args, options = {}) {
  return execFileSync(command, args, {
    cwd: root, encoding: "utf8", timeout: 90_000, maxBuffer: 16 * 1024 * 1024, ...options,
  }).trim();
}
