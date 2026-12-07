import { createHash, randomUUID } from "node:crypto";
import { constants, createReadStream, existsSync, lstatSync, type BigIntStats } from "node:fs";
import { copyFile, lstat, mkdir, open, readFile, readdir, rename, rm, rmdir, stat, writeFile, type FileHandle } from "node:fs/promises";
import { basename, dirname, join, relative, resolve, sep } from "node:path";

import {
  createFullHistoryCapturePolicy,
  createTargetedHistoryCapturePolicy,
  type HistoryCapturePolicy,
} from "./history-capture-policy.js";
import {
  captureIdentity,
  captureStartNs,
  captureTrustsFile,
  readCaptureCache,
  reusableCapturedHash,
  sameCaptureIdentity,
  trustedCaptureVolume,
  writeCaptureCache,
  type CaptureCacheEntry,
  type CaptureIdentity,
} from "./history-capture-cache.js";
import { datalessPaths, isCloudPlaceholder } from "./index/content-policy.js";
import type { HistoryPageInfo, HistoryPageOptions } from "../shared/history-review.js";
import { decodeRetrievalCursor, encodeRetrievalCursor, retrievalError } from "./retrieval-cursor.js";
import { isOfficeLockFileName } from "./office-lock-files.js";
import { ordinaryDirectoryRoot, ordinaryPathOpenFlag, pinnedFilePath, withOrdinaryDirectory } from "./ordinary-directory.js";
import { connectedFolderHistoryRoot } from "./state-paths.js";
import { comparableRelative, assertOutsideNestedFolders, assertConnectedFolderDoesNotContainState, ensureSafeConnectedFolderRoot, resolveConnectedFolderPath, nestedRegisteredConnectedFolderPaths, withConnectedFolderHistoryOperation } from "./connected-folder.js";

export interface CheckpointFileEntry {
  path: string;
  hashSha256: string;
  sizeBytes: number;
  modifiedAt: string;
}

export interface CheckpointMove {
  fromPath: string;
  toPath: string;
}

export interface CheckpointSkippedFile {
  path: string;
  sizeBytes: number;
  reason: CheckpointSkipReason;
}

/**
 * Why a capture left a path out. `not_downloaded` is an online-only file a
 * sync service has not downloaded: reading it would download it, so History
 * never does.
 */
export type CheckpointSkipReason = "too_large" | "unreadable" | "symbolic_link" | "excluded" | "not_downloaded";
export const checkpointSkipReasons: readonly CheckpointSkipReason[] = ["too_large", "unreadable", "symbolic_link", "excluded", "not_downloaded"];

export interface ConnectedFolderCheckpoint {
  schemaVersion: "0.2.0";
  checkpointId: string;
  createdAt: string;
  label?: string;
  reason: string;
  scope: "full" | "targeted";
  manifestHash: string;
  fileCount: number;
  totalBytes: number;
  skippedLargeFiles: string[];
  skippedFiles: CheckpointSkippedFile[];
  captureRoots: string[];
  deleteOnRestore: string[];
  movesOnRestore: CheckpointMove[];
  directories: string[];
  files: CheckpointFileEntry[];
}

export interface ConnectedFolderFileVersion {
  path: string;
  hashSha256: string;
  sizeBytes: number;
  modifiedAt: string;
  capturedAt: string;
  checkpointId: string;
  checkpointLabel?: string;
  source: "checkpoint";
}

export interface ConnectedFolderRestoreResult {
  restored: true;
  checkpointId: string;
  safetyCheckpointId: string;
  restoredFiles: string[];
  deletedFiles: string[];
  movedEntries: CheckpointMove[];
  unchangedFiles: number;
  skippedLargeFiles: string[];
}

export interface StoredBlobRef {
  hashSha256: string;
  sizeBytes: number;
}

const checkpointIdPattern = /^cp-[A-Za-z0-9-]{10,80}$/;

/**
 * How one capture reads. A Worker turn's captures and ordinary mutation
 * points use the capture cache; a restore, an undo, and a restore preview
 * read real bytes, because a wrong hash there would silently skip or refuse
 * the wrong file. A restore also reads the online-only files it must
 * overwrite or remove (`readPlaceholder`), as it always has: it is explicit
 * and rare, and without those bytes it could not be undone.
 */
interface CaptureOptions {
  /** False compares without storing content (a preview, undo's check). */
  persistBlobs?: boolean;
  /** False ignores the capture cache and reads every file. */
  useCache?: boolean;
  /** Online-only files this capture reads (downloading them) instead of recording as not downloaded. */
  readPlaceholder?: (path: string) => boolean;
}

let captureHashObserverForTests: ((path: string) => void) | null = null;
let datalessPathsForTests: ((root: string, paths: string[]) => Promise<Set<string> | null>) | null = null;

/** Tests see each file a capture reads and hashes; null stops. */
export function setCaptureHashObserverForTests(observer: ((path: string) => void) | null): void {
  captureHashObserverForTests = observer;
}

/** Tests say which files the file system marks dataless; null restores the real flag. */
export function setDatalessPathsForTests(source: ((root: string, paths: string[]) => Promise<Set<string> | null>) | null): void {
  datalessPathsForTests = source;
}
/** Files hashed concurrently during a capture; bounds memory for in-memory reads. */
const captureHashConcurrency = 8;
/** Files at or above this size are hashed from a stream instead of being read whole. */
const captureStreamHashBytes = 8 * 1024 * 1024;
/**
 * How many new blobs one capture, or restored files one restore, flushes to
 * disk one by one. On macOS a flush is a full device flush (F_FULLFSYNC), about
 * 4 ms per small file, so flushing all 10,000 files of a first capture would
 * add some 40 s while the folder's History is held. Writes past this budget
 * are renamed into place unflushed; the manifest, which is the commit point,
 * is always flushed with its directory. The trade-off: after a power loss a
 * bulk capture's newest blobs may be cut short or lost. A blob of the wrong
 * size is rewritten by the next capture of the same content, a blob whose
 * bytes fail their hash is deleted at restore time so the next capture
 * rewrites it, and a restore never uses content that fails its hash. A bulk
 * restore's later files may likewise be cut short by a power loss; its
 * "Before restoring" restore point still holds what was there.
 */
const individuallyFlushedWritesPerOperation = 200;

/** The flushes one capture or restore may still spend; absent for a single write, which always flushes. */
interface FlushBudget { remaining: number }

function newFlushBudget(): FlushBudget {
  return { remaining: individuallyFlushedWritesPerOperation };
}

function spendFlush(budget: FlushBudget | undefined): boolean {
  if (!budget) return true;
  if (budget.remaining <= 0) return false;
  budget.remaining -= 1;
  return true;
}

/** Stores bytes by hash; the caller ensures the History metadata once. */
async function writeConnectedFolderBlob(root: string, bytes: Buffer, budget?: FlushBudget): Promise<StoredBlobRef> {
  const hashSha256 = sha256(bytes);
  const blobPath = connectedFolderBlobPath(root, hashSha256);
  if (!await storedBlobIntact(blobPath, bytes.byteLength)) {
    await mkdir(dirname(blobPath), { recursive: true });
    const stagingPath = `${blobPath}.tmp-${randomUUID().slice(0, 8)}`;
    try {
      await writeNewFile(stagingPath, bytes, spendFlush(budget));
      await rename(stagingPath, blobPath);
    } catch (error) {
      await rm(stagingPath, { force: true }).catch(() => undefined);
      if (!await storedBlobIntact(blobPath, bytes.byteLength)) throw error;
    }
  }
  return { hashSha256, sizeBytes: bytes.byteLength };
}

/**
 * A stored blob is trusted to hold its hash's content only when its size also
 * matches. A blob cut short by a crash or power loss fails that check, so the
 * next capture of the same content replaces it instead of every restore
 * point that names it staying unrestorable.
 */
async function storedBlobIntact(blobPath: string, sizeBytes: number): Promise<boolean> {
  const info = await stat(blobPath).catch(() => null);
  return Boolean(info?.isFile() && info.size === sizeBytes);
}

/** Writes a new file and, when asked, flushes it to disk before anyone can rename it into place. */
async function writeNewFile(path: string, bytes: Buffer | string, flush: boolean): Promise<void> {
  const handle = await open(path, "wx");
  try {
    await handle.writeFile(bytes);
    if (flush) await handle.sync();
  } finally {
    await handle.close();
  }
}

async function syncFile(path: string): Promise<void> {
  const handle = await open(path, "r+");
  try { await handle.sync(); } finally { await handle.close(); }
}

async function syncDirectoryBestEffort(path: string): Promise<void> {
  try {
    const directory = await open(path, "r");
    try { await directory.sync(); } finally { await directory.close(); }
  } catch {
    // Not every platform allows directory handles; the fsynced file and
    // atomic rename remain the commit.
  }
}

/**
 * Captures one Connected Folder file into the blob store without holding large files in
 * memory. The common case — content already stored — costs one streamed read.
 * A new blob is copied (a clone on APFS) into a private staging file and then
 * hashed again from that copy, so the stored bytes always match the recorded
 * hash even if the source file changes mid-capture.
 */
