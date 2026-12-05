/**
 * What identifies a built AmpleFile Engine folder: one digest of every file in it but `node`.
 *
 * The build records it, and the packaging checks read it again from the folder they are about to
 * ship and from the finished app, so the engine in an app is the one that was built and checked.
 * `node` is left out because signing an app rewrites it; the build checks its download against a
 * pinned SHA-256 and the packaged-app check asks it for its version.
 */
import { createHash } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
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
