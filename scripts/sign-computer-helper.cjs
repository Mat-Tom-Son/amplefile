const { execFileSync } = require("node:child_process");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");

/** Sign the nested native app before Electron seals the parent app resources. */
module.exports = async function signComputerHelper(context) {
  const { verifyAsarFileIntegrity } = await import("./asar-integrity.mjs");
  const resources = context.electronPlatformName === "darwin"
    ? join(context.appOutDir, `${context.packager.appInfo.productFilename}.app`, "Contents", "Resources")
    : join(context.appOutDir, "resources");
  const verified = verifyAsarFileIntegrity(join(resources, "app.asar"), { includeUnpacked: true });
  console.log(`Verified ${verified.checkedFiles} ASAR file hashes before signing.`);
  if (context.electronPlatformName !== "darwin") return;
  const app = join(context.appOutDir, `${context.packager.appInfo.productFilename}.app`);
  const { verifyUnsignedEngine } = await import("./engine-package.mjs");
  const built = JSON.parse(readFileSync(join(__dirname, "..", "out", "engine", "build.json"), "utf8"));
  verifyUnsignedEngine(join(resources, "engine"), built, context.packager.platformSpecificBuildOptions.minimumSystemVersion);
  const helper = join(app, "Contents", "Resources", "computer-helper", "AmpleFile Computer.app");
  const source = JSON.parse(readFileSync(join(helper, "Contents", "Resources", "source.json"), "utf8"));
  if (source.schema !== "amplefile.computer-helper-source.v2" || source.protocolVersion !== 7) throw new Error("Missing computer helper build record; run npm run desktop:computer-helper.");
  const release = process.env.AMPLEFILE_MAC_RELEASE_BUILD === "1";
  const identity = release ? process.env.AMPLEFILE_MAC_SIGN_IDENTITY?.trim() : "-";
  if (release && !identity?.startsWith("Developer ID Application:")) throw new Error("The computer helper needs the release Developer ID Application identity.");
  const args = ["--force", "--identifier", "com.amplefile.desktop.computer"];
  if (release) args.push("--options", "runtime", "--timestamp");
  else args.push("--timestamp=none");
  args.push("--sign", identity, helper);
  execFileSync("codesign", args, { stdio: "inherit" });
  execFileSync("codesign", ["--verify", "--strict", helper], { stdio: "inherit" });
  const { verifyPackagedNativeHelpers } = await import("./verify-packaged-native-tools.mjs");
  console.log(await verifyPackagedNativeHelpers(resources));
};
