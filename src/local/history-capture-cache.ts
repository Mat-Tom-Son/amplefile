import type { BigIntStats } from "node:fs";
import { lstat, mkdir, readFile, realpath, rename, rm, writeFile } from "node:fs/promises";
import { randomUUID } from "node:crypto";
import { dirname, join, sep } from "node:path";

import { connectedFolderHistoryRoot } from "./state-paths.js";
import { parseMacMountTable, parseMountInfo, readMacMountTable, readMountInfo } from "./volumes.js";

/**
 * What a History capture remembers between captures, so an unchanged file is
 * not read and hashed again (docs/product-model.md, History).
 *
 * The cache lives in the Connected Folder's machine-local History state, never
 * in the folder. Each entry maps a path to the file's identity when it was
 * hashed — device, inode, size, and the modification and change times in
 * nanoseconds — and the hash. A capture reuses a hash only when all of these
 * hold:
 *
 * - the file's identity now is exactly the recorded one. A program can put
 *   back a file's size and modification time after rewriting it, but not its
 *   change time, which the kernel sets on every write and every metadata
 *   change; replacing a file (a save that renames a new file into place, a
 *   copy, a restore) gives it a new inode;
 * - the entry is not racy: neither recorded time falls within
 *   {@link racyWindowNs} of the start of the capture that recorded it. A write
 *   landing in the same timestamp tick as the one recorded could otherwise
 *   leave every time unchanged (git's "racy" rule). Such a file is hashed
 *   again until a capture records it well after its last change;
 * - the file is on the Connected Folder root's own volume, that volume keeps
 *   fine-grained, kernel-maintained change times ({@link trustedCaptureVolume}),
 *   and the file is not inside a File Provider sync folder. A file on another
 *   mount inside the folder, or in a sync folder beneath it, is always hashed;
 * - the blob for the hash is still in the object store, so a restore point
 *   never names content History no longer holds.
 *
 * A damaged or unreadable cache is simply empty, and a lost write only costs
 * a re-hash, so the cache is written without a flush.
 */

/** The time either side of a capture's start in which a recorded file time is too close to trust. */
export const racyWindowNs = 1_000_000_000n;

export interface CaptureIdentity {
  dev: bigint;
  ino: bigint;
  size: bigint;
  mtimeNs: bigint;
  ctimeNs: bigint;
}

export interface CaptureCacheEntry extends CaptureIdentity {
  hashSha256: string;
  /** When the capture that hashed the file started, in nanoseconds since the epoch. */
  capturedAtNs: bigint;
}

const cacheSchemaVersion = 1;
const cacheFileName = "capture-cache.json";

export function captureIdentity(info: BigIntStats): CaptureIdentity {
  return { dev: info.dev, ino: info.ino, size: info.size, mtimeNs: info.mtimeNs, ctimeNs: info.ctimeNs };
}

export function sameCaptureIdentity(left: CaptureIdentity, right: CaptureIdentity): boolean {
  return left.dev === right.dev && left.ino === right.ino && left.size === right.size
    && left.mtimeNs === right.mtimeNs && left.ctimeNs === right.ctimeNs;
}

/** The recorded hash when the file is provably the one that was hashed; null when it must be read again. */
export function reusableCapturedHash(entry: CaptureCacheEntry | undefined, current: CaptureIdentity): string | null {
  if (!entry || !sameCaptureIdentity(entry, current)) return null;
  const settledBefore = entry.capturedAtNs - racyWindowNs;
  if (entry.mtimeNs >= settledBefore || entry.ctimeNs >= settledBefore) return null;
  return entry.hashSha256;
}

export function captureStartNs(): bigint {
  return BigInt(Date.now()) * 1_000_000n;
}

function cachePath(connectedFolderRoot: string): string {
  return join(connectedFolderHistoryRoot(connectedFolderRoot), cacheFileName);
}

const decimal = /^-?\d{1,30}$/u;
const hashPattern = /^[a-f0-9]{64}$/u;

export async function readCaptureCache(connectedFolderRoot: string): Promise<Map<string, CaptureCacheEntry>> {
  const entries = new Map<string, CaptureCacheEntry>();
  let value: unknown;
  try {
    value = JSON.parse(await readFile(cachePath(connectedFolderRoot), "utf8"));
  } catch {
    return entries;
  }
  const record = value as { schemaVersion?: unknown; files?: unknown };
  if (!record || record.schemaVersion !== cacheSchemaVersion || !Array.isArray(record.files)) return entries;
  for (const row of record.files) {
    if (!Array.isArray(row) || row.length !== 8) continue;
    const [path, dev, ino, size, mtimeNs, ctimeNs, capturedAtNs, hashSha256] = row as unknown[];
    if (typeof path !== "string" || !path || typeof hashSha256 !== "string" || !hashPattern.test(hashSha256)) continue;
    const numbers = [dev, ino, size, mtimeNs, ctimeNs, capturedAtNs];
    if (!numbers.every((item) => typeof item === "string" && decimal.test(item))) continue;
    const [devN, inoN, sizeN, mtimeN, ctimeN, capturedN] = (numbers as string[]).map((item) => BigInt(item)) as [bigint, bigint, bigint, bigint, bigint, bigint];
    entries.set(path, { dev: devN, ino: inoN, size: sizeN, mtimeNs: mtimeN, ctimeNs: ctimeN, capturedAtNs: capturedN, hashSha256 });
  }
  return entries;
}