async function storeConnectedFolderBlobFromFile(root: string, absolutePath: string, sizeBytes: number, budget?: FlushBudget): Promise<StoredBlobRef> {
  if (sizeBytes < captureStreamHashBytes) {
    const handle = await open(absolutePath, "r");
    try { return await writeConnectedFolderBlob(root, await readExactBytes(handle, sizeBytes), budget); }
    finally { await handle.close(); }
  }
  const hashSha256 = await sha256File(absolutePath, sizeBytes);
  const blobPath = connectedFolderBlobPath(root, hashSha256);
  if (await storedBlobIntact(blobPath, sizeBytes)) return { hashSha256, sizeBytes };
  await mkdir(dirname(blobPath), { recursive: true });
  const stagingPath = `${blobPath}.tmp-${randomUUID().slice(0, 8)}`;
  try {
    await copyFile(absolutePath, stagingPath);
    if (spendFlush(budget)) await syncFile(stagingPath);
    const stagedInfo = await stat(stagingPath);
    if (stagedInfo.size !== sizeBytes) throw new Error("File changed during capture.");
    const stagedHash = await sha256File(stagingPath, sizeBytes);
    const finalPath = connectedFolderBlobPath(root, stagedHash);
    if (await storedBlobIntact(finalPath, stagedInfo.size)) {
      await rm(stagingPath, { force: true });
    } else {
      await mkdir(dirname(finalPath), { recursive: true });
      try {
        await rename(stagingPath, finalPath);
      } catch (error) {
        await rm(stagingPath, { force: true }).catch(() => undefined);
        if (!await storedBlobIntact(finalPath, stagedInfo.size)) throw error;
      }
    }
    return { hashSha256: stagedHash, sizeBytes: stagedInfo.size };
  } catch (error) {
    await rm(stagingPath, { force: true }).catch(() => undefined);
    throw error;
  }
}

function sha256File(path: string, size: number): Promise<string> {
  if (!size) return Promise.resolve(sha256(Buffer.alloc(0)));
  return new Promise((resolvePromise, reject) => {
    const hash = createHash("sha256");
    const stream = createReadStream(path, { end: size - 1 });
    stream.on("error", reject);
    stream.on("data", (chunk) => hash.update(chunk));
    stream.on("end", () => resolvePromise(hash.digest("hex")));
  });
}
async function readExactBytes(handle: FileHandle, size: number): Promise<Buffer> {
  const bytes = Buffer.allocUnsafe(size);
  let offset = 0;
  while (offset < size) {
    const { bytesRead } = await handle.read(bytes, offset, size - offset, offset);
    if (!bytesRead) throw new Error("The file changed while it was being read.");
    offset += bytesRead;
  }
  return bytes;
}

export async function readConnectedFolderBlob(connectedFolderRoot: string, hashSha256: string, expectedSize?: number): Promise<Buffer | null> {
  const normalized = normalizeHash(hashSha256);
  const blobPath = connectedFolderBlobPath(ensureHistoryRoot(connectedFolderRoot), normalized);
  const file = await open(blobPath, constants.O_RDONLY | constants.O_NONBLOCK | constants.O_NOFOLLOW).catch(() => null);
  if (!file) return null;
  try {
    const info = await file.stat();
    if (!info.isFile() || (expectedSize === undefined ? info.size > maxVersionedFileBytes() : info.size !== expectedSize)) return null;
    const bytes = await readExactBytes(file, info.size);
    if (sha256(bytes) === normalized) return bytes;
    await discardDamagedBlob(blobPath, info);
    return null;
  } catch { return null; } finally { await file.close(); }
}

/**
 * Deletes a blob whose bytes do not match its hash, so the next capture of the
 * same content writes it again instead of skipping an existing path of the
 * right size. Only the exact file that was read is deleted: if a capture has
 * already replaced it, the replacement stays.
 */
async function discardDamagedBlob(blobPath: string, read: Awaited<ReturnType<typeof stat>> | null): Promise<void> {
  const current = await stat(blobPath).catch(() => null);
  if (!read || !current || current.ino !== read.ino || current.dev !== read.dev
    || current.size !== read.size || current.mtimeMs !== read.mtimeMs) return;
  await rm(blobPath, { force: true }).catch(() => undefined);
}

async function createConnectedFolderCheckpointUnlocked(
  connectedFolderRoot: string,
  options: { label?: string; reason?: string; capture?: CaptureOptions } = {},
): Promise<ConnectedFolderCheckpoint> {
  const root = ensureHistoryRoot(connectedFolderRoot);
  const captured = await capturePaths(root, [""], await createFullHistoryCapturePolicy(root), options.capture);
  return persistCheckpoint(root, {
    reason: options.reason?.trim() || "manual",
    label: options.label,
    scope: "full",
    captureRoots: [],
    deleteOnRestore: [],
    movesOnRestore: [],
    ...captured,
  });
}

async function createConnectedFolderMutationCheckpointUnlocked(
  connectedFolderRoot: string,
  options: {
    paths?: string[];
    deleteOnRestore?: string[];
    movesOnRestore?: CheckpointMove[];
    label?: string;
    reason?: string;
    capture?: CaptureOptions;
  },
): Promise<ConnectedFolderCheckpoint> {
  const root = ensureHistoryRoot(connectedFolderRoot);
  // A capture root, a path to delete, or a move may name a symbolic link as the item itself (renaming,
  // moving, or deleting a link); capture records it as skipped, and a restore moves or removes the link.
  const captureRoots = collapsePaths((options.paths ?? []).map((path) => canonicalPath(root, path, true, true).path));
  const deleteOnRestore = collapsePaths((options.deleteOnRestore ?? []).map((path) => canonicalPath(root, path, true, true).path));
  const movesOnRestore = (options.movesOnRestore ?? []).map((move) => ({
    fromPath: canonicalPath(root, move.fromPath, true, true).path,
    toPath: canonicalPath(root, move.toPath, true, true).path,
  }));
  const captured = await capturePaths(root, captureRoots, createTargetedHistoryCapturePolicy(), options.capture);
  return persistCheckpoint(root, {
    reason: options.reason?.trim() || "mutation",
    label: options.label,
    scope: "targeted",
    captureRoots,
    deleteOnRestore,
    movesOnRestore,
    ...captured,
  });
}

export async function listConnectedFolderCheckpoints(connectedFolderRoot: string, limit = 50): Promise<ConnectedFolderCheckpoint[]> {
  const root = ensureHistoryRoot(connectedFolderRoot);
  return (await readCheckpointManifests(root)).slice(0, Math.min(Math.max(limit, 1), 1000));
}

/** A page of the full retained ledger; the cursor rejects a changed source. */
export async function listConnectedFolderCheckpointPage(connectedFolderRoot: string, options: HistoryPageOptions = {}): Promise<HistoryPageInfo & { checkpoints: ConnectedFolderCheckpoint[] }> {
  const root = ensureHistoryRoot(connectedFolderRoot);
  return withConnectedFolderHistoryOperation(root, async () => {
    const checkpoints = await readCheckpointManifests(root);
    const page = historyPage(root, "checkpoints", checkpoints, options);
    return { ...page.info, checkpoints: page.items };
  });
}

function historyPage<T>(root: string, selector: string, items: T[], options: HistoryPageOptions): { items: T[]; info: HistoryPageInfo } {
  const sourceHash = createHash("sha256");
  for (const item of items) sourceHash.update(JSON.stringify(item)).update("\n");
  const sourceVersion = sourceHash.digest("hex");
  const scope = createHash("sha256").update(JSON.stringify([root, selector])).digest("hex");
  const limit = options.limit ?? 50;
  if (!Number.isSafeInteger(limit) || limit < 1 || limit > 1000) throw retrievalError("History page limit must be between 1 and 1000.");
  const cursor = options.cursor ? decodeRetrievalCursor<{ scope: string; sourceVersion: string; offset: number }>(options.cursor) : undefined;
  if (cursor && (cursor.scope !== scope || cursor.sourceVersion !== sourceVersion)) throw retrievalError("History changed or this cursor belongs to another selection. Start the listing again.", 409);
  const offset = cursor?.offset ?? 0;
  const end = Math.min(items.length, offset + limit);
  return { items: items.slice(offset, end), info: { total: items.length, sourceVersion,
    nextCursor: end < items.length ? encodeRetrievalCursor({ scope, sourceVersion, offset: end }) : null } };
}

export async function getConnectedFolderCheckpoint(connectedFolderRoot: string, checkpointId: string): Promise<ConnectedFolderCheckpoint | null> {
  if (!checkpointIdPattern.test(checkpointId)) return null;
  const root = ensureHistoryRoot(connectedFolderRoot);
  return readCheckpointManifest(join(checkpointsDir(root), `${checkpointId}.json`));
}

async function discardConnectedFolderCheckpointUnlocked(connectedFolderRoot: string, checkpointId: string): Promise<void> {
  if (!checkpointIdPattern.test(checkpointId)) return;
  const root = ensureHistoryRoot(connectedFolderRoot);
  await rm(join(checkpointsDir(root), `${checkpointId}.json`), { force: true });
  const { checkpoints, damaged } = await readCheckpointLedger(root);
  await garbageCollectObjects(root, checkpoints, damaged);
}

