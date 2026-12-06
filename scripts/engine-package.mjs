/**
 * What identifies a built AmpleFile Engine folder: one digest of every file in it but `node`.
 *
 * The build records it, and the packaging checks read it again from the folder they are about to
 * ship and from the finished app, so the engine in an app is the one that was built and checked.
 * `node` is left out because signing an app rewrites it; the build checks its download against a
 * pinned SHA-256. The extracted executable is checked separately until signing.
 */
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, readdirSync } from "node:fs";
import runtimeFiles from "./index-runtime-files.cjs";
import { join } from "node:path";

export function enginePackageDigest(folder) {
  const hash = createHash("sha256");
  const files = readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter(entry => entry.isFile())
    .map(entry => join(entry.parentPath, entry.name).slice(folder.length + 1))
    .filter(file => file !== "node")
    .sort();
  for (const file of files) hash.update(`${file}\0`).update(readFileSync(join(folder, file))).update("\0");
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
