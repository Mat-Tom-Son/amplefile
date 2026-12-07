import { constants, type BigIntStats } from "node:fs";
import { mkdir, open, realpath, type FileHandle } from "node:fs/promises";
import { basename, dirname, join } from "node:path";

/** Darwin's O_NOFOLLOW_ANY rejects links in every component, including the final one. */
export const ordinaryPathOpenFlag = process.platform === "darwin" ? 0x20000000 : constants.O_NOFOLLOW;

/** The opened object stays alive at this path until its descriptor closes. */
export function pinnedFilePath(handle: Pick<FileHandle, "fd">, id: BigIntStats): string {
  return process.platform === "darwin" ? `/.vol/${id.dev}/${id.ino}` : `/proc/self/fd/${handle.fd}`;
}

/** Resolve aliases above the working folder (such as /var on macOS), keeping the root itself subject to no-follow. */
export async function ordinaryDirectoryRoot(root: string): Promise<string> {
  return join(await realpath(dirname(root)), basename(root));
}

/** Create each missing directory relative to its open parent. A replacement link at the
 * original name cannot redirect mkdir or the caller's final write. */
export async function withOrdinaryDirectory<T>(
  root: string, segments: readonly string[],
  use: (directory: string, checkLocation: () => Promise<void>) => Promise<T>,
): Promise<T> {
  const flags = constants.O_DIRECTORY | constants.O_RDONLY;
  let handle = await open(root, flags | ordinaryPathOpenFlag);
  let named = root;
  try {
    for (let i = 0; ; i++) {
      const id = await handle.stat({ bigint: true });
      const pinned = pinnedFilePath(handle, id);
      const checkLocation = async () => {
        if (process.platform !== "darwin" && await realpath(named) !== named) throw new Error("The folder now goes through a symbolic link. Choose an ordinary folder and try again.");
        const current = await open(named, flags | ordinaryPathOpenFlag);
        try {
          const now = await current.stat({ bigint: true });
          if (id.dev !== now.dev || id.ino !== now.ino) throw new Error("The destination folder moved. Choose its current location and try again.");
        } finally { await current.close(); }
      };
      await checkLocation();
      if (i === segments.length) return await use(pinned, checkLocation);
      const name = segments[i]!;
      if (!name || name === "." || name === ".." || name.includes("/")) throw new Error("Choose a path inside the folder.");
      const next = join(pinned, name);
      await mkdir(next).catch((error: NodeJS.ErrnoException) => { if (error.code !== "EEXIST") throw error; });
      const child = await open(next, flags | constants.O_NOFOLLOW);
      await handle.close();
      handle = child;
      named = join(named, name);
    }
  } finally { await handle.close(); }
}
