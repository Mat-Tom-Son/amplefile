import { createHash } from "node:crypto";
import { lstat, readdir, readFile } from "node:fs/promises";
import path from "node:path";

export class HelperArtifactMismatch extends Error {}

export async function computerHelperBundleDigest(root: string, signal?: AbortSignal): Promise<string> {
  const digest = createHash("sha256");
  let entries = 0;
  let bytes = 0;
  async function visit(relative: string): Promise<void> {
    signal?.throwIfAborted();
    const filename = path.join(root, relative);
    const info = await lstat(filename);
    if (++entries > 128 || (!info.isDirectory() && !info.isFile())) throw new HelperArtifactMismatch("Unexpected helper contents.");
    digest.update(`${info.isDirectory() ? "directory" : "file"}\0${relative}\0${info.mode & 0o777}\0`);
    if (info.isDirectory()) {
      for (const name of (await readdir(filename)).sort()) await visit(path.join(relative, name));
    } else {
      bytes += info.size;
      if (bytes > 64 * 1024 * 1024) throw new HelperArtifactMismatch("Helper exceeds its expected size.");
      digest.update(await readFile(filename, { signal })).update("\0");
    }
  }
  await visit("");
  return digest.digest("hex");
}
