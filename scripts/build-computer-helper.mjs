// Builds AmpleFile Computer, the helper app Computer Control talks to, from
// native/computer-control. Arm64 only and unsigned: signing happens in the
// packaging lane (scripts/sign-computer-helper.cjs).
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { copyFile, mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const platform = process.env.AMPLEFILE_DESKTOP_RELEASE_PLATFORM || process.platform;
const computerHelperSources = ["request_lifecycle.swift", "accessibility_contract.swift", "agent_cursor.swift", "agent_cursor_motion.swift", "bridge.swift"].map((name) => `native/computer-control/${name}`);
const frameworks = ["ApplicationServices", "AppKit", "ScreenCaptureKit", "Foundation", "SwiftUI"];
const target = "arm64-apple-macosx14.0";

if (platform !== "darwin") {
  console.log("The computer helper is built in the macOS desktop lane only.");
} else {
  if (process.platform !== "darwin") throw new Error("Building the computer helper requires macOS and Xcode Command Line Tools.");
  await build();
}

async function build() {
  const version = JSON.parse(await readFile(join(root, "package.json"), "utf8")).version;
  const sources = [];
  for (const path of computerHelperSources) sources.push({ path, sha256: sha256(await readFile(join(root, path))) });
  const outputDir = join(root, "out", "computer-helper");
  const output = join(outputDir, "AmpleFile Computer.app");
  const temporary = join(outputDir, `AmpleFile Computer.build-${process.pid}.app`);
  const executable = join(temporary, "Contents", "MacOS", "bridge");
  const resources = join(temporary, "Contents", "Resources");
  await mkdir(join(temporary, "Contents", "MacOS"), { recursive: true });
  await mkdir(resources, { recursive: true });
  try {
    execFileSync("xcrun", ["swiftc", "-target", target, "-O", ...frameworks.flatMap((name) => ["-framework", name]), ...computerHelperSources.map((path) => join(root, path)), "-o", executable], { cwd: root, stdio: "inherit" });
    const architecture = execFileSync("lipo", ["-archs", executable], { encoding: "utf8" }).trim();
    if (architecture !== "arm64") throw new Error(`Unexpected computer helper architecture: ${architecture}.`);
    await writeFile(join(temporary, "Contents", "Info.plist"), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.amplefile.desktop.computer</string>
<key>CFBundleName</key><string>AmpleFile Computer</string>
<key>CFBundleDisplayName</key><string>AmpleFile Computer</string>
<key>CFBundleExecutable</key><string>bridge</string>
<key>CFBundleIconFile</key><string>icon.icns</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>${version}</string>
<key>CFBundleShortVersionString</key><string>${version}</string>
<key>LSUIElement</key><true/>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSScreenCaptureUsageDescription</key><string>Let AmpleFile observe the windows you ask your agent to work with.</string>
<key>NSAccessibilityUsageDescription</key><string>Let AmpleFile interact with the applications you ask your agent to use.</string>
</dict></plist>
`);
    await copyFile(join(root, "desktop", "assets", "icon.icns"), join(resources, "icon.icns"));
    // The MIT notice of the code this helper was adapted from travels with it.
    await copyFile(join(root, "native", "computer-control", "LICENSE"), join(resources, "LICENSE"));
    await writeFile(join(resources, "source.json"), `${JSON.stringify({
      schema: "amplefile.computer-helper-source.v2", version, sources, target, protocolVersion: 7,
      compiler: execFileSync("xcrun", ["swiftc", "--version"], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim(),
    }, null, 2)}\n`);
    execFileSync("plutil", ["-lint", join(temporary, "Contents", "Info.plist")], { stdio: "inherit" });
    await rm(output, { force: true, recursive: true });
    await rename(temporary, output);
    console.log(`Built computer helper: ${resolve(output)}`);
  } finally {
    await rm(temporary, { force: true, recursive: true });
  }
}
function sha256(bytes) { return createHash("sha256").update(bytes).digest("hex"); }
