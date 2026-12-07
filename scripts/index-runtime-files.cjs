// What the packaged app carries of llama.cpp for the index worker
// (docs/index-and-recall.md, docs/macos-build.md), shared by the builder
// configuration, the preflight, and the packaged-app verifiers so they
// cannot disagree.
const { closeSync, existsSync, openSync, readdirSync, readFileSync, readSync } = require("node:fs");
const { join } = require("node:path");

const indexRuntime = require("../src/shared/index-runtime.json");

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
 * Packages node-llama-cpp brings that the index worker never loads: the
 * worker's whole path (import, getLlama, load, embed) was traced, and the
 * worker tests pass with these moved aside. They build llama.cpp from source
 * (`cmake-js` and its `rc`, `ini`, `deep-extend`, `strip-json-comments`,
 * `url-join`, `node-api-headers`; `node-addon-api`), validate project names,
 * or keep a model downloader's state and copy its files (`lowdb`, `steno`,
 * `@reflink`). The app builds and downloads nothing at run time.
 * (`ipull` and `simple-git` are imported by node-llama-cpp's own index
 * whatever it is asked to do, so they ship.)
 */
const nodeLlamaCppUnusedPackages = [
  "@reflink", "cmake-js", "node-api-headers", "node-addon-api", "rc", "deep-extend", "ini", "strip-json-comments", "url-join",
  "validate-npm-package-name", "lowdb", "steno",
];

/** The prebuilt llama.cpp package for a platform, or null when node-llama-cpp has none. */
function nodeLlamaCppPlatformPackage(platform = process.platform, arch = process.arch) {
  return indexRuntime.prebuilt[`${platform}-${arch}`]?.package ?? null;
}

/** The oldest system version recorded for the platform's prebuilt binaries, or null. */
function recordedMinimumSystemVersion(platform = process.platform, arch = process.arch) {
  return indexRuntime.prebuilt[`${platform}-${arch}`]?.minimumSystemVersion ?? null;
}

function readHeader(path, length) {
  const header = Buffer.alloc(length);
  let fd = null;
  try { fd = openSync(path, "r"); return header.subarray(0, readSync(fd, header, 0, length, 0)); } catch { return Buffer.alloc(0); } finally { if (fd !== null) closeSync(fd); }
}

/** True for a Mach-O file (thin or universal) by its first bytes. */
function isMachO(path) {
  const header = readHeader(path, 4);
  if (header.length < 4) return false;
  return [0xfeedface, 0xfeedfacf, 0xcefaedfe, 0xcffaedfe, 0xcafebabe, 0xbebafeca].includes(header.readUInt32BE(0));
}

/**
 * The oldest macOS a thin 64-bit little-endian Mach-O declares
 * (LC_BUILD_VERSION, or LC_VERSION_MIN_MACOSX), as "14.0"; null when it
 * declares none or is not such a file.
 */
function machOMinimumSystemVersion(path) {
  const bytes = readFileSync(path);
  if (bytes.length < 32 || bytes.readUInt32LE(0) !== 0xfeedfacf) return null;
  const commands = bytes.readUInt32LE(16);
  let offset = 32;
  for (let index = 0; index < commands && offset + 8 <= bytes.length; index++) {
    const command = bytes.readUInt32LE(offset);
    const size = bytes.readUInt32LE(offset + 4);
    const encoded = command === 0x32 ? bytes.readUInt32LE(offset + 12) : command === 0x24 ? bytes.readUInt32LE(offset + 8) : null;
    if (encoded !== null) return [encoded >>> 16, (encoded >>> 8) & 0xff, ...(encoded & 0xff ? [encoded & 0xff] : [])].join(".");
    if (size < 8) break;
    offset += size;
  }
  return null;
}

function compareVersions(left, right) {
  const a = left.split(".").map(Number);
  const b = right.split(".").map(Number);
  for (let index = 0; index < Math.max(a.length, b.length); index++) {
    const difference = (a[index] ?? 0) - (b[index] ?? 0);
    if (difference) return Math.sign(difference);
  }
  return 0;
}

/**
 * Checks the recorded oldest system version against the binaries in a
 * prebuilt package's `bins` folder: the newest any of them requires must be
 * exactly what src/shared/index-runtime.json records, so a new
 * node-llama-cpp that needs a newer macOS cannot ship unnoticed (nor an old
 * record refuse systems the binaries support). Returns failures in words.
 */
function verifyMinimumSystemVersion(binsDir, platform, arch) {
  const recorded = recordedMinimumSystemVersion(platform, arch);
  if (platform !== "darwin") return [];
  if (!existsSync(binsDir)) return [`No prebuilt binaries at ${binsDir}.`];
  const files = readdirSync(binsDir, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath ?? entry.path, entry.name))
    .filter((path) => isMachO(path));
  if (!files.length) return [`No Mach-O files under ${binsDir}.`];
  const versions = files.map((path) => machOMinimumSystemVersion(path)).filter(Boolean);
  if (versions.length !== files.length) return ["A prebuilt llama.cpp binary declares no minimum macOS version."];
  const newest = versions.reduce((max, version) => compareVersions(version, max) > 0 ? version : max);
  if (!recorded) return [`src/shared/index-runtime.json records no minimum macOS for ${platform}-${arch}; the binaries need ${newest}.`];
  if (compareVersions(newest, recorded) !== 0) return [`The prebuilt llama.cpp binaries need macOS ${newest}, but src/shared/index-runtime.json records ${recorded}.`];
  return [];
}

module.exports = {
  nodeLlamaCppBuildKit, nodeLlamaCppUnusedPackages, nodeLlamaCppPlatformPackage, recordedMinimumSystemVersion,
  isMachO, machOMinimumSystemVersion, compareVersions, verifyMinimumSystemVersion,
};