async function restoreConnectedFolderCheckpointUnlocked(connectedFolderRoot: string, checkpointId: string): Promise<ConnectedFolderRestoreResult> {
  const root = ensureHistoryRoot(connectedFolderRoot);
  const checkpoint = await getConnectedFolderCheckpoint(root, checkpointId);
  if (!checkpoint) throw notFound("Restore point not found.");
  validateCheckpointPaths(root, checkpoint);
  const staged = await stageCheckpointContent(root, checkpoint);
  try {
    await preflightRestore(root, checkpoint);
    await assertRestoreOwnership(root, checkpoint);

    const safety = checkpoint.scope === "full"
      ? await createConnectedFolderCheckpoint(root, { reason: "pre_restore", label: `Before restoring ${checkpointId}`,
        capture: { useCache: false, readPlaceholder: restoreReadsPlaceholder(checkpoint) } })
      : await createTargetedRestoreSafety(root, checkpoint);
    assertRestoreCoverage(checkpoint, safety);
    await assertRestoreOwnership(root, checkpoint);

    const movedEntries: CheckpointMove[] = [];
    for (const move of checkpoint.movesOnRestore) {
      const from = canonicalPath(root, move.fromPath, false, true).absolutePath;
      const to = canonicalPath(root, move.toPath, true, true).absolutePath;
      await mkdir(dirname(to), { recursive: true });
      await rename(from, to);
      movedEntries.push(move);
    }

    const deletedFiles: string[] = [];
    for (const path of collapsePaths(checkpoint.deleteOnRestore)) {
      const target = canonicalPath(root, path, true, true).absolutePath;
      if (!entryExists(target)) continue;
      await rm(target, { recursive: true, force: true });
      deletedFiles.push(path);
    }

    for (const directory of checkpoint.directories) {
      await mkdir(canonicalPath(root, directory, true).absolutePath, { recursive: true });
    }

    const current = checkpoint.scope === "full"
      ? new Map(safety.files.map((file) => [file.path, file]))
      : new Map<string, CheckpointFileEntry>();
    const restoredFiles: string[] = [];
    const flushBudget = newFlushBudget();
    let unchangedFiles = 0;
    for (const file of checkpoint.files) {
      if (current.get(file.path)?.hashSha256 === file.hashSha256) {
        unchangedFiles += 1;
        continue;
      }
      const bytes = await readFile(staged.pathsByHash.get(file.hashSha256)!);
      await atomicRestoreFile(root, file.path, bytes, flushBudget);
      restoredFiles.push(file.path);
    }

    if (checkpoint.scope === "full") {
      const remove = fullRestoreRemoves(root, checkpoint);
      for (const file of safety.files) {
        if (!remove(file.path)) continue;
        const target = canonicalPath(root, file.path, false).absolutePath;
        await rm(target, { force: true });
        deletedFiles.push(file.path);
      }
    }

    return {
      restored: true,
      checkpointId,
      safetyCheckpointId: safety.checkpointId,
      restoredFiles: restoredFiles.sort(),
      deletedFiles: [...new Set(deletedFiles)].sort(),
      movedEntries,
      unchangedFiles,
      skippedLargeFiles: checkpoint.skippedLargeFiles,
    };
  } finally {
    await rm(staged.root, { recursive: true, force: true }).catch(() => undefined);
  }
}

export async function listFileVersions(connectedFolderRoot: string, relativePath: string, limit = 50): Promise<ConnectedFolderFileVersion[]> {
  return (await listFileVersionPage(connectedFolderRoot, relativePath, { limit: Math.min(Math.max(limit, 1), 200) })).versions;
}

export async function listFileVersionPage(connectedFolderRoot: string, relativePath: string, options: HistoryPageOptions = {}): Promise<HistoryPageInfo & { versions: ConnectedFolderFileVersion[] }> {
  const root = ensureHistoryRoot(connectedFolderRoot);
  const path = canonicalPath(root, relativePath, true).path;
  return withConnectedFolderHistoryOperation(root, async () => {
    await assertOutsideNestedFolders(root, path);
    const versions: ConnectedFolderFileVersion[] = [];
    const seen = new Set<string>();
    for (const checkpoint of await readCheckpointManifests(root)) {
      const file = checkpoint.files.find((entry) => entry.path === path);
      if (!file || seen.has(file.hashSha256) || !(await hasConnectedFolderBlob(root, file.hashSha256))) continue;
      seen.add(file.hashSha256);
      versions.push({ path, hashSha256: file.hashSha256, sizeBytes: file.sizeBytes, modifiedAt: file.modifiedAt,
        capturedAt: checkpoint.createdAt, checkpointId: checkpoint.checkpointId,
        ...(checkpoint.label ? { checkpointLabel: checkpoint.label } : {}), source: "checkpoint" });
    }
    const page = historyPage(root, `versions:${path}`, versions, options);
    return { ...page.info, versions: page.items };
  });
}

async function restoreFileVersionUnlocked(
  connectedFolderRoot: string,
  relativePath: string,
  hashSha256: string,
): Promise<{ restored: true; path: string; hashSha256: string; previousHashSha256: string | null; safetyCheckpointId: string }> {
  const root = ensureHistoryRoot(connectedFolderRoot);
  const { path, absolutePath } = canonicalPath(root, relativePath, true);
  await assertOutsideNestedFolders(root, path);
  const normalizedHash = normalizeHash(hashSha256);
  let recorded: CheckpointFileEntry | undefined;
  for (const checkpoint of await readCheckpointManifests(root)) {
    recorded = checkpoint.files.find(file => file.path === path && file.hashSha256 === normalizedHash);
    if (recorded) break;
  }
  if (!recorded) throw notFound("This version is unavailable for the selected file. Refresh Version History and choose a listed version.");
  const bytes = await readConnectedFolderBlob(root, normalizedHash, recorded.sizeBytes);
  if (!bytes) throw notFound("File version not found.");
  const currentInfo = await stat(absolutePath).catch((error: NodeJS.ErrnoException) => { if (error.code === "ENOENT") return null; throw error; });
  if (currentInfo && !currentInfo.isFile()) throw new Error("The selected path is currently a folder.");
  const safety = await createConnectedFolderMutationCheckpoint(root, {
    paths: currentInfo ? [path] : [],
    deleteOnRestore: currentInfo ? [] : [path],
    reason: "pre_file_restore",
    label: `Before restoring ${path}`,
    capture: { useCache: false, readPlaceholder: (item) => item === path },
  });
  assertRestoreCoverage({ ...safety, files: [{ path, hashSha256: normalizedHash, sizeBytes: bytes.length, modifiedAt: new Date().toISOString() }], deleteOnRestore: [] }, safety);
  await assertRestoreOwnership(root, safety);
  await atomicRestoreFile(root, path, bytes);
  return {
    restored: true,
    path,
    hashSha256: normalizedHash,
    previousHashSha256: safety.files.find((file) => file.path === path)?.hashSha256 ?? null,
    safetyCheckpointId: safety.checkpointId,
  };
}

