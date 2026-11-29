/**
 * Private copies of PDFs for the index reader (docs/index-and-recall.md).
 *
 * A PDF can be hundreds of megabytes. The host does not read it into its own
 * memory or send it to the reader by message: it copies the file, in pieces
 * of a megabyte with a turn of its event loop after each, hashing as it goes,
 * into a file of its own, and hands the reader that file's path. The reader
 * reads the copy; it never opens a file in a Connected Folder, so Eject, a
 * deletion, or a disconnect never waits on it. The host's handle on the
 * person's file is closed as soon as the copy is made.
 *
 * A copy exists only while one read of its PDF is under way: it is made for
 * that read (the text layer, or one recognition turn) and removed when the
 * read ends, however it ends. The index reads one file at a time, so at most
 * one copy exists at a time. Copies live in a folder of this process's own
 * under `index-reader-copies/` in the app's state folder (only the person can
 * open it; each copy is readable only by them). The folder is removed when the
 * process exits, and a later process removes folders whose process is gone
 * (after a crash), never a live one's.
 *
 * A copy that cannot be written (the disk is full or nearly, or the state
 * folder cannot be written) is not the file's fault: the read is not tried,
 * and nothing counts against the file.
 */

import { createHash, randomUUID } from "node:crypto";
import { execFileSync } from "node:child_process";
import { constants, lstatSync, readdirSync, rmSync } from "node:fs";
import { lstat, mkdir, open, rm } from "node:fs/promises";
import { join } from "node:path";

import { freeDiskBytes } from "../disk-space.js";
export { readerCopyName } from "./reader-bounds.js";
import { ampleFileStateRoot } from "../state-paths.js";

/** The folder of every process's copies: machine-local state, never a Connected Folder. */
export function readerCopiesRoot(): string {
  return join(ampleFileStateRoot(), "index-reader-copies");
}

/**
 * This process's own folder of copies, named for it (its pid and the second
 * it started), so another process can tell when it is gone, even when its pid
 * has been given to a new process since.
 */
const startedAt = Math.round((Date.now() - process.uptime() * 1000) / 1000);
const owner = `${process.pid}-${startedAt}-${randomUUID().slice(0, 8)}`;
export function readerCopiesDir(): string {
  return join(readerCopiesRoot(), owner);
}


/** Bytes copied and hashed between turns of the event loop. */
const pieceBytes = 1024 * 1024;

/** Free space a copy always leaves on the state folder's disk, beyond its own size. */
export const readerCopyReserveBytes = 256 * 1024 * 1024;

/** Why a copy could not be written: not the file's fault. */
export type ReaderCopyProblem = "disk-full" | "not-writable";

export type ReaderCopy =
  | { status: "copied"; path: string; sha256: string; size: number }
  | { status: "changed" | "too-large" | "unreadable" | "retry" }
  | { status: "not-copied"; problem: ReaderCopyProblem };

/** Errors reading the source that can pass: a drive waking, access granted later. */
const transientErrors = new Set(["EACCES", "EPERM", "EBUSY", "EAGAIN", "EIO", "ETIMEDOUT", "EMFILE", "ENFILE"]);
/** Errors writing the copy that mean the disk is full. */
const fullErrors = new Set(["ENOSPC", "EDQUOT", "EFBIG"]);

class CopyWriteFailure extends Error {
  constructor(readonly problem: ReaderCopyProblem) { super(problem); }
}

/**
 * A folder of ours to write into: a real directory, not a link, owned by
 * this user, made (owner only) if missing. Anything else is "not-writable".
 */
async function ownFolder(path: string): Promise<void> {
  try {
    await mkdir(path, { mode: 0o700 });
  } catch (error) {
    const code = (error as NodeJS.ErrnoException).code ?? "";
    if (fullErrors.has(code)) throw new CopyWriteFailure("disk-full");
    if (code !== "EEXIST") throw new CopyWriteFailure("not-writable");
  }
  const info = await lstat(path).catch(() => null);
  const uid = typeof process.getuid === "function" ? process.getuid() : null;
  if (!info || !info.isDirectory() || info.isSymbolicLink() || (uid !== null && info.uid !== uid)) throw new CopyWriteFailure("not-writable");
}

/**
 * Copies a file the walk listed into a private copy, hashing it as it goes:
 * its path and SHA-256; or why there is none: the file changed since the
 * walk, is past `limit`, or cannot be read (the file's), or the copy cannot
 * be written (`not-copied`: the disk's or the app's). Stopped by `signal`
 * between pieces.
 */