export async function writeCaptureCache(connectedFolderRoot: string, entries: Map<string, CaptureCacheEntry>): Promise<void> {
  const path = cachePath(connectedFolderRoot);
  const files = [...entries].sort(([left], [right]) => left < right ? -1 : left > right ? 1 : 0).map(([file, entry]) => [
    file, `${entry.dev}`, `${entry.ino}`, `${entry.size}`, `${entry.mtimeNs}`, `${entry.ctimeNs}`, `${entry.capturedAtNs}`, entry.hashSha256,
  ]);
  const temporary = `${path}.${process.pid}.${randomUUID().slice(0, 8)}.tmp`;
  try {
    await mkdir(dirname(path), { recursive: true });
    await writeFile(temporary, JSON.stringify({ schemaVersion: cacheSchemaVersion, files }), { flag: "wx" });
    await rename(temporary, path);
  } catch {
    // Best effort: without the cache the next capture hashes everything.
    await rm(temporary, { force: true }).catch(() => undefined);
  }
}

/** Kernel file systems whose change time is kept by the kernel to the nanosecond. */
const linuxTrustedFileSystems = new Set(["ext4", "btrfs", "xfs", "tmpfs"]);
/** Where macOS File Provider sync services (iCloud Drive, Google Drive for desktop, OneDrive, Dropbox) keep their folders. */
const fileProviderSegments = [`${sep}Library${sep}CloudStorage${sep}`, `${sep}Library${sep}Mobile Documents${sep}`];
const volumeTrustTtlMs = 60_000;
const volumeTrust = new Map<string, { trusted: boolean; at: number }>();

/** Whether a path is a File Provider sync folder or inside one. */
export function isFileProviderPath(absolutePath: string): boolean {
  return fileProviderSegments.some((segment) => `${absolutePath}${sep}`.includes(segment));
}

/**
 * The volume a capture may trust file metadata on: the device the Connected
 * Folder's root is on, and the root's real path (to place each file for the
 * File Provider check). A file whose device differs is on another mount.
 */
export interface TrustedCaptureVolume {
  dev: bigint;
  realRoot: string;
}

/** Whether one file's metadata may stand for its content in this capture. */
export function captureTrustsFile(volume: TrustedCaptureVolume | null, relativePath: string, identity: CaptureIdentity): boolean {
  return volume !== null && identity.dev === volume.dev && !isFileProviderPath(join(volume.realRoot, relativePath));
}

/** true trusts the root's real device; a device number stands in for it; false trusts nothing. */
type VolumeTrustOverride = (connectedFolderRoot: string) => boolean | { dev: bigint } | Promise<boolean | { dev: bigint }>;
let volumeTrustForTests: VolumeTrustOverride | null = null;

/** Tests decide whether a folder's volume is trusted; null restores the real check. */
export function setVolumeTrustForTests(override: VolumeTrustOverride | null): void {
  volumeTrustForTests = override;
  volumeTrust.clear();
}

/** The trusted volume holding a Connected Folder's root, or null when its file times cannot be relied on. */
export async function trustedCaptureVolume(connectedFolderRoot: string): Promise<TrustedCaptureVolume | null> {
  let realRoot: string;
  let dev: bigint;
  try {
    realRoot = await realpath(connectedFolderRoot);
    dev = (await lstat(realRoot, { bigint: true })).dev;
  } catch {
    return null;
  }
  const trusted = volumeTrustForTests ? await volumeTrustForTests(connectedFolderRoot) : await volumeTrustsFileMetadata(realRoot);
  if (trusted === false) return null;
  return { dev: trusted === true ? dev : trusted.dev, realRoot };
}

/**
 * Whether the volume holding a Connected Folder keeps change times a capture
 * can rely on. Conservative: only a local APFS volume on macOS (or ext4, btrfs,
 * xfs, or tmpfs on Linux), outside a File Provider sync folder, is trusted.
 * FAT, exFAT, HFS+ (one-second times), network shares (SMB, AFP, NFS, WebDAV),
 * FUSE and File Provider volumes, any mount that cannot be identified, and any
 * other platform always hash every file.
 */
export async function volumeTrustsFileMetadata(connectedFolderRoot: string): Promise<boolean> {
  if (volumeTrustForTests) return (await volumeTrustForTests(connectedFolderRoot)) !== false;
  if (process.platform !== "darwin" && process.platform !== "linux") return false;
  let real: string;
  try { real = await realpath(connectedFolderRoot); } catch { return false; }
  if (isFileProviderPath(real)) return false;
  const known = volumeTrust.get(real);
  if (known && Date.now() - known.at < volumeTrustTtlMs) return known.trusted;
  let trusted = false;
  try {
    const mounts = process.platform === "darwin"
      ? parseMacMountTable(await readMacMountTable()).map((mount) => ({ mountPoint: mount.mountPoint, fileSystem: mount.fileSystem, local: mount.options.includes("local") }))
      : parseMountInfo(await readMountInfo()).map((mount) => ({ mountPoint: mount.mountPoint, fileSystem: mount.fileSystem, local: true }));
    const holding = mounts
      .filter((mount) => mount.mountPoint === "/" || real === mount.mountPoint || real.startsWith(`${mount.mountPoint}/`))
      .sort((left, right) => right.mountPoint.length - left.mountPoint.length);
    // Mounted over again: the last listed mount at the longest mount point wins.
    const mount = holding.filter((item) => item.mountPoint === holding[0]?.mountPoint).at(-1);
    trusted = Boolean(mount && mount.local && (process.platform === "darwin" ? mount.fileSystem === "apfs" : linuxTrustedFileSystems.has(mount.fileSystem)));
  } catch {
    trusted = false;
  }
  volumeTrust.set(real, { trusted, at: Date.now() });
  return trusted;
}