async function capturePaths(root: string, requestedPaths: string[], policy: HistoryCapturePolicy, options: CaptureOptions = {}): Promise<{
  directories: string[];
  files: CheckpointFileEntry[];
  skippedFiles: CheckpointSkippedFile[];
}> {
  const directories = new Set<string>();
  const files = new Map<string, CheckpointFileEntry>();
  const skipped = new Map<string, CheckpointSkippedFile>();
  const startedAtNs = captureStartNs();
  const fullCapture = requestedPaths.includes("");
  const persistBlobs = options.persistBlobs ?? true;
  // Asked while the walk runs; an untrusted volume never reads or writes the cache.
  const cacheReady = options.useCache === false ? Promise.resolve(null) : trustedCaptureVolume(root)
    .then(async (volume) => volume ? { volume, entries: await readCaptureCache(root) } : null, () => null);
  const physicalRoot = await ordinaryDirectoryRoot(root);
  const nestedPaths = (await nestedRegisteredConnectedFolderPaths(root)).map(comparableRelative);
  type PendingFile = { path: string; sizeBytes: number; modifiedAt: string; identity: CaptureIdentity };
  const pendingFiles: PendingFile[] = [];
  const placeholderCandidates: PendingFile[] = [];
  const flushBudget = newFlushBudget();

  const visit = async (absolutePath: string): Promise<void> => {
    const path = toPosix(relative(root, absolutePath));
    const key = comparableRelative(path);
    if (path && nestedPaths.some((nested) => key === nested || key.startsWith(`${nested}/`))) {
      skipped.set(path, { path, sizeBytes: 0, reason: "excluded" });
      return;
    }
    const info: BigIntStats | null = await lstat(absolutePath, { bigint: true }).catch((error: NodeJS.ErrnoException) => {
      if (error.code !== "ENOENT") skipped.set(path, { path, sizeBytes: 0, reason: "unreadable" });
      return null;
    });
    if (!info) return;
    if (info.isSymbolicLink()) {
      if (path) skipped.set(path, { path, sizeBytes: 0, reason: "symbolic_link" });
      return;
    }
    if (info.isDirectory()) {
      if (path && await policy.excludeDirectory(path, absolutePath)) {
        skipped.set(path, { path, sizeBytes: 0, reason: "excluded" });
        return;
      }
      if (path) directories.add(path);
      await policy.enterDirectory(path, absolutePath);
      const entries = await readdir(absolutePath, { withFileTypes: true }).catch(() => {
        skipped.set(path, { path, sizeBytes: 0, reason: "unreadable" });
        return [];
      });
      for (const entry of entries.sort((left, right) => left.name.localeCompare(right.name))) {
        if (isOfficeLockFileName(entry.name)) {
          const lock = toPosix(relative(root, join(absolutePath, entry.name)));
          skipped.set(lock, { path: lock, sizeBytes: 0, reason: "excluded" });
          continue;
        }
        await visit(join(absolutePath, entry.name));
      }
      return;
    }
    if (!info.isFile() || !path) {
      if (path) skipped.set(path, { path, sizeBytes: 0, reason: "excluded" });
      return;
    }
    const sizeBytes = Number(info.size);
    if (policy.excludeFile(path)) {
      skipped.set(path, { path, sizeBytes, reason: "excluded" });
      return;
    }
    if (sizeBytes > maxVersionedFileBytes()) {
      skipped.set(path, { path, sizeBytes, reason: "too_large" });
      return;
    }
    const file = { path, sizeBytes, modifiedAt: info.mtime.toISOString(), identity: captureIdentity(info) };
    (isCloudPlaceholder(info) ? placeholderCandidates : pendingFiles).push(file);
  };

  if (fullCapture) await visit(root);
  else for (const path of collapsePaths(requestedPaths)) await visit(canonicalPath(root, path, true, true).absolutePath);

  // A non-empty file with no blocks on disk may be an online-only placeholder;
  // the dataless flag decides. Reading one would download it, so a placeholder
  // (or a file whose flag cannot be read) is recorded as not downloaded.
  if (placeholderCandidates.length) {
    const dataless = await (datalessPathsForTests ?? datalessPaths)(root, placeholderCandidates.map((file) => file.path));
    for (const file of placeholderCandidates) {
      if ((dataless === null || dataless.has(file.path)) && !options.readPlaceholder?.(file.path)) skipped.set(file.path, { path: file.path, sizeBytes: file.sizeBytes, reason: "not_downloaded" });
      else pendingFiles.push(file);
    }
  }

  // History is a recovery boundary, so a file's metadata stands for its
  // content only when it provably can: on a volume with kernel-kept change
  // times, the file's device, inode, size, modification and change times all
  // match the capture that hashed it, that capture recorded it well after its
  // last change, and the hashed content is still stored (history-capture-cache.ts).
  // Anything else is read and hashed again. The hashing runs a bounded number
  // of files at a time.
  const cacheState = await cacheReady;
  const cache = cacheState?.entries ?? null;
  const recorded = new Map<string, CaptureCacheEntry>();
  let cacheChanged = false;
  let next = 0;
  const worker = async (): Promise<void> => {
    while (next < pendingFiles.length) {
      const file = pendingFiles[next]!;
      next += 1;
      // Only a file on the root's own trusted volume, outside any sync folder beneath it.
      const trusted = captureTrustsFile(cacheState?.volume ?? null, file.path, file.identity);
      const cached = trusted ? cache?.get(file.path) : undefined;
      const known = reusableCapturedHash(cached, file.identity);
      if (cached && known && await storedBlobIntact(connectedFolderBlobPath(root, known), file.sizeBytes)) {
        files.set(file.path, { path: file.path, hashSha256: known, sizeBytes: file.sizeBytes, modifiedAt: file.modifiedAt });
        recorded.set(file.path, cached);
        continue;
      }
      try {
        captureHashObserverForTests?.(file.path);
        const named = resolveConnectedFolderPath(physicalRoot, file.path);
        const handle = await open(named, constants.O_RDONLY | constants.O_NONBLOCK | ordinaryPathOpenFlag);
        try {
          const info = await handle.stat({ bigint: true });
          if (!info.isFile() || !sameCaptureIdentity(captureIdentity(info), file.identity)) throw new Error("File changed during capture.");
          const source = pinnedFilePath(handle, info);
          const blob = persistBlobs ? await storeConnectedFolderBlobFromFile(root, source, file.sizeBytes, flushBudget)
            : { hashSha256: await sha256File(source, file.sizeBytes), sizeBytes: file.sizeBytes };
          const after = await lstat(resolveConnectedFolderPath(physicalRoot, file.path), { bigint: true });
          if (!sameCaptureIdentity(captureIdentity(after), file.identity) || blob.sizeBytes !== file.sizeBytes) throw new Error("File changed during capture.");
          files.set(file.path, { path: file.path, hashSha256: blob.hashSha256, sizeBytes: blob.sizeBytes, modifiedAt: file.modifiedAt });
          if (!cache || !trusted) continue;
          recorded.set(file.path, { ...file.identity, hashSha256: blob.hashSha256, capturedAtNs: startedAtNs });
        } finally { await handle.close(); }
        cacheChanged = true;
      } catch {
        skipped.set(file.path, { path: file.path, sizeBytes: file.sizeBytes, reason: "unreadable" });
        cacheChanged = true;
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(captureHashConcurrency, pendingFiles.length) }, () => worker()));
  // Once per capture that stored content, not once per file.
  if (persistBlobs && files.size) await ensureHistoryMeta(root);
  if (cache) {
    // A full capture keeps only what it saw; a targeted one replaces what it was asked about.
    const roots = fullCapture ? [] : collapsePaths(requestedPaths);
    const kept = fullCapture ? new Map<string, CaptureCacheEntry>() : new Map([...cache].filter(([path]) =>
      !roots.some((item) => path === item || path.startsWith(`${item}/`))));
    for (const [path, entry] of recorded) kept.set(path, entry);
    if (cacheChanged || kept.size !== cache.size) await writeCaptureCache(root, kept);
  }

  return {
    directories: [...directories].sort((left, right) => left.localeCompare(right)),
    files: [...files.values()].sort((left, right) => left.path.localeCompare(right.path)),
    skippedFiles: [...skipped.values()].sort((left, right) => left.path.localeCompare(right.path)),
  };
}

async function persistCheckpoint(root: string, input: {
  reason: string;
  label?: string;
  scope: "full" | "targeted";
  captureRoots: string[];
  deleteOnRestore: string[];
  movesOnRestore: CheckpointMove[];
  directories: string[];
  files: CheckpointFileEntry[];
  skippedFiles: CheckpointSkippedFile[];
}): Promise<ConnectedFolderCheckpoint> {
  const material = {
    scope: input.scope,
    captureRoots: input.captureRoots,
    deleteOnRestore: input.deleteOnRestore,
    movesOnRestore: input.movesOnRestore,
    directories: input.directories,
    files: input.files.map(({ path, hashSha256 }) => ({ path, hashSha256 })),
    skippedFiles: input.skippedFiles,
  };
  const manifestHash = sha256(Buffer.from(stableJson(material), "utf8"));
  const latest = input.scope === "full" ? await readLatestCheckpoint(root) : null;
  if (input.scope === "full" && latest?.scope === "full" && latest.manifestHash === manifestHash) return latest;

  const createdAt = new Date().toISOString();
  const checkpoint: ConnectedFolderCheckpoint = {
    schemaVersion: "0.2.0",
    checkpointId: `cp-${createdAt.replace(/[-:.TZ]/g, "").slice(0, 14)}-${randomUUID().slice(0, 8)}`,
    createdAt,
    ...(input.label?.trim() ? { label: input.label.trim().slice(0, 160) } : {}),
    reason: input.reason,
    scope: input.scope,
    manifestHash,
    fileCount: input.files.length,
    totalBytes: input.files.reduce((sum, file) => sum + file.sizeBytes, 0),
    skippedLargeFiles: input.skippedFiles.filter((file) => file.reason === "too_large").map((file) => file.path),
    skippedFiles: input.skippedFiles,
    captureRoots: input.captureRoots,
    deleteOnRestore: input.deleteOnRestore,
    movesOnRestore: input.movesOnRestore,
    directories: input.directories,
    files: input.files,
  };
  await atomicJsonWrite(join(checkpointsDir(root), `${checkpoint.checkpointId}.json`), checkpoint);
  await ensureHistoryMeta(root);
  await pruneHistory(root);
  return checkpoint;
}

function assertRestoreCoverage(checkpoint: ConnectedFolderCheckpoint, safety: ConnectedFolderCheckpoint): void {
  const writes = checkpoint.files.map((file) => comparableRelative(file.path));
  const deletes = checkpoint.deleteOnRestore.map(comparableRelative);
  const uncovered = safety.skippedFiles.filter((skip) => {
    const key = comparableRelative(skip.path);
    return !key || writes.some((path) => path === key || path.startsWith(`${key}/`))
      || deletes.some((path) => key === path || key.startsWith(`${path}/`) || path.startsWith(`${key}/`));
  });
  if (uncovered.length) {
    throw new Error(`Restore refused: current content cannot be recovered: ${uncovered.slice(0, 5).map((file) => `${file.path} (${file.reason})`).join(", ")}. No files were changed.`);
  }
}

