/**
 * Private copies of PDFs for the index reader (docs/index-and-recall.md).
 *
 * A PDF can be hundreds of megabytes. The host does not read it into its own
 * memory or send it to the reader by message: it copies the file once, in
 * pieces of a megabyte with a turn of its event loop after each, hashing as it
 * goes, into a file of its own under the app's state folder (a folder only the
 * person can open, the file readable only by them), and hands the reader that
 * file's path. The reader reads the copy; it never opens a file in a Connected
 * Folder, so Eject, a deletion, or a disconnect never waits on it. The host's
 * handle on the person's file is closed as soon as the copy is made.
 *
 * A copy lives while its PDF has pages waiting for recognition (so a file is
 * read and hashed once per version, not again for each pass), and is removed
 * when the PDF is settled, when a read is stopped or ends the reader, when the
 * file changes, and when the app starts (`sweepReaderCopies`).
 */

import { createHash, randomUUID } from "node:crypto";
import { constants, rmSync } from "node:fs";
import { mkdir, open, rm, stat } from "node:fs/promises";
import { join } from "node:path";

import { ampleFileStateRoot } from "../state-paths.js";

/** The folder of copies: machine-local state, never a Connected Folder. */
export function readerCopiesDir(): string {
  return join(ampleFileStateRoot(), "index-reader-copies");
}

/** Bytes copied and hashed between turns of the event loop. */
const pieceBytes = 1024 * 1024;

export type ReaderCopy =
  | { status: "copied"; path: string; sha256: string; size: number }
  | { status: "changed" | "too-large" | "unreadable" | "retry" };

/** Errors that can pass: a drive waking, access granted later. */
const transientErrors = new Set(["EACCES", "EPERM", "EBUSY", "EAGAIN", "EIO", "ETIMEDOUT", "EMFILE", "ENFILE"]);

/**
 * Copies a file the walk listed into a private copy, hashing it as it goes:
 * its path and SHA-256, or why there is none (the file changed since the walk,
 * is past `limit`, or cannot be read). Stopped by `signal` between pieces.
 */
export async function copyForReader(file: string, expected: { size: number; mtimeMs: number }, limit: number, signal?: AbortSignal): Promise<ReaderCopy> {
  if (expected.size > limit) return { status: "too-large" };
  let source: Awaited<ReturnType<typeof open>> | undefined;
  let target: Awaited<ReturnType<typeof open>> | undefined;
  const directory = readerCopiesDir();
  const copy = join(directory, `${randomUUID()}.pdf`);
  let kept = false;
  try {
    source = await open(file, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    const before = await source.stat();
    if (!before.isFile()) return { status: "unreadable" };
    if (before.size !== expected.size || before.mtimeMs !== expected.mtimeMs) return { status: "changed" };
    if (before.size > limit) return { status: "too-large" };
    await mkdir(directory, { recursive: true, mode: 0o700 });
    target = await open(copy, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL, 0o600);
    const hash = createHash("sha256");
    const piece = Buffer.allocUnsafe(pieceBytes);
    let offset = 0;
    while (offset < before.size) {
      if (signal?.aborted) throw Object.assign(new Error("Indexing stopped."), { name: "AbortError" });
      const { bytesRead } = await source.read(piece, 0, Math.min(pieceBytes, before.size - offset), offset);
      if (!bytesRead) break;
      const slice = piece.subarray(0, bytesRead);
      hash.update(slice);
      await target.write(slice, 0, bytesRead, offset);
      offset += bytesRead;
      await new Promise((resolve) => setImmediate(resolve));
    }
    const after = await source.stat();
    if (offset !== before.size || after.size !== before.size || after.mtimeMs !== before.mtimeMs) return { status: "changed" };
    kept = true;
    return { status: "copied", path: copy, sha256: hash.digest("hex"), size: before.size };
  } catch (error) {
    if ((error as Error).name === "AbortError") throw error;
    const code = (error as NodeJS.ErrnoException).code ?? "";
    if (code === "ENOENT" || code === "ENOTDIR") return { status: "changed" };
    if (transientErrors.has(code)) return { status: "retry" };
    return { status: "unreadable" };
  } finally {
    await source?.close().catch(() => undefined);
    await target?.close().catch(() => undefined);
    if (!kept) await rm(copy, { force: true }).catch(() => undefined);
  }
}

/** Removes a copy (a missing one is fine). */
export async function removeReaderCopy(path: string | undefined): Promise<void> {
  if (path) await rm(path, { force: true }).catch(() => undefined);
}

/** Whether a copy is still there, at the size it was made. */
export async function readerCopyPresent(path: string, size: number): Promise<boolean> {
  try { return (await stat(path)).size === size; } catch { return false; }
}

/** The same, at once: when the index service starts, before any pass can make a copy. */
export function sweepReaderCopiesNow(): void {
  held.clear();
  try { rmSync(readerCopiesDir(), { recursive: true, force: true }); } catch { /* Swept at the next start. */ }
}

/** Removes every copy: at startup, nothing can still be using one. */
export async function sweepReaderCopies(): Promise<void> {
  held.clear();
  await rm(readerCopiesDir(), { recursive: true, force: true }).catch(() => undefined);
}

/** Copies kept while their PDF has pages waiting, by content, with the Connected Folder they came from. */
const held = new Map<string, { path: string; size: number; connectedFolderRoot: string }>();

/** Keeps a copy for the PDF's next recognition pass. */
export function holdReaderCopy(sha256: string, copy: { path: string; size: number }, connectedFolderRoot: string): void {
  const previous = held.get(sha256);
  if (previous && previous.path !== copy.path) void removeReaderCopy(previous.path);
  held.set(sha256, { ...copy, connectedFolderRoot });
}

/** A kept copy of this content, if it is still there. */
export async function heldReaderCopy(sha256: string): Promise<{ path: string; size: number } | null> {
  const copy = held.get(sha256);
  if (!copy) return null;
  if (await readerCopyPresent(copy.path, copy.size)) return copy;
  held.delete(sha256);
  return null;
}

/** Lets go of a content's copy: its PDF is settled, or its read stopped or failed. */
export async function releaseReaderCopy(sha256: string): Promise<void> {
  const copy = held.get(sha256);
  held.delete(sha256);
  await removeReaderCopy(copy?.path);
}

/** Lets go of every copy from one Connected Folder (it is disconnected or deleted). */
export async function releaseReaderCopiesOf(connectedFolderRoot: string): Promise<void> {
  for (const [sha256, copy] of [...held]) if (copy.connectedFolderRoot === connectedFolderRoot) await releaseReaderCopy(sha256);
}
