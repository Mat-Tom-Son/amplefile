import { closeSync, constants, fstatSync, lstatSync, mkdtempSync, openSync, realpathSync } from "node:fs";
import { lstat, rmdir, unlink } from "node:fs/promises";
import { basename, extname, join } from "node:path";
import { ordinaryPathOpenFlag, pinnedFilePath } from "../../src/local/ordinary-directory.js";
import { renameWithoutReplacing } from "../../src/local/exclusive-rename.js";

export function safeFileName(name: string): string {
  let safe = name.trim().replace(/[\\/:*?"<>|\u0000-\u001f]/g, "_").replace(/^\.+/, "").trim().slice(0, 200);
  while (Buffer.byteLength(safe) > 200) safe = Array.from(safe).slice(0, -1).join("");
  return safe || "download";
}

export function availableDownloadPath(directory: string, name: string): string {
  const extension = extname(name);
  const stem = name.slice(0, name.length - extension.length);
  let candidate = join(directory, name);
  for (let index = 1; lstatSync(candidate, { throwIfNoEntry: false }); index++) {
    if (index > 10_000) throw new Error("Choose a different download name.");
    candidate = join(directory, `${stem} (${index})${extension}`);
  }
  return candidate;
}

/** Chromium writes privately. Only a completed download claims a name in Downloads. */
export function stageBrowserDownload(directory: string, filename: string) {
  const name = safeFileName(filename);
  const parent = realpathSync(directory);
  const working = mkdtempSync(join(parent, ".AmpleFile-download-"));
  const fd = openSync(working, ordinaryPathOpenFlag | constants.O_DIRECTORY | constants.O_RDONLY);
  const identity = fstatSync(fd, { bigint: true });
  const pinned = pinnedFilePath({ fd }, identity);
  const source = join(pinned, name);
  const path = join(working, name);
  let retained = false;
  let closed = false;
  return {
    path,
    async publish(): Promise<string> {
      const info = await lstat(source);
      if (!info.isFile()) throw new Error("The download is missing. Download the file again.");
      for (;;) {
        try {
          const destination = availableDownloadPath(parent, name);
          await renameWithoutReplacing(source, destination, info);
          return join(directory, basename(destination));
        } catch (error) {
          if ((error as NodeJS.ErrnoException).code === "EEXIST") continue;
          // Chromium finished. A failure to place its bytes must still leave a file the person can reveal.
          const saved = await lstat(path).catch(() => null);
          if (saved?.dev !== info.dev || saved.ino !== info.ino) throw error;
          retained = true;
          return path;
        }
      }
    },
    async discard(): Promise<void> {
      if (closed) return;
      closed = true;
      try {
        if (!retained) await unlink(source).catch(() => undefined);
        await unlink(source + ".crdownload").catch(() => undefined);
        const named = await lstat(working, { bigint: true }).catch(() => null);
        if (!retained && named?.dev === identity.dev && named.ino === identity.ino) await rmdir(working).catch(() => undefined);
      } finally { closeSync(fd); }
    },
  };
}