async function assertRestoreOwnership(root: string, checkpoint: ConnectedFolderCheckpoint): Promise<void> {
  const nested = (await nestedRegisteredConnectedFolderPaths(root)).map(comparableRelative);
  const paths = [...checkpoint.files.map((file) => file.path), ...checkpoint.directories,
    ...checkpoint.deleteOnRestore, ...checkpoint.movesOnRestore.flatMap((move) => [move.fromPath, move.toPath])];
  for (const path of paths) {
    const key = comparableRelative(path);
    if (nested.some((child) => key === child || key.startsWith(`${child}/`)
      || checkpoint.deleteOnRestore.includes(path) && child.startsWith(`${key}/`)
      || checkpoint.movesOnRestore.some((move) => move.fromPath === path || move.toPath === path) && child.startsWith(`${key}/`))) {
      throw new Error(`Restore refused: ${path} belongs to or contains another registered Connected Folder. No files were changed.`);
    }
  }
}

async function atomicRestoreFile(root: string, path: string, bytes: Buffer, budget?: FlushBudget): Promise<void> {
  const target = canonicalPath(root, path, true);
  await withOrdinaryDirectory(await ordinaryDirectoryRoot(root), target.path.split("/").slice(0, -1), async (directory, checkLocation) => {
    const temporary = join(directory, `.amplefile-restore-${randomUUID()}`);
    try {
      await writeNewFile(temporary, bytes, spendFlush(budget));
      await checkLocation();
      await rename(temporary, join(directory, basename(target.path)));
    } finally { await rm(temporary, { force: true }); }
  });
}

/** The live files a full restore removes. An alternate spelling can still name a restored file. */
function fullRestoreRemoves(root: string, checkpoint: ConnectedFolderCheckpoint): (path: string) => boolean {
  const files = new Set(checkpoint.files.map(file => file.path));
  const spellings = new Map<string, string[]>();
  for (const path of files) {
    const key = comparableRelative(path);
    const group = spellings.get(key);
    if (group) group.push(path);
    else spellings.set(key, [path]);
  }
  const skipped = checkpoint.skippedFiles.map(file => comparableRelative(file.path));
  return (path) => {
    const key = comparableRelative(path);
    if (files.has(path) || skipped.some(item => !item || key === item || key.startsWith(`${item}/`))) return false;
    const aliases = spellings.get(key);
    if (!aliases) return true;
    const current = lstatSync(join(root, path), { bigint: true, throwIfNoEntry: false });
    return !current || !aliases.some(alias => {
      const target = lstatSync(join(root, alias), { bigint: true, throwIfNoEntry: false });
      return target?.dev === current.dev && target.ino === current.ino;
    });
  };
}

/**
 * The online-only files a restore must read before it changes them: every
 * file it writes, and every file it removes — for a full restore, anything
 * the restore point did not hold and did not skip; for a targeted one,
 * anything under a path it deletes. Files under a path the restore point
 * skipped are left as they are, so they are never read.
 */
function restoreReadsPlaceholder(checkpoint: ConnectedFolderCheckpoint): (path: string) => boolean {
  const under = (path: string, roots: string[]) => roots.some((item) => path === item || path.startsWith(`${item}/`));
  if (checkpoint.scope === "full") {
    const kept = checkpoint.skippedFiles.map((file) => file.path);
    return (path) => !under(path, kept);
  }
  const writes = new Set(checkpoint.files.map((file) => file.path));
  return (path) => writes.has(path) || under(path, checkpoint.deleteOnRestore);
}

async function createTargetedRestoreSafety(root: string, checkpoint: ConnectedFolderCheckpoint): Promise<ConnectedFolderCheckpoint> {
  const affectedRoots = collapsePaths([...checkpoint.captureRoots, ...checkpoint.deleteOnRestore]);
  const existing: string[] = [];
  const deleteOnRestore: string[] = [];
  for (const path of affectedRoots) {
    if (entryExists(canonicalPath(root, path, true, true).absolutePath)) existing.push(path);
    else deleteOnRestore.push(path);
  }
  return createConnectedFolderMutationCheckpoint(root, {
    paths: existing,
    deleteOnRestore,
    movesOnRestore: checkpoint.movesOnRestore.map((move) => ({ fromPath: move.toPath, toPath: move.fromPath })),
    reason: "pre_restore",
    label: `Before restoring ${checkpoint.checkpointId}`,
    capture: { useCache: false, readPlaceholder: restoreReadsPlaceholder(checkpoint) },
  });
}

async function preflightRestore(root: string, checkpoint: ConnectedFolderCheckpoint): Promise<void> {
  for (const move of checkpoint.movesOnRestore) {
    const from = canonicalPath(root, move.fromPath, false, true).absolutePath;
    const to = canonicalPath(root, move.toPath, true, true).absolutePath;
    if (!entryExists(from)) throw new Error(`Cannot undo move because ${move.fromPath} no longer exists.`);
    if (entryExists(to)) throw new Error(`Cannot undo move because ${move.toPath} already exists.`);
  }
  const deletedRoots = collapsePaths(checkpoint.deleteOnRestore);
  for (const file of checkpoint.files) {
    const target = canonicalPath(root, file.path, true).absolutePath;
    const info = await stat(target).catch(() => null);
    const isDeletedFirst = deletedRoots.some((path) => file.path === path || file.path.startsWith(`${path}/`));
    if (info?.isDirectory() && !isDeletedFirst) throw new Error(`Cannot restore file over folder: ${file.path}`);
  }
}

function validateCheckpointPaths(root: string, checkpoint: ConnectedFolderCheckpoint): void {
  for (const directory of checkpoint.directories) canonicalPath(root, directory, true);
  for (const file of checkpoint.files) canonicalPath(root, file.path, true);
  for (const path of checkpoint.captureRoots) canonicalPath(root, path, true, true);
  for (const path of checkpoint.deleteOnRestore) canonicalPath(root, path, true, true);
  for (const move of checkpoint.movesOnRestore) {
    canonicalPath(root, move.fromPath, true, true);
    canonicalPath(root, move.toPath, true, true);
  }
}

/**
 * The newest checkpoint without parsing the whole ledger. A checkpoint id
 * starts with its creation time to the second, so only the newest second's
 * manifests (and any id without that stamp) need reading; an older second is
 * read only when every newer manifest is damaged.
 */
async function readLatestCheckpoint(root: string): Promise<ConnectedFolderCheckpoint | null> {
  const names = (await readdir(checkpointsDir(root)).catch(() => [] as string[])).filter((name) => name.endsWith(".json"));
  const bySecond = new Map<string, string[]>();
  const unstamped: string[] = [];
  for (const name of names) {
    const stamp = /^cp-(\d{14})-/.exec(name)?.[1];
    if (stamp) bySecond.set(stamp, [...(bySecond.get(stamp) ?? []), name]);
    else unstamped.push(name);
  }
  const read = async (group: string[]): Promise<ConnectedFolderCheckpoint[]> =>
    (await Promise.all(group.map((name) => readCheckpointManifest(join(checkpointsDir(root), name)))))
      .filter((checkpoint): checkpoint is ConnectedFolderCheckpoint => checkpoint !== null);
  const unstampedCheckpoints = await read(unstamped);
  for (const stamp of [...bySecond.keys()].sort().reverse()) {
    const group = await read(bySecond.get(stamp)!);
    if (group.length) return sortCheckpoints([...group, ...unstampedCheckpoints])[0]!;
  }
  return sortCheckpoints(unstampedCheckpoints)[0] ?? null;
}

/** Reads the ledger only once it holds more manifests than History keeps. */
async function pruneHistory(root: string): Promise<void> {
  const names = await readdir(checkpointsDir(root)).catch(() => [] as string[]);
  if (names.filter((name) => name.endsWith(".json")).length <= maxRetainedCheckpoints()) return;
  const { checkpoints, damaged } = await readCheckpointLedger(root);
  // A damaged manifest takes a place in the retention window by the time in
  // its id (or its file's time), so its content is kept while it would have
  // been and is let go when it would have aged out.
  const ledger = [
    ...checkpoints.map((checkpoint) => ({ createdAt: checkpoint.createdAt, name: `${checkpoint.checkpointId}.json`, checkpoint, damaged: null })),
    ...damaged.map((manifest) => ({ createdAt: manifest.createdAt, name: manifest.name, checkpoint: null, damaged: manifest })),
  ].sort((left, right) => right.createdAt.localeCompare(left.createdAt) || right.name.localeCompare(left.name));
  const retained = ledger.slice(0, maxRetainedCheckpoints());
  const removed = ledger.slice(retained.length);
  if (!removed.length) return;
  for (const entry of removed) {
    await rm(join(checkpointsDir(root), entry.name), { force: true, recursive: entry.damaged !== null }).catch(() => undefined);
  }
  await garbageCollectObjects(root,
    retained.flatMap((entry) => entry.checkpoint ? [entry.checkpoint] : []),
    retained.flatMap((entry) => entry.damaged ? [entry.damaged] : []));
}

