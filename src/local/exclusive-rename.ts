import { execFile } from "node:child_process";
import { lstatSync, type Stats } from "node:fs";
import { link, lstat, mkdir, open, rename, rmdir, unlink } from "node:fs/promises";
import { getSystemErrorName, promisify } from "node:util";

/** Place one item without clobbering a name another writer claimed. */
export async function renameWithoutReplacing(source: string, destination: string, sourceInfo: Stats, move: (from: string, to: string) => Promise<void> = rename): Promise<void> {
  if (process.platform === "darwin") {
    const moved = await macRenameWithoutReplacing(source, destination).then(() => true, (error: NodeJS.ErrnoException) => {
      // If the helper stopped after the syscall, the item may already be there.
      if (!lstatSync(source, { throwIfNoEntry: false }) && sameFileAt(destination, sourceInfo)) return true;
      // Some volumes omit RENAME_EXCL. A regular file can still claim its name with a hard link.
      if (["ENOTSUP", "EOPNOTSUPP", "ENOSYS"].includes(error.code ?? "")) return false;
      throw error;
    });
    if (moved) return;
    if (sourceInfo.isFile()) {
      try {
        await link(source, destination);
      } catch (error) {
        if (!["ENOTSUP", "EOPNOTSUPP", "ENOSYS", "EPERM"].includes((error as NodeJS.ErrnoException).code ?? "")) throw error;
        throw new Error("This drive cannot safely claim the destination name. Copy the item to another drive and try again.", { cause: error });
      }
      if (!sameFileAt(source, sourceInfo) || !sameFileAt(destination, sourceInfo)) throw new Error("The item changed while it was moving. Check both locations before trying again.");
      await unlink(source);
      return;
    }
    throw new Error("This drive cannot move this item without risking a replacement. Copy it to another drive and try again.");
  }

  // Reserve an empty directory or file when the volume cannot rename exclusively.
  const folder = sourceInfo.isDirectory();
  let claim: Stats;
  if (folder) {
    await mkdir(destination, { mode: 0o700 });
    claim = await lstat(destination);
  } else {
    const handle = await open(destination, "wx", 0o600);
    try { claim = await handle.stat(); } finally { await handle.close(); }
  }
  try {
    if (!sameFileAt(destination, claim)) throw Object.assign(new Error("The destination changed. Choose a new name and try again."), { code: "EEXIST" });
    await move(source, destination);
  } catch (error) {
    if (sameFileAt(destination, claim)) await (folder ? rmdir(destination) : unlink(destination)).catch(() => undefined);
    throw error;
  }
}

function sameFileAt(path: string, expected: Stats): boolean {
  const current = lstatSync(path, { throwIfNoEntry: false });
  return current?.dev === expected.dev && current.ino === expected.ino;
}

const runRenameTool = promisify(execFile);
// Node has no atomic no-replace rename for directories. Ask macOS, passing
// the paths separately from this fixed script. RENAME_EXCL is 0x00000004.
const macExclusiveRenameScript = `
ObjC.bindFunction("renamex_np", ["int", ["char *", "char *", "unsigned int"]]);
ObjC.bindFunction("__error", ["int *", []]);
function run(paths) {
  return $.renamex_np(paths[0], paths[1], 4) === 0 ? 0 : $.__error()[0];
}
`;

async function macRenameWithoutReplacing(source: string, destination: string): Promise<void> {
  const result = await runRenameTool("/usr/bin/osascript", ["-l", "JavaScript", "-e", macExclusiveRenameScript, source, destination],
    { timeout: 5_000, maxBuffer: 4_096 });
  const resultText = result.stdout.trim();
  if (resultText === "0") return;
  if (!/^[1-9]\d*$/.test(resultText)) throw Error("macOS could not claim the destination.");
  const code = getSystemErrorName(-Number(resultText));
  throw Object.assign(new Error(code === "EEXIST" ? `An item already exists at ${destination}` : `macOS could not move the item (${code}).`), { code });
}