export async function copyForReader(file: string, expected: { size: number; mtimeMs: number }, limit: number, signal?: AbortSignal): Promise<ReaderCopy> {
  if (expected.size > limit) return { status: "too-large" };
  let source: Awaited<ReturnType<typeof open>> | undefined;
  let target: Awaited<ReturnType<typeof open>> | undefined;
  const copy = join(readerCopiesDir(), `${randomUUID()}.pdf`);
  let kept = false;
  try {
    try {
      source = await open(file, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    } catch (error) {
      return sourceFailure(error);
    }
    const before = await source.stat();
    if (!before.isFile()) return { status: "unreadable" };
    if (before.size !== expected.size || before.mtimeMs !== expected.mtimeMs) return { status: "changed" };
    if (before.size > limit) return { status: "too-large" };
    // Room for the copy and a reserve, or none is made.
    try { await mkdir(ampleFileStateRoot(), { recursive: true, mode: 0o700 }); } catch (error) {
      throw new CopyWriteFailure(fullErrors.has((error as NodeJS.ErrnoException).code ?? "") ? "disk-full" : "not-writable");
    }
    await ownFolder(readerCopiesRoot());
    await ownFolder(readerCopiesDir());
    const free = await freeDiskBytes(readerCopiesDir());
    if (free !== null && free < before.size + readerCopyReserveBytes) throw new CopyWriteFailure("disk-full");
    try {
      target = await open(copy, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | constants.O_NOFOLLOW, 0o600);
    } catch (error) {
      throw new CopyWriteFailure(fullErrors.has((error as NodeJS.ErrnoException).code ?? "") ? "disk-full" : "not-writable");
    }
    const hash = createHash("sha256");
    const piece = Buffer.allocUnsafe(pieceBytes);
    let offset = 0;
    while (offset < before.size) {
      if (signal?.aborted) throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
      let bytesRead: number;
      try { ({ bytesRead } = await source.read(piece, 0, Math.min(pieceBytes, before.size - offset), offset)); } catch (error) { return sourceFailure(error); }
      if (!bytesRead) break;
      const slice = piece.subarray(0, bytesRead);
      hash.update(slice);
      try { await target.write(slice, 0, bytesRead, offset); } catch (error) {
        throw new CopyWriteFailure(fullErrors.has((error as NodeJS.ErrnoException).code ?? "") ? "disk-full" : "not-writable");
      }
      offset += bytesRead;
      await new Promise((resolve) => setImmediate(resolve));
    }
    const after = await source.stat();
    if (offset !== before.size || after.size !== before.size || after.mtimeMs !== before.mtimeMs) return { status: "changed" };
    kept = true;
    return { status: "copied", path: copy, sha256: hash.digest("hex"), size: before.size };
  } catch (error) {
    if (error instanceof CopyWriteFailure) return { status: "not-copied", problem: error.problem };
    if ((error as Error).name === "AbortError") throw error;
    return sourceFailure(error);
  } finally {
    await source?.close().catch(() => undefined);
    await target?.close().catch(() => undefined);
    if (!kept) await rm(copy, { force: true }).catch(() => undefined);
  }
}

function sourceFailure(error: unknown): ReaderCopy {
  if ((error as Error).name === "AbortError") throw error;
  const code = (error as NodeJS.ErrnoException).code ?? "";
  if (code === "ENOENT" || code === "ENOTDIR") return { status: "changed" };
  if (transientErrors.has(code)) return { status: "retry" };
  return { status: "unreadable" };
}

/** Removes a copy (a missing one is fine). */
export async function removeReaderCopy(path: string | undefined): Promise<void> {
  if (path) await rm(path, { force: true }).catch(() => undefined);
}

/** Removes this process's folder of copies: when the index closes, and when the process exits. */
export function removeOwnReaderCopies(): void {
  try { rmSync(readerCopiesDir(), { recursive: true, force: true }); } catch { /* Swept by a later start. */ }
}

/**
 * Removes the folders of processes that are gone (a crash left their copies):
 * never a live process's, so a second process on the same state folder (a
 * test, a script, the command line's host) cannot take a running app's copy.
 */
export function sweepReaderCopies(): void {
  let names: string[];
  try { names = readdirSync(readerCopiesRoot()); } catch { return; }
  for (const name of names) {
    if (name === owner) continue;
    const match = /^(\d+)-(\d+)-/u.exec(name);
    const pid = Number(match?.[1]);
    const started = Number(match?.[2]);
    // A live process with that pid that started when the folder's did is its owner: left alone.
    if (Number.isInteger(pid) && pid > 0 && alive(pid) && sameStart(pid, started)) continue;
    const path = join(readerCopiesRoot(), name);
    try {
      if (lstatSync(path).isSymbolicLink()) { rmSync(path, { force: true }); continue; }
      rmSync(path, { recursive: true, force: true });
    } catch { /* Tried again at the next start. */ }
  }
}

/** Whether the process with this pid started at `started` (seconds since 1970), to within a few seconds. */
function sameStart(pid: number, started: number): boolean {
  if (pid === process.pid) return Math.abs(started - startedAt) <= 2;
  try {
    // Elapsed time since it started: [[dd-]hh:]mm:ss.
    const elapsed = execFileSync("/bin/ps", ["-o", "etime=", "-p", String(pid)], { encoding: "utf8", timeout: 2_000 }).trim();
    const match = /^(?:(\d+)-)?(?:(\d+):)?(\d+):(\d+)$/u.exec(elapsed);
    if (!match) return true;
    const seconds = Number(match[1] ?? 0) * 86_400 + Number(match[2] ?? 0) * 3_600 + Number(match[3]) * 60 + Number(match[4]);
    return Math.abs(Date.now() / 1000 - seconds - started) <= 3;
  } catch {
    // Cannot tell: keep the folder rather than take a live process's copy.
    return true;
  }
}

function alive(pid: number): boolean {
  try { process.kill(pid, 0); return true; } catch (error) { return (error as NodeJS.ErrnoException).code === "EPERM"; }
}

// A quit that skips the index's own close still takes this process's copies with it: an ordinary exit,
// and the signals that end a process. A signal's own handling is unchanged: when nothing else handles it,
// it is raised again once the copies are gone, so a quit is never swallowed. A forced kill (SIGKILL), a
// crash, or a power loss leaves the folder for the next start's sweep.
process.once("exit", removeOwnReaderCopies);
for (const signal of ["SIGTERM", "SIGINT", "SIGHUP"] as const) {
  const onSignal = () => {
    removeOwnReaderCopies();
    if (process.listenerCount(signal) === 0) process.kill(process.pid, signal);
  };
  process.once(signal, onSignal);
}
