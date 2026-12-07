import { spawn } from "node:child_process";
import { once } from "node:events";

// Python's Linux xattr functions operate directly on descriptors, including
// POSIX ACLs stored as system.posix_acl_access and system.posix_acl_default.
const metadataFunctions = `
import array, errno, fcntl, os, stat

def attributes(fd_or_path, **options):
    return {name: os.getxattr(fd_or_path, name, **options) for name in os.listxattr(fd_or_path, **options)}

def flags(fd):
    # FS_IOC_GETFLAGS in linux/fs.h has the size of a native long.
    buffer = array.array("l", [0])
    try:
        fcntl.ioctl(fd, 0x80006601 | (buffer.itemsize << 16), buffer, True)
    except OSError as error:
        if error.errno in (errno.ENOTTY, errno.EOPNOTSUPP):
            return None
        raise
    return buffer[0]
`;

/** Run the bundled metadata operation with only the supplied file descriptors and system Python's stdlib. */
export async function runLinuxFileMetadata(operation: string, fds: readonly (number | "ignore")[], args: string[], timeout: number): Promise<string> {
  const child = spawn("/usr/bin/python3", ["-I", "-S", "-c", metadataFunctions + operation, ...args], {
    stdio: ["ignore", "pipe", "ignore", ...fds],
    env: { LC_ALL: "C", PATH: "/usr/bin:/bin" },
    timeout, killSignal: "SIGKILL",
  });
  let result = "";
  child.stdout!.setEncoding("utf8").on("data", (chunk: string) => { if (result.length <= 4096) result += chunk; });
  const [status] = await once(child, "close");
  if (status !== 0 || result.length > 4096) throw new Error("Could not verify Linux file metadata.");
  return result;
}

// Every component below the anchor is opened without following links. The procfs
// path for a symlink's own xattrs names it inside its pinned parent. Linux does not
// allow fgetxattr or FS_IOC_GETFLAGS on a symlink descriptor.
const compareExtras = `
import contextlib, ctypes, json, struct, sys

libc = ctypes.CDLL(None, use_errno=True)

def statx_flags(fd):
    # The first 16 bytes of the 256-byte Linux statx structure contain
    # stx_mask, stx_blksize and stx_attributes. AT_EMPTY_PATH names the held inode.
    result = ctypes.create_string_buffer(256)
    if libc.statx(fd, b"", 0x1000 | 0x100, 0x7ff, result) != 0:
        raise OSError(ctypes.get_errno(), "Could not read statx attributes.")
    # Mount-root, automount and atomic-write support describe the mount or device.
    return struct.unpack_from("=Q", result, 8)[0] & ~(0x1000 | 0x2000 | 0x400000)

def version(info):
    return info.st_dev, info.st_ino, info.st_mode, info.st_ctime_ns

@contextlib.contextmanager
def item(anchor, path):
    names = path.lstrip("/").split("/")
    if any(name in ("", ".", "..") for name in names):
        raise ValueError("Invalid metadata path.")
    with contextlib.ExitStack() as opened:
        def hold(fd):
            opened.callback(os.close, fd)
            return fd
        parent = hold(os.open("/", os.O_PATH | os.O_DIRECTORY)) if path.startswith("/") else anchor
        ancestors = []
        for name in names[:-1]:
            child = hold(os.open(name, os.O_PATH | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent))
            ancestors.append((parent, name, child))
            parent = child
        name = names[-1]
        pin = hold(os.open(name, os.O_PATH | os.O_NOFOLLOW, dir_fd=parent))
        original = os.fstat(pin)
        if stat.S_ISLNK(original.st_mode):
            # llistxattr/lgetxattr never dereference the leaf. A concurrent name
            # exchange, including one reversed while we read, changes its parent.
            before = version(os.fstat(parent))
            attrs = attributes(f"/proc/self/fd/{parent}/{name}", follow_symlinks=False)
            if version(os.fstat(parent)) != before:
                raise OSError("The link changed while checking it.")
            inode_flags = 0
        elif stat.S_ISREG(original.st_mode) or stat.S_ISDIR(original.st_mode):
            fd = hold(os.open(f"/proc/self/fd/{pin}", os.O_RDONLY | os.O_NONBLOCK))
            attrs = attributes(fd)
            inode_flags = flags(fd) or 0
        else:
            raise OSError("Unsupported file type.")
        yield stat.S_IFMT(original.st_mode), attrs, inode_flags, statx_flags(pin)
        if version(os.stat(name, dir_fd=parent, follow_symlinks=False)) != version(original):
            raise OSError("The item changed while checking it.")
        for directory, component, child in ancestors:
            if not os.path.samestat(os.stat(component, dir_fd=directory, follow_symlinks=False), os.fstat(child)):
                raise OSError("A folder moved while checking its contents.")

source, copy = sys.argv[1:3]
for index, relative in enumerate(sys.argv[3:]):
    original = os.path.join(source, relative) if relative else source
    destination = os.path.join(copy, relative) if relative else copy
    with item(3, original) as (kind, attrs, inode_flags, state), item(4, destination) as (other_kind, copied, other_flags, other_state):
        if kind != other_kind:
            raise OSError("The copy has a different file type.")
        missing = next((name for name, value in attrs.items() if copied.get(name) != value), None)
        if missing in ("system.posix_acl_access", "system.posix_acl_default"):
            missing = "ACL"
        if missing is None and ((inode_flags & ~other_flags) or (state & ~other_state)):
            missing = "flags"
    if missing is not None:
        print(json.dumps([index, missing]))
        break
`;

/** A parent already pinned by the desktop or the recovery store must be inherited
 * from Node. /proc/self/fd otherwise addresses the Python child's descriptors. */
function linuxPathAnchor(path: string): { path: string; fd: number | "ignore" } {
  const held = /^\/proc\/self\/fd\/(\d+)\/(.+)$/s.exec(path);
  if (held) return { fd: Number(held[1]), path: held[2]! };
  if (!path.startsWith("/")) throw new Error("Expected an absolute metadata path.");
  return { path, fd: "ignore" };
}

export async function linuxCopyLacks(source: string, copy: string, relative: string[], timeout: number): Promise<{ index: number; name: string } | null> {
  const from = linuxPathAnchor(source);
  const into = linuxPathAnchor(copy);
  const answer = await runLinuxFileMetadata(compareExtras, [from.fd, into.fd], [from.path, into.path, ...relative], timeout);
  if (!answer) return null;
  const [index, name] = JSON.parse(answer);
  if (!Number.isInteger(index) || index < 0 || index >= relative.length || typeof name !== "string" || !name) throw new Error("Invalid metadata response.");
  return { index, name };
}