/**
 * Deletes blobs no retained checkpoint names. A manifest that failed to parse
 * still protects every hash its text names, and one that could not be read at
 * all stops collection, so content is never deleted on the strength of a
 * manifest AmpleFile merely could not understand.
 */
async function garbageCollectObjects(root: string, retained: ConnectedFolderCheckpoint[], damaged: DamagedCheckpointManifest[]): Promise<void> {
  if (damaged.some((manifest) => manifest.text === null)) return;
  const referenced = new Set(retained.flatMap((checkpoint) => checkpoint.files.map((file) => file.hashSha256)));
  for (const manifest of damaged) {
    for (const hash of manifest.text!.toLowerCase().match(/[a-f0-9]{64}/g) ?? []) referenced.add(hash);
  }
  const objectsRoot = join(connectedFolderHistoryRoot(root), "objects");
  for (const prefix of await readdir(objectsRoot, { withFileTypes: true }).catch(() => [])) {
    if (!prefix.isDirectory()) continue;
    const directory = join(objectsRoot, prefix.name);
    for (const object of await readdir(directory, { withFileTypes: true }).catch(() => [])) {
      if (!object.isFile()) continue;
      const hash = `${prefix.name}${object.name}`;
      if (!referenced.has(hash)) await rm(join(directory, object.name), { force: true });
    }
    if (!(await readdir(directory).catch(() => [])).length) await rm(directory, { recursive: true, force: true });
  }
}

async function stageCheckpointContent(
  root: string,
  checkpoint: ConnectedFolderCheckpoint,
): Promise<{ root: string; pathsByHash: Map<string, string> }> {
  const stagingRoot = join(connectedFolderHistoryRoot(root), "restore-staging", randomUUID());
  const pathsByHash = new Map<string, string>();
  const missing: string[] = [];
  await mkdir(stagingRoot, { recursive: true });
  try {
    for (const file of checkpoint.files) {
      if (pathsByHash.has(file.hashSha256)) continue;
      const bytes = await readConnectedFolderBlob(root, file.hashSha256, file.sizeBytes);
      if (!bytes) {
        missing.push(file.path);
        continue;
      }
      const path = join(stagingRoot, normalizeHash(file.hashSha256));
      await writeFile(path, bytes);
      pathsByHash.set(file.hashSha256, path);
    }
    if (missing.length) {
      throw new Error(`Restore point is missing saved content for ${missing.sort().join(", ")}. No files were changed.`);
    }
    return { root: stagingRoot, pathsByHash };
  } catch (error) {
    await rm(stagingRoot, { recursive: true, force: true }).catch(() => undefined);
    throw error;
  }
}

/**
 * A manifest that exists but cannot be read as a current checkpoint: cut short
 * by a crash, written by a newer AmpleFile, or unreadable. `text` is null when
 * the file could not be read at all.
 */
interface DamagedCheckpointManifest {
  name: string;
  text: string | null;
  /** From the time stamped in its id, else the file's modification time. */
  createdAt: string;
}

const reportedDamagedManifests = new Set<string>();

/** Says once per manifest and run that History is setting a manifest aside, so the
 * condition reaches the app's log instead of passing silently. */
function reportDamagedManifest(root: string, manifest: DamagedCheckpointManifest): void {
  const key = `${root}\u0000${manifest.name}`;
  if (reportedDamagedManifests.has(key)) return;
  reportedDamagedManifests.add(key);
  console.warn(manifest.text === null
    ? `History for ${root} could not read restore point ${manifest.name}; unused saved content is not cleaned up until retention drops it.`
    : `History for ${root} could not use restore point ${manifest.name}; the content it names is kept until retention drops it.`);
}

function damagedManifestTime(name: string, modifiedAt: Date | null): string {
  const stamp = /^cp-(\d{4})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})-/.exec(name);
  if (stamp) {
    const iso = `${stamp[1]}-${stamp[2]}-${stamp[3]}T${stamp[4]}:${stamp[5]}:${stamp[6]}.000Z`;
    if (Number.isFinite(Date.parse(iso))) return iso;
  }
  return (modifiedAt ?? new Date(0)).toISOString();
}

async function readCheckpointLedger(root: string): Promise<{ checkpoints: ConnectedFolderCheckpoint[]; damaged: DamagedCheckpointManifest[] }> {
  const entries = await readdir(checkpointsDir(root)).catch(() => [] as string[]);
  const checkpoints: ConnectedFolderCheckpoint[] = [];
  const damaged: DamagedCheckpointManifest[] = [];
  for (const name of entries) {
    if (!name.endsWith(".json")) continue;
    const read = await readCheckpointManifestFile(join(checkpointsDir(root), name));
    if (read.checkpoint) checkpoints.push(read.checkpoint);
    else if (read.exists) {
      const modifiedAt = (await lstat(join(checkpointsDir(root), name)).catch(() => null))?.mtime ?? null;
      const manifest = { name, text: read.text, createdAt: damagedManifestTime(name, modifiedAt) };
      damaged.push(manifest);
      reportDamagedManifest(root, manifest);
    }
  }
  return { checkpoints: sortCheckpoints(checkpoints), damaged };
}

function sortCheckpoints(checkpoints: ConnectedFolderCheckpoint[]): ConnectedFolderCheckpoint[] {
  return checkpoints.sort((left, right) => right.createdAt.localeCompare(left.createdAt) || right.checkpointId.localeCompare(left.checkpointId));
}

async function readCheckpointManifests(root: string): Promise<ConnectedFolderCheckpoint[]> {
  return (await readCheckpointLedger(root)).checkpoints;
}

async function readCheckpointManifest(path: string): Promise<ConnectedFolderCheckpoint | null> {
  return (await readCheckpointManifestFile(path)).checkpoint;
}

async function readCheckpointManifestFile(path: string): Promise<
  { checkpoint: ConnectedFolderCheckpoint; exists: true; text: string }
  | { checkpoint: null; exists: boolean; text: string | null }
> {
  let text: string;
  try {
    text = await readFile(path, "utf8");
  } catch (error) {
    return { checkpoint: null, exists: (error as NodeJS.ErrnoException)?.code !== "ENOENT", text: null };
  }
  try {
    const value = JSON.parse(text) as Partial<ConnectedFolderCheckpoint>;
    if (value.schemaVersion !== "0.2.0" || !checkpointIdPattern.test(value.checkpointId ?? "") || !Array.isArray(value.files)) {
      return { checkpoint: null, exists: true, text };
    }
    return { checkpoint: { ...value, directories: Array.isArray(value.directories) ? value.directories : [] } as ConnectedFolderCheckpoint, exists: true, text };
  } catch {
    return { checkpoint: null, exists: true, text };
  }
}

async function hasConnectedFolderBlob(root: string, hashSha256: string): Promise<boolean> {
  try {
    return existsSync(connectedFolderBlobPath(root, hashSha256));
  } catch {
    return false;
  }
}

/**
 * A History path inside the Connected Folder. `finalLink` lets the item itself
 * be a symbolic link (a capture root, a path removed or moved on restore), never
 * a folder a link leads into; recorded files and folders stay real items.
 */
function canonicalPath(root: string, value: string, allowMissing: boolean, finalLink = false): { path: string; absolutePath: string } {
  const absolutePath = resolveConnectedFolderPath(root, toPosix(value).replace(/^\/+/, "") || ".", { finalLink });
  const path = toPosix(relative(root, absolutePath));
  if (!path || path === ".") throw new Error("The Connected Folder root cannot be used as a history item.");
  if (!allowMissing && !entryExists(absolutePath)) throw notFound(`Connected Folder item not found: ${path}`);
  return { path, absolutePath };
}

/** Whether anything is at a path, a broken symbolic link included (`existsSync` follows the link). */
function entryExists(path: string): boolean {
  return Boolean(lstatSync(path, { throwIfNoEntry: false }));
}

function collapsePaths(paths: string[]): string[] {
  const sorted = [...new Set(paths.filter(Boolean))].sort((left, right) => left.split("/").length - right.split("/").length || left.localeCompare(right));
  return sorted.filter((path, index) => !sorted.slice(0, index).some((parent) => path === parent || path.startsWith(`${parent}/`)));
}

function ensureHistoryRoot(connectedFolderRoot: string): string {
  const root = ensureSafeConnectedFolderRoot(connectedFolderRoot);
  assertConnectedFolderDoesNotContainState(root);
  return root;
}

function connectedFolderBlobPath(root: string, hashSha256: string): string {
  const normalized = normalizeHash(hashSha256);
  return join(connectedFolderHistoryRoot(root), "objects", normalized.slice(0, 2), normalized.slice(2));
}

function checkpointsDir(root: string): string {
  return join(connectedFolderHistoryRoot(root), "checkpoints");
}

