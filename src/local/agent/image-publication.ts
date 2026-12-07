import { execFile, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { constants, lstatSync, renameSync, unlinkSync, type BigIntStats } from "node:fs";
import { access, link, open, type FileHandle } from "node:fs/promises";
import { dirname, extname, isAbsolute, join } from "node:path";
import { promisify } from "node:util";

import { assertOutsideNestedFolders, resolveConnectedFolderPath, withConnectedFolderHistoryOperation } from "../connected-folder.js";
import { ordinaryDirectoryRoot, withOrdinaryDirectory } from "../ordinary-directory.js";
import { generatedImageExtensions } from "./generated-image-store.js";

const run = promisify(execFile);
const imageTypes = new Map([...generatedImageExtensions].map(([type, extension]) => [extension, type]));
imageTypes.set(".jpeg", "image/jpeg");

export function imageFileName(name: string, mimeType: string): string {
  const extension = extname(name).toLowerCase();
  if (imageTypes.get(extension) === mimeType) return name;
  const actual = generatedImageExtensions.get(mimeType);
  if (!actual) throw new Error("The provider returned an unsupported picture format. Try another image model.");
  const stem = imageTypes.has(extension) ? name.slice(0, -extension.length) : name;
  return stem + actual;
}

function destinationChanged(): Error {
  return new Error("The image destination changed. Choose the file again and retry.");
}

function statImage(path: string): BigIntStats | undefined {
  const info = lstatSync(path, { bigint: true, throwIfNoEntry: false });
  if (info && (!info.isFile() || info.nlink !== 1n)) throw new Error("Choose an ordinary image file with a single link.");
  return info;
}

/** Pin the deepest directory that already exists without creating folders for a provider call that may fail. */
function pinImageDirectory(root: string, file: string): () => void {
  let directory = dirname(file);
  let info = lstatSync(directory, { bigint: true, throwIfNoEntry: false });
  while (!info && directory !== root) {
    directory = dirname(directory);
    info = lstatSync(directory, { bigint: true, throwIfNoEntry: false });
  }
  if (!info?.isDirectory()) throw new Error("Choose an ordinary folder for the image.");
  const { dev, ino } = info;
  return () => {
    const now = lstatSync(directory, { bigint: true, throwIfNoEntry: false });
    if (now?.dev !== dev || now.ino !== ino) throw destinationChanged();
  };
}

function checkOriginal(path: string, original: BigIntStats): void {
  const now = statImage(path);
  if (now?.dev !== original.dev || now.ino !== original.ino || now.ctimeNs !== original.ctimeNs) throw destinationChanged();
}

async function preserveMacImageMetadata(original: BigIntStats, staged: FileHandle): Promise<void> {
  // cp -p carries Mac ACLs, flags, resource forks and extended attributes.
  // Address each inode directly so a changed name cannot redirect the copy.
  const inodePath = (info: BigIntStats) => `/.vol/${info.dev}/${info.ino}`;
  try {
    const { stderr } = await run("/bin/cp", ["-p", inodePath(original), inodePath(await staged.stat({ bigint: true }))], { env: { LC_ALL: "C", PATH: "/usr/bin:/bin" } });
    const copy = await staged.stat({ bigint: true });
    if (stderr || copy.uid !== original.uid || copy.gid !== original.gid || copy.mode !== original.mode) throw new Error("Incomplete metadata copy.");
  } catch (cause) {
    throw new Error("Could not preserve the existing image’s Mac file information. Choose a new file name.", { cause });
  }
  await staged.truncate(0);
}

// Python's Linux xattr functions operate directly on inherited descriptors, including
// POSIX ACLs stored as system.posix_acl_access. The interpreter loads only its stdlib.
const linuxImageMetadata = `
import array, errno, fcntl, os, stat

def attributes(fd):
    return {name: os.getxattr(fd, name) for name in os.listxattr(fd)}

def identity(fd):
    info = os.fstat(fd)
    return info.st_uid, info.st_gid, info.st_mode

def flags(fd):
    # FS_IOC_GETFLAGS from linux/fs.h; the ioctl is sized as a native long.
    buffer = array.array("l", [0])
    try:
        fcntl.ioctl(fd, 0x80006601 | (buffer.itemsize << 16), buffer, True)
    except OSError as error:
        if error.errno in (errno.ENOTTY, errno.EOPNOTSUPP):
            return None
        raise
    return buffer[0]

source, staged = 3, 4
if flags(source) != flags(staged):
    raise OSError("The replacement has different filesystem flags.")
uid, gid, mode = identity(source)
original = attributes(source)
if mode & (stat.S_ISUID | stat.S_ISGID) or original.keys() & {"security.capability", "security.ima", "security.evm"}:
    raise OSError("The original carries executable privileges or an integrity signature.")
if identity(staged)[:2] != (uid, gid):
    os.fchown(staged, uid, gid)
os.fchmod(staged, mode & 0o7777)
current = attributes(staged)
for name in current.keys() - original.keys():
    os.removexattr(staged, name)
for name, value in original.items():
    if current.get(name) != value:
        os.setxattr(staged, name, value)
if identity(staged) != (uid, gid, mode) or attributes(staged) != original:
    raise OSError("Incomplete metadata copy.")
`;

async function preserveLinuxImageMetadata(target: string, original: BigIntStats, staged: FileHandle): Promise<void> {
  try {
    const source = await open(target, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    try {
      const info = await source.stat({ bigint: true });
      if (info.dev !== original.dev || info.ino !== original.ino || info.ctimeNs !== original.ctimeNs) throw destinationChanged();
      const child = spawn("/usr/bin/python3", ["-I", "-S", "-c", linuxImageMetadata], {
        stdio: ["ignore", "ignore", "ignore", source.fd, staged.fd],
        env: { LC_ALL: "C", PATH: "/usr/bin:/bin" },
        timeout: 15_000, killSignal: "SIGKILL",
      });
      const [status] = await once(child, "close");
      if (status !== 0) throw new Error("Incomplete metadata copy.");
    } finally { await source.close(); }
  } catch (cause) {
    throw new Error("Could not preserve the existing image’s Linux file information. Choose a new file name.", { cause });
  }
}

/** Pin the only file this request may replace. A name supplied by the returned
 * format, or a name that was free, must still be free at publication. */
export async function prepareImagePublication(folder: string, requested: string) {
  const root = await ordinaryDirectoryRoot(folder);
  const name = requested.trim().replace(/\\/g, "/");
  const parts = name.split("/");
  if (isAbsolute(name) || parts.some(part => !part || part === "." || part === "..")) {
    throw new Error("Save the image to a relative path inside this folder, for example images/banner.png.");
  }
  if (parts.some(part => part.toLowerCase() === ".git")) throw new Error("Choose an image path outside hidden Git folders.");
  const namedFile = resolveConnectedFolderPath(root, name);
  await assertOutsideNestedFolders(folder, name);
  const checkDirectory = pinImageDirectory(root, namedFile);
  const original = imageTypes.has(extname(name).toLowerCase()) ? statImage(namedFile) : undefined;
  const leaf = parts.pop()!;

  return async (mimeType: string, bytes: Buffer, signal?: AbortSignal) => withConnectedFolderHistoryOperation(folder, async () => {
    const fileName = imageFileName(leaf, mimeType);
    const path = [...parts, fileName].join("/");
    const file = resolveConnectedFolderPath(root, path);
    await assertOutsideNestedFolders(folder, path);
    checkDirectory();
    const replace = path === name ? original : undefined;
    await withOrdinaryDirectory(root, parts, async (directory, checkLocation) => {
      const target = join(directory, fileName);
      if (replace) {
        checkOriginal(target, replace);
        await access(target, constants.W_OK);
      }

      const temporary = join(directory, `.amplefile-image-${randomUUID()}.tmp`);
      const staged = await open(temporary, "wx", replace ? 0o600 : 0o666);
      try {
        if (replace && process.platform === "darwin") await preserveMacImageMetadata(replace, staged);
        await staged.writeFile(bytes, { signal });
        // Apply access rules only when every byte of the replacement is ready.
        if (replace && process.platform === "linux") await preserveLinuxImageMetadata(target, replace, staged);
        if (replace && process.platform !== "linux" && process.platform !== "darwin") await staged.chmod(Number(replace.mode & 0o777n));
        await staged.sync();
        const ready = await staged.stat({ bigint: true });
        await checkLocation();
        checkDirectory();
        signal?.throwIfAborted();
        checkOriginal(temporary, ready);
        if (replace) {
          checkOriginal(target, replace);
          renameSync(temporary, target);
        } else {
          await link(temporary, target).catch((error: NodeJS.ErrnoException) => {
            if (error.code === "EEXIST") throw new Error(`${path} already exists. Choose a new image file name.`);
            throw error;
          });
        }
      } finally {
        try {
          const held = await staged.stat({ bigint: true });
          const named = lstatSync(temporary, { bigint: true, throwIfNoEntry: false });
          if (named?.dev === held.dev && named.ino === held.ino) unlinkSync(temporary);
        } finally { await staged.close(); }
      }
    });
    return { path, file };
  });
}
