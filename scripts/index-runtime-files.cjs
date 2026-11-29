// What the packaged app carries of llama.cpp for the index worker
// (docs/index-and-recall.md, docs/macos-build.md), shared by the builder
// configuration and the packaged-app verifiers so they cannot disagree.
const { closeSync, openSync, readSync } = require("node:fs");

/**
 * Paths inside node-llama-cpp that only build llama.cpp from source or make
 * new projects. The app loads the prebuilt binary (`build: "never"`), so none
 * of them ship.
 */
const nodeLlamaCppBuildKit = [
  "llama/gitRelease.bundle",
  "llama/llama.cpp",
  "llama/localBuilds",
  "llama/addon",
  "llama/cmake",
  "llama/toolchains",
  "llama/profiles",
  "llama/patches",
  "llama/xpack",
  "llama/CMakeLists.txt",
  "templates",
];

/**
 * Packages node-llama-cpp's dependencies bring that the index never loads:
 * `@reflink` is a native binding its model downloader imports only when it
 * copies a downloaded file, and the app downloads nothing at run time.
 */
const nodeLlamaCppUnusedPackages = ["@reflink"];

/** The prebuilt llama.cpp package for a platform, or null when node-llama-cpp has none. */
function nodeLlamaCppPlatformPackage(platform = process.platform, arch = process.arch) {
  if (platform === "darwin") return arch === "arm64" ? "@node-llama-cpp/mac-arm64-metal" : "@node-llama-cpp/mac-x64";
  if (platform === "linux") return arch === "arm64" ? "@node-llama-cpp/linux-arm64" : arch === "x64" ? "@node-llama-cpp/linux-x64" : null;
  if (platform === "win32") return arch === "arm64" ? "@node-llama-cpp/win-arm64" : arch === "x64" ? "@node-llama-cpp/win-x64" : null;
  return null;
}

/** True for a Mach-O file (thin or universal) by its first bytes. */
function isMachO(path) {
  const header = Buffer.alloc(4);
  let read = 0;
  let fd = null;
  try { fd = openSync(path, "r"); read = readSync(fd, header, 0, 4, 0); } catch { return false; } finally { if (fd !== null) closeSync(fd); }
  if (read < 4) return false;
  const magic = header.readUInt32BE(0);
  return [0xfeedface, 0xfeedfacf, 0xcefaedfe, 0xcffaedfe, 0xcafebabe, 0xbebafeca].includes(magic);
}

module.exports = { nodeLlamaCppBuildKit, nodeLlamaCppUnusedPackages, nodeLlamaCppPlatformPackage, isMachO };