async function ensureHistoryMeta(root: string): Promise<void> {
  const path = join(connectedFolderHistoryRoot(root), "meta.json");
  if (existsSync(path)) return;
  await atomicJsonWrite(path, { schemaVersion: "0.2.0", connectedFolderRoot: resolve(root), createdAt: new Date().toISOString() });
}

async function atomicJsonWrite(path: string, value: unknown): Promise<void> {
  await mkdir(dirname(path), { recursive: true });
  const temporary = `${path}.${process.pid}.${randomUUID().slice(0, 8)}.tmp`;
  try {
    await writeNewFile(temporary, `${JSON.stringify(value, null, 2)}\n`, true);
    await rename(temporary, path);
  } catch (error) {
    await rm(temporary, { force: true }).catch(() => undefined);
    throw error;
  }
  await syncDirectoryBestEffort(dirname(path));
}

function maxVersionedFileBytes(): number {
  const configured = Number(process.env.AMPLEFILE_HISTORY_MAX_FILE_BYTES);
  return Number.isFinite(configured) && configured >= 1 ? Math.floor(configured) : 100 * 1024 * 1024;
}

function maxRetainedCheckpoints(): number {
  const configured = Number(process.env.AMPLEFILE_HISTORY_MAX_CHECKPOINTS);
  return Number.isFinite(configured) && configured >= 2 ? Math.min(Math.floor(configured), 500) : 100;
}

function normalizeHash(value: string): string {
  const normalized = value.toLowerCase();
  if (!/^[a-f0-9]{64}$/.test(normalized)) throw new Error("Invalid history object hash.");
  return normalized;
}

function sha256(bytes: Buffer): string {
  return createHash("sha256").update(bytes).digest("hex");
}

function stableJson(value: unknown): string {
  return JSON.stringify(value);
}

function toPosix(path: string): string {
  return path.split(sep).join("/");
}

function notFound(message: string): Error {
  return Object.assign(new Error(message), { statusCode: 404 });
}

export async function createConnectedFolderCheckpoint(...args: Parameters<typeof createConnectedFolderCheckpointUnlocked>): Promise<Awaited<ReturnType<typeof createConnectedFolderCheckpointUnlocked>>> {
  return withConnectedFolderHistoryOperation(args[0], () => createConnectedFolderCheckpointUnlocked(...args));
}

export async function createConnectedFolderMutationCheckpoint(...args: Parameters<typeof createConnectedFolderMutationCheckpointUnlocked>): Promise<Awaited<ReturnType<typeof createConnectedFolderMutationCheckpointUnlocked>>> {
  return withConnectedFolderHistoryOperation(args[0], () => createConnectedFolderMutationCheckpointUnlocked(...args));
}

export async function discardConnectedFolderCheckpoint(...args: Parameters<typeof discardConnectedFolderCheckpointUnlocked>): Promise<Awaited<ReturnType<typeof discardConnectedFolderCheckpointUnlocked>>> {
  return withConnectedFolderHistoryOperation(args[0], () => discardConnectedFolderCheckpointUnlocked(...args));
}

export async function restoreConnectedFolderCheckpoint(...args: Parameters<typeof restoreConnectedFolderCheckpointUnlocked>): Promise<Awaited<ReturnType<typeof restoreConnectedFolderCheckpointUnlocked>>> {
  return withConnectedFolderHistoryOperation(args[0], () => restoreConnectedFolderCheckpointUnlocked(...args));
}

export async function restoreFileVersion(...args: Parameters<typeof restoreFileVersionUnlocked>): Promise<Awaited<ReturnType<typeof restoreFileVersionUnlocked>>> {
  return withConnectedFolderHistoryOperation(args[0], () => restoreFileVersionUnlocked(...args));
}

/**
 * What one Worker turn changed: its "Before turn" restore point compared
 * with its "After turn" one, never with the folder now, so what anyone did
 * after the turn is not counted. A file is moved when its contents left one
 * path and arrived at exactly one other; paths either point skipped (too
 * large, a link, unreadable) are left out, since neither point holds them.
 *
 * A file that was online-only when the turn began (skipped as not
 * downloaded) is the exception: if the turn changed it (a new size or
 * modification time, {@link changedSinceOnlineOnly}) or removed it, it is
 * listed as changed or removed, and named in `noEarlierVersion`, since
 * History never held what it was before. One the turn only read, and so
 * downloaded, is not listed.
 */
export interface ConnectedFolderTurnChanges {
  added: string[];
  changed: string[];
  removed: string[];
  moved: CheckpointMove[];
  /** Paths listed above that History holds no earlier version of; Undo leaves them as they are. */
  noEarlierVersion: string[];
}

export async function compareConnectedFolderTurnCheckpoints(connectedFolderRoot: string, beforeCheckpointId: string, afterCheckpointId: string): Promise<ConnectedFolderTurnChanges> {
  const root = ensureHistoryRoot(connectedFolderRoot);
  const { before, after } = await turnCheckpointPair(root, beforeCheckpointId, afterCheckpointId);
  return diffTurnCheckpoints(before, after);
}

async function turnCheckpointPair(root: string, beforeCheckpointId: string, afterCheckpointId: string): Promise<{ before: ConnectedFolderCheckpoint; after: ConnectedFolderCheckpoint }> {
  const [before, after] = await Promise.all([getConnectedFolderCheckpoint(root, beforeCheckpointId), getConnectedFolderCheckpoint(root, afterCheckpointId)]);
  if (!before || !after) throw notFound("Restore point not found.");
  if (before.scope !== "full" || after.scope !== "full") throw new Error("A turn's changes compare two full restore points.");
  validateCheckpointPaths(root, before);
  validateCheckpointPaths(root, after);
  return { before, after };
}

/**
 * Whether a file that was online-only when a turn began (recorded as skipped,
 * not downloaded, at `onlineOnlySize`) was changed by the turn rather than
 * merely downloaded. Downloading keeps a sync service's item at its size and
 * modification time; an edit sets a new modification time. So it counts as
 * changed when its size differs, or its modification time is at or after the
 * turn's "Before turn" point. A tool that puts both back cannot be told apart.
 */
export function changedSinceOnlineOnly(before: Pick<ConnectedFolderCheckpoint, "createdAt">, onlineOnlySize: number, file: Pick<CheckpointFileEntry, "sizeBytes" | "modifiedAt">): boolean {
  if (file.sizeBytes !== onlineOnlySize) return true;
  const modified = Date.parse(file.modifiedAt);
  const began = Date.parse(before.createdAt);
  return !Number.isFinite(modified) || !Number.isFinite(began) || modified >= began;
}

function diffTurnCheckpoints(before: ConnectedFolderCheckpoint, after: ConnectedFolderCheckpoint): ConnectedFolderTurnChanges {
  // Online-only when the turn began: counted, but with no earlier version.
  const offline = new Map(before.skippedFiles.filter((file) => file.reason === "not_downloaded").map((file) => [file.path, file.sizeBytes]));
  const skipped = [...before.skippedFiles.filter((file) => !offline.has(file.path)), ...after.skippedFiles].map((file) => file.path);
  const counted = (path: string) => !skipped.some((item) => path === item || path.startsWith(`${item}/`));
  const prior = new Map(before.files.filter((file) => counted(file.path)).map((file) => [file.path, file.hashSha256]));
  const later = new Map(after.files.filter((file) => counted(file.path)).map((file) => [file.path, file.hashSha256]));
  let added = [...later.keys()].filter((path) => !prior.has(path) && !offline.has(path));
  let removed = [...prior.keys()].filter((path) => !later.has(path));
  const changed = [...later.keys()].filter((path) => prior.has(path) && prior.get(path) !== later.get(path));
  // Read (and so downloaded) is not changed: only a new size or modification time counts.
  const afterFiles = new Map(after.files.map((file) => [file.path, file]));
  const offlineChanged = [...later.keys()].filter((path) => offline.has(path) && changedSinceOnlineOnly(before, offline.get(path)!, afterFiles.get(path)!));
  const offlineRemoved = [...offline.keys()].filter((path) => counted(path) && !later.has(path));
  const byHash = (paths: string[], hashes: Map<string, string>) => {
    const found = new Map<string, string[]>();
    for (const path of paths) found.set(hashes.get(path)!, [...(found.get(hashes.get(path)!) ?? []), path]);
    return found;
  };
  const left = byHash(removed, prior);
  const arrived = byHash(added, later);
  const moved: CheckpointMove[] = [];
  for (const [hash, from] of left) {
    const to = arrived.get(hash);
    if (from.length === 1 && to?.length === 1) moved.push({ fromPath: from[0]!, toPath: to[0]! });
  }
  added = added.filter((path) => !moved.some((move) => move.toPath === path));
  removed = removed.filter((path) => !moved.some((move) => move.fromPath === path));
  // An online-only file the turn took away may have arrived as an added file of
  // its size; since History cannot tell, such an addition is not undone either.
  const goneSizes = new Set(offlineRemoved.map((path) => offline.get(path)));
  const afterSizes = new Map(after.files.map((file) => [file.path, file.sizeBytes]));
  const maybeArrived = added.filter((path) => goneSizes.has(afterSizes.get(path)));
  const sorted = (paths: string[]) => paths.sort((a, b) => a.localeCompare(b));
  return {
    added: sorted(added), changed: sorted([...changed, ...offlineChanged]), removed: sorted([...removed, ...offlineRemoved]),
    moved: moved.sort((a, b) => a.toPath.localeCompare(b.toPath)),
    noEarlierVersion: sorted([...offlineChanged, ...offlineRemoved, ...maybeArrived]),
  };
}

