import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { loadEnvFile } from "node:process";
import { fileURLToPath } from "node:url";
import { assertLocalReleaseVerification, assertVerifiedBuildOrder } from "./local-release-verification.mjs";
import { macTarget } from "./mac-native/config.mjs";
import feedModule from "./mac-release-feed.cjs";
import {
  assertCompatibleReleaseState,
  computeReleaseFingerprint,
  nextIncompleteStage,
  readReleaseState,
  releaseStatePath,
  summarizeReleaseState,
  validateResumeCheckpoint,
} from "./mac-release-state.mjs";

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
loadLocalReleaseEnvironment();
const identity = JSON.parse(readFileSync(join(rootDir, "src", "shared", "product-identity.json"), "utf8"));
const packageJson = JSON.parse(readFileSync(join(rootDir, "package.json"), "utf8"));
const arch = readOption("--arch") || (process.arch === "x64" ? "x64" : "arm64");
const feed = feedModule.macReleaseRepository(identity);
const descriptor = {
  productName: identity.productName,
  version: String(packageJson.version ?? "").trim(),
  arch,
  mode: "release",
  nodeVersion: process.version,
  signIdentity: value(process.env.AMPLEFILE_MAC_SIGN_IDENTITY || process.env.CSC_NAME),
  teamId: value(process.env.AMPLEFILE_MAC_TEAM_ID || process.env.APPLE_TEAM_ID),
  feedOwner: feed.owner,
  feedRepo: feed.repo,
};
const path = releaseStatePath(rootDir, identity.productName);
let state = null;
let compatible = false;
let incompatibility = "";

try {
  state = await readReleaseState(path);
  if (state) {
    const fingerprint = await computeReleaseFingerprint(rootDir, descriptor);
    assertCompatibleReleaseState(state, descriptor, fingerprint);
    const verification = await assertLocalReleaseVerification(rootDir);
    assertVerifiedBuildOrder(state, verification);
    const target = macTarget("distribution", arch);
    const { inspectNativeApp, verifySignedDmg } = await import("./mac-native/verify.mjs");
    await validateResumeCheckpoint(rootDir, state, {
      verifyApp: () => inspectNativeApp(target),
      verifyInterruptedDmg: verifySignedDmg,
    });
    compatible = true;
  }
} catch (error) {
  incompatibility = error instanceof Error ? error.message : String(error);
}

if (process.argv.includes("--json")) {
  console.log(JSON.stringify({
    statePath: path,
    exists: existsSync(path),
    compatible,
    incompatibility: incompatibility || null,
    nextStage: compatible ? nextIncompleteStage(state) : null,
    feed: feed.slug,
    state,
  }, null, 2));
} else {
  if (state || !incompatibility) console.log(summarizeReleaseState(state, compatible).join("\n"));
  console.log(`\nMac releases use ${feed.slug} for publication and updates.`);
  if (incompatibility) console.log(`\nNot resumable. ${incompatibility}`);
  else if (state) console.log("\nCheckpoint inputs match this checkout and release environment.");
}

function readOption(name) {
  const index = process.argv.indexOf(name);
  if (index >= 0) return process.argv[index + 1] || "";
  const prefix = `${name}=`;
  return process.argv.find((argument) => argument.startsWith(prefix))?.slice(prefix.length) || "";
}

function value(input) {
  return typeof input === "string" ? input.trim() : "";
}

function loadLocalReleaseEnvironment() {
  for (const filename of [".env", ".env.macos.local"]) {
    const path = join(rootDir, filename);
    if (existsSync(path)) loadEnvFile(path);
  }
}