export interface ConnectedFolderTurnUndoResult {
  /** The restore point taken first; restoring it puts the turn's changes back (redo). */
  safetyCheckpointId: string;
  /** Paths put back as they were before the turn. */
  undone: string[];
  /** Paths left as they are because they changed again after the turn. */
  kept: string[];
  /** Paths left as they are because History holds no earlier version: they were online-only when the turn began. */
  noEarlierVersion: string[];
}

/**
 * Undoes one Worker turn and nothing else: each path the turn changed goes
 * back to what its "Before turn" point holds, but only while it is still
 * what the turn left (a file the person edited, moved, or made again since
 * is kept and named). A path History holds no earlier version of (online-only
 * when the turn began) is left as it is and named too. Folders the turn made
 * are removed when empty. A targeted restore point is taken first, so the
 * undo can itself be undone.
 */
export async function undoConnectedFolderTurnChanges(connectedFolderRoot: string, beforeCheckpointId: string, afterCheckpointId: string): Promise<ConnectedFolderTurnUndoResult> {
  return withConnectedFolderHistoryOperation(connectedFolderRoot, async () => {
    const root = ensureHistoryRoot(connectedFolderRoot);
    const { before, after } = await turnCheckpointPair(root, beforeCheckpointId, afterCheckpointId);
    const changes = diffTurnCheckpoints(before, after);
    const leftByTurn = new Map(after.files.map((file) => [file.path, file.hashSha256]));
    const heldBefore = new Map(before.files.map((file) => [file.path, file]));
    const noEarlierVersion = new Set(changes.noEarlierVersion);
    // What the turn left at a path (null: it left nothing there), and what to put back (null: nothing).
    const steps = ([
      ...changes.added.map((path) => ({ path, left: leftByTurn.get(path)!, back: null })),
      ...changes.changed.map((path) => ({ path, left: leftByTurn.get(path)!, back: heldBefore.get(path)! })),
      ...changes.removed.map((path) => ({ path, left: null, back: heldBefore.get(path)! })),
      ...changes.moved.flatMap((move) => [
        { path: move.toPath, left: leftByTurn.get(move.toPath)!, back: null },
        { path: move.fromPath, left: null, back: heldBefore.get(move.fromPath)! },
      ]),
    ] as Array<{ path: string; left: string | null; back: CheckpointFileEntry | null }>).filter((step) => !noEarlierVersion.has(step.path));
    const unrecoverable = [...noEarlierVersion];
    if (!steps.length && unrecoverable.length) {
      throw new Error(`History holds no earlier version of what the Worker changed, because it was online-only when the turn began, so nothing was undone: ${unrecoverable.join(", ")}.`);
    }
    if (!steps.length) throw new Error("The Worker's turn changed nothing to undo.");
    const present = await capturePaths(root, collapsePaths(steps.map((step) => step.path)), createTargetedHistoryCapturePolicy(), { persistBlobs: false, useCache: false });
    const now = new Map(present.files.map((file) => [file.path, file.hashSha256]));
    const unreadable = new Set(present.skippedFiles.map((file) => file.path));
    const stillAsLeft = (step: (typeof steps)[number]) => !unreadable.has(step.path)
      && (step.left === null ? !entryExists(canonicalPath(root, step.path, true).absolutePath) : now.get(step.path) === step.left);
    // A move goes back only when both of its ends are still as the turn left them.
    const movedEnds = new Map(changes.moved.flatMap((move) => [[move.toPath, move.fromPath], [move.fromPath, move.toPath]] as const));
    const go = steps.filter((step) => stillAsLeft(step) && (!movedEnds.has(step.path) || stillAsLeft(steps.find((other) => other.path === movedEnds.get(step.path))!)));
    const kept = steps.filter((step) => !go.includes(step)).map((step) => step.path).sort((a, b) => a.localeCompare(b));
    if (!go.length) throw new Error(`Everything the Worker changed has changed again since, so nothing was undone: ${kept.join(", ")}.`);

    const staged = await stageCheckpointContent(root, { ...before, files: go.flatMap((step) => step.back ? [step.back] : []) });
    try {
      const existing = go.filter((step) => step.left !== null).map((step) => step.path);
      const absent = go.filter((step) => step.left === null).map((step) => step.path);
      const safety = await createConnectedFolderMutationCheckpointUnlocked(root, {
        paths: existing,
        deleteOnRestore: absent,
        reason: "pre_restore",
        label: "Before undoing the Worker’s changes",
        capture: { useCache: false },
      });
      const flushBudget = newFlushBudget();
      for (const step of go) {
        const target = canonicalPath(root, step.path, true).absolutePath;
        if (!step.back) {
          await rm(target, { force: true });
          continue;
        }
        await atomicRestoreFile(root, step.path, await readFile(staged.pathsByHash.get(step.back.hashSha256)!), flushBudget);
      }
      // Folders the turn made, deepest first, while nothing is left in them.
      const hadBefore = new Set(before.directories);
      for (const directory of after.directories.filter((item) => !hadBefore.has(item)).sort((a, b) => b.split("/").length - a.split("/").length)) {
        await rmdir(canonicalPath(root, directory, true).absolutePath).catch(() => undefined);
      }
      return { safetyCheckpointId: safety.checkpointId, undone: go.map((step) => step.path).sort((a, b) => a.localeCompare(b)), kept, noEarlierVersion: unrecoverable };
    } finally {
      await rm(staged.root, { recursive: true, force: true }).catch(() => undefined);
    }
  });
}

export interface ConnectedFolderRestorePreview {
  checkpointId: string;
  scope: "full" | "targeted";
  restoreFiles: string[];
  removePaths: string[];
  moves: CheckpointMove[];
  excludedPaths: string[];
  uncoveredPaths: string[];
  conflicts: string[];
}

export async function previewConnectedFolderCheckpointRestore(connectedFolderRoot: string, checkpointId: string): Promise<ConnectedFolderRestorePreview> {
  return withConnectedFolderHistoryOperation(connectedFolderRoot, async () => {
    const root = ensureHistoryRoot(connectedFolderRoot);
    const checkpoint = await getConnectedFolderCheckpoint(root, checkpointId);
    if (!checkpoint) throw notFound("Restore point not found.");
    validateCheckpointPaths(root, checkpoint);
    const conflicts: string[] = [];
    try { await preflightRestore(root, checkpoint); await assertRestoreOwnership(root, checkpoint); }
    catch (error) { conflicts.push(error instanceof Error ? error.message : "Restore is unavailable."); }
    if (conflicts.length) return { checkpointId, scope: checkpoint.scope, restoreFiles: [], removePaths: [], moves: [], excludedPaths: [], uncoveredPaths: [], conflicts };
    // A preview never downloads: an online-only file the restore would read
    // first is shown as restored or removed, not as uncovered.
    const captured = await capturePaths(root, checkpoint.scope === "full" ? [""] : collapsePaths([...checkpoint.captureRoots, ...checkpoint.deleteOnRestore]),
      checkpoint.scope === "full" ? await createFullHistoryCapturePolicy(root) : createTargetedHistoryCapturePolicy(), { persistBlobs: false, useCache: false });
    const reads = restoreReadsPlaceholder(checkpoint);
    const willRead = captured.skippedFiles.filter((file) => file.reason === "not_downloaded" && reads(file.path));
    const current = { ...captured, skippedFiles: captured.skippedFiles.filter((file) => !willRead.includes(file)) };
    try { assertRestoreCoverage(checkpoint, { ...checkpoint, ...current }); }
    catch (error) { conflicts.push(error instanceof Error ? error.message : "Current files cannot be recovered."); }
    const remove = fullRestoreRemoves(root, checkpoint);
    const excluded = checkpoint.skippedFiles.map((file) => file.path);
    const currentHashes = new Map(current.files.map((file) => [file.path, file.hashSha256]));
    return {
      checkpointId, scope: checkpoint.scope,
      restoreFiles: checkpoint.files.filter((file) => currentHashes.get(file.path) !== file.hashSha256).map((file) => file.path),
      removePaths: [...new Set([...checkpoint.deleteOnRestore.filter((path) => entryExists(resolveConnectedFolderPath(root, path, { finalLink: true }))),
        ...(checkpoint.scope === "full" ? [...current.files, ...willRead].filter((file) => remove(file.path)).map((file) => file.path) : [])])],
      moves: checkpoint.movesOnRestore,
      excludedPaths: excluded,
      uncoveredPaths: current.skippedFiles.map((file) => file.path),
      conflicts,
    };
  });
}
