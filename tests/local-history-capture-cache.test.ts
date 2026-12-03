import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { chmod, lstat, mkdir, mkdtemp, readdir, readFile, rm, truncate, utimes, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { type TestContext } from "node:test";

import { turnFileChanges } from "../src/local/agent/turn-file-changes.js";
import {
  compareConnectedFolderTurnCheckpoints,
  createConnectedFolderCheckpoint,
  createConnectedFolderMutationCheckpoint,
  previewConnectedFolderCheckpointRestore,
  restoreConnectedFolderCheckpoint,
  undoConnectedFolderTurnChanges,
  setCaptureHashObserverForTests,
  setDatalessPathsForTests,
} from "../src/local/history.js";
import {
  racyWindowNs,
  reusableCapturedHash,
  setVolumeTrustForTests,
  volumeTrustsFileMetadata,
  type CaptureCacheEntry,
} from "../src/local/history-capture-cache.js";
import { configureAmpleFileStateRoot, connectedFolderHistoryRoot } from "../src/local/state-paths.js";

const hash = "a".repeat(64);

/** A Connected Folder whose volume is trusted, with every file a capture reads recorded in `hashed`. */
async function sandbox(t: TestContext, trusted = true): Promise<{ root: string; hashed: string[] }> {
  const folder = await mkdtemp(join(tmpdir(), "connected-folder-history-cache-"));
  const root = join(folder, "connected-folder");
  await mkdir(root, { recursive: true });
  configureAmpleFileStateRoot(join(folder, "state"));
  const hashed: string[] = [];
  setCaptureHashObserverForTests((path) => hashed.push(path));
  setVolumeTrustForTests(() => trusted);
  t.after(async () => {
    setCaptureHashObserverForTests(null);
    setVolumeTrustForTests(null);
    setDatalessPathsForTests(null);
    configureAmpleFileStateRoot(undefined);
    await chmod(join(root, "cloud.pdf"), 0o644).catch(() => undefined);
    await rm(folder, { recursive: true, force: true });
  });
  return { root, hashed };
}

/** Lets every file time fall outside the racy window of the next capture. */
function settle(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, Number(racyWindowNs / 1_000_000n) + 150));
}

function drain(hashed: string[]): string[] {
  return hashed.splice(0).sort();
}

test("an unchanged file is not read again, and the cache stays out of the Connected Folder", async (t) => {
  const { root, hashed } = await sandbox(t);
  await mkdir(join(root, "notes"));
  await writeFile(join(root, "a.txt"), "alpha");
  await writeFile(join(root, "notes", "b.md"), "beta");
  await writeFile(join(root, "c.bin"), Buffer.alloc(4096, 3));
  await settle();

  const first = await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  assert.deepEqual(drain(hashed), ["a.txt", "c.bin", "notes/b.md"]);
  const second = await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.deepEqual(drain(hashed), [], "nothing is read when nothing changed");
  assert.equal(second.checkpointId, first.checkpointId, "the same content makes the same restore point");

  // A targeted capture uses the same cache.
  await createConnectedFolderMutationCheckpoint(root, { paths: ["notes"], reason: "pre_delete" });
  assert.deepEqual(drain(hashed), []);

  // Only the changed file is read.
  await writeFile(join(root, "a.txt"), "alpha, changed");
  const third = await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.deepEqual(drain(hashed), ["a.txt"]);
  assert.notEqual(third.manifestHash, first.manifestHash);

  assert.ok(existsSync(join(connectedFolderHistoryRoot(root), "capture-cache.json")), "the cache is machine-local History state");
  assert.deepEqual((await readdir(root)).sort(), ["a.txt", "c.bin", "notes"], "nothing is written into the folder");
});

test("a same-size rewrite with its modification time put back is caught by its change time", async (t) => {
  const { root, hashed } = await sandbox(t);
  const file = join(root, "ledger.csv");
  // Whole seconds, so the times can be put back exactly.
  const stamp = Math.floor(Date.now() / 1000) - 3600;
  await writeFile(file, "amount,100\n");
  await utimes(file, stamp, stamp);
  await settle();
  const first = await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  drain(hashed);
  const before = await lstat(file, { bigint: true });

  // Rewrite in place (same inode, same size) and put the times back.
  await writeFile(file, "amount,999\n");
  await utimes(file, stamp, stamp);
  const after = await lstat(file, { bigint: true });
  assert.equal(after.ino, before.ino);
  assert.equal(after.size, before.size);
  assert.equal(after.mtimeNs, before.mtimeNs, "the modification time was put back");
  assert.notEqual(after.ctimeNs, before.ctimeNs);

  const second = await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.deepEqual(drain(hashed), ["ledger.csv"]);
  assert.notEqual(second.files[0]!.hashSha256, first.files[0]!.hashSha256, "the new bytes are captured");
  await restoreConnectedFolderCheckpoint(root, first.checkpointId);
  assert.equal(await readFile(file, "utf8"), "amount,100\n", "the first restore point still holds the old bytes");
});

test("a file changed within the racy window of the capture that recorded it is read again", async (t) => {
  const { root, hashed } = await sandbox(t);
  await writeFile(join(root, "fresh.txt"), "just written");
  // Recorded right after the write: its times are too close to the capture's start to vouch for it.
  await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  assert.deepEqual(drain(hashed), ["fresh.txt"]);
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.deepEqual(drain(hashed), ["fresh.txt"], "a racy entry is hashed again");
  await settle();
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  drain(hashed);
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.deepEqual(drain(hashed), [], "once recorded well after its last change it is trusted");
});

test("the racy rule compares the recorded times with the recording capture's start", () => {
  const capturedAtNs = 10_000_000_000_000n;
  const entry = (mtimeNs: bigint, ctimeNs: bigint): CaptureCacheEntry => ({ dev: 1n, ino: 2n, size: 3n, mtimeNs, ctimeNs, capturedAtNs, hashSha256: hash });
  const settled = entry(capturedAtNs - 5n * racyWindowNs, capturedAtNs - 2n * racyWindowNs);
  assert.equal(reusableCapturedHash(settled, settled), hash);
  assert.equal(reusableCapturedHash(undefined, settled), null);
  assert.equal(reusableCapturedHash(settled, { ...settled, ctimeNs: settled.ctimeNs + 1n }), null, "any change time difference");
  assert.equal(reusableCapturedHash(settled, { ...settled, ino: 9n }), null, "a replaced file");
  assert.equal(reusableCapturedHash(settled, { ...settled, dev: 9n }), null, "another volume");
  const racyCtime = entry(capturedAtNs - 5n * racyWindowNs, capturedAtNs - racyWindowNs + 1n);
  assert.equal(reusableCapturedHash(racyCtime, racyCtime), null);
  const racyMtime = entry(capturedAtNs + 1n, capturedAtNs - 5n * racyWindowNs);
  assert.equal(reusableCapturedHash(racyMtime, racyMtime), null, "a time in the future is racy too");
});

test("a cached hash is used only while its saved content is still stored", async (t) => {
  const { root, hashed } = await sandbox(t);
  await writeFile(join(root, "keep.txt"), "precious");
  await settle();
  await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  drain(hashed);
  await rm(join(connectedFolderHistoryRoot(root), "objects"), { recursive: true, force: true });
  const point = await createConnectedFolderMutationCheckpoint(root, { paths: ["keep.txt"], reason: "pre_delete" });
  assert.deepEqual(drain(hashed), ["keep.txt"], "a missing blob makes the file be read again");
  await rm(join(root, "keep.txt"));
  await restoreConnectedFolderCheckpoint(root, point.checkpointId);
  assert.ok(existsSync(join(root, "keep.txt")), "the restore point can be restored");
});

test("a volume whose file times cannot be trusted hashes every file every time", async (t) => {
  const { root, hashed } = await sandbox(t, false);
  await writeFile(join(root, "a.txt"), "alpha");
  await settle();
  await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.deepEqual(drain(hashed), ["a.txt", "a.txt"]);
  assert.equal(existsSync(join(connectedFolderHistoryRoot(root), "capture-cache.json")), false);
});

test("a local APFS folder is trusted; a File Provider folder is not", { skip: process.platform !== "darwin" }, async (t) => {
  setVolumeTrustForTests(null);
  const folder = await mkdtemp(join(tmpdir(), "connected-folder-history-volume-"));
  const cloud = join(folder, "Library", "CloudStorage", "GoogleDrive-someone", "My Drive");
  await mkdir(cloud, { recursive: true });
  t.after(() => rm(folder, { recursive: true, force: true }));
  assert.equal(await volumeTrustsFileMetadata(folder), true);
  assert.equal(await volumeTrustsFileMetadata(cloud), false);
});

test("an online-only placeholder is recorded as not downloaded and never read", async (t) => {
  const { root, hashed } = await sandbox(t);
  await writeFile(join(root, "local.txt"), "here");
  // Non-empty with no blocks on disk: what a placeholder looks like, and what a sparse file looks like too.
  await writeFile(join(root, "cloud.pdf"), "");
  await truncate(join(root, "cloud.pdf"), 1 << 20);
  await writeFile(join(root, "sparse.img"), "");
  await truncate(join(root, "sparse.img"), 1 << 20);
  const asked: string[][] = [];
  setDatalessPathsForTests(async (_root, paths) => {
    asked.push([...paths].sort());
    return new Set(paths.filter((path) => path === "cloud.pdf"));
  });
  // Reading it would fail, so a read would show as unreadable instead.
  await chmod(join(root, "cloud.pdf"), 0o000);

  const point = await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  if (process.platform === "darwin") {
    assert.deepEqual(asked, [["cloud.pdf", "sparse.img"]], "only blockless files are asked about");
    assert.deepEqual(point.skippedFiles.filter((file) => file.path === "cloud.pdf"), [{ path: "cloud.pdf", sizeBytes: 1 << 20, reason: "not_downloaded" }]);
    assert.ok(!hashed.includes("cloud.pdf"), "the placeholder is never read");
    assert.ok(point.files.some((file) => file.path === "sparse.img"), "a sparse file that is not dataless is captured");
  }
  assert.ok(point.files.some((file) => file.path === "local.txt"));

  // The dataless flag unreadable: every candidate stays unread.
  setDatalessPathsForTests(async () => null);
  drain(hashed);
  const unknown = await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  if (process.platform === "darwin") {
    assert.deepEqual(unknown.skippedFiles.filter((file) => file.reason === "not_downloaded").map((file) => file.path), ["cloud.pdf", "sparse.img"]);
    assert.ok(!hashed.includes("cloud.pdf") && !hashed.includes("sparse.img"));
  }
});

test("a file on another device, or in a sync folder beneath a trusted root, is always read", async (t) => {
  const { root, hashed } = await sandbox(t);
  const cloud = join(root, "Library", "CloudStorage", "GoogleDrive-someone", "My Drive");
  await mkdir(cloud, { recursive: true });
  await writeFile(join(root, "plain.txt"), "plain");
  await writeFile(join(cloud, "synced.txt"), "synced");
  await settle();
  await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  drain(hashed);
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.deepEqual(drain(hashed), ["Library/CloudStorage/GoogleDrive-someone/My Drive/synced.txt"], "only the sync folder's file is read again");

  // The root's volume is trusted but every file is on another device: a mount inside the folder.
  setVolumeTrustForTests(() => ({ dev: -1n }));
  await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.equal(drain(hashed).length, 4, "nothing on another device is trusted");
});

test("a restore, an undo's check, and a restore preview read real bytes, not cached hashes", async (t) => {
  const { root, hashed } = await sandbox(t);
  await writeFile(join(root, "a.txt"), "alpha");
  await writeFile(join(root, "b.txt"), "beta");
  await settle();
  const point = await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  drain(hashed);
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.deepEqual(drain(hashed), [], "the cache is warm");

  await previewConnectedFolderCheckpointRestore(root, point.checkpointId);
  assert.deepEqual(drain(hashed), ["a.txt", "b.txt"], "a preview reads every file");
  await restoreConnectedFolderCheckpoint(root, point.checkpointId);
  assert.deepEqual(drain(hashed), ["a.txt", "b.txt"], "a restore's safety capture reads every file");

  // A turn changes b.txt; once the cache vouches for it, Undo's check still reads it.
  const before = await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  await writeFile(join(root, "b.txt"), "beta, changed");
  await settle();
  const after = await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  drain(hashed);
  await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.deepEqual(drain(hashed), [], "the cache vouches for b.txt");
  await undoConnectedFolderTurnChanges(root, before.checkpointId, after.checkpointId);
  assert.ok(hashed.includes("b.txt"), "Undo reads what it checks");
  assert.equal(await readFile(join(root, "b.txt"), "utf8"), "beta");
});

test("a full restore reads an online-only file it must keep, change, or remove, and goes ahead", { skip: process.platform !== "darwin" }, async (t) => {
  const { root, hashed } = await sandbox(t);
  // A blockless file stands in for one the sync service evicted; its bytes are still readable here.
  await writeFile(join(root, "evicted.bin"), "");
  await truncate(join(root, "evicted.bin"), 4096);
  await writeFile(join(root, "notes.txt"), "v1");
  const point = await createConnectedFolderCheckpoint(root, { reason: "manual" });
  assert.ok(point.files.some((file) => file.path === "evicted.bin"));

  // Now online-only, and another online-only file arrived that the point never held.
  setDatalessPathsForTests(async (_root, paths) => new Set(paths));
  await writeFile(join(root, "arrived.bin"), "");
  await truncate(join(root, "arrived.bin"), 2048);
  await writeFile(join(root, "notes.txt"), "v2");
  const turn = await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  assert.deepEqual(turn.skippedFiles.filter((file) => file.reason === "not_downloaded").map((file) => file.path), ["arrived.bin", "evicted.bin"], "a turn capture never reads them");

  const preview = await previewConnectedFolderCheckpointRestore(root, point.checkpointId);
  assert.deepEqual(preview.conflicts, []);
  assert.deepEqual(preview.uncoveredPaths, []);
  assert.ok(preview.removePaths.includes("arrived.bin"));
  drain(hashed);
  const restored = await restoreConnectedFolderCheckpoint(root, point.checkpointId);
  assert.ok(hashed.includes("evicted.bin") && hashed.includes("arrived.bin"), "the restore reads the online-only files it touches");
  assert.equal(restored.unchangedFiles, 1, "the unchanged online-only file is left as it is");
  assert.deepEqual(restored.restoredFiles, ["notes.txt"]);
  assert.deepEqual(restored.deletedFiles, ["arrived.bin"]);
  assert.equal(await readFile(join(root, "notes.txt"), "utf8"), "v1");
});

test("a Worker change to a file that was online-only when the turn began is listed, and Undo leaves it and says why", { skip: process.platform !== "darwin" }, async (t) => {
  const { root } = await sandbox(t);
  await writeFile(join(root, "cloud.pdf"), "");
  await truncate(join(root, "cloud.pdf"), 4096);
  setDatalessPathsForTests(async (_root, paths) => new Set(paths));
  const before = await createConnectedFolderCheckpoint(root, { reason: "pre_turn", label: "Before turn" });
  assert.ok(before.skippedFiles.some((file) => file.path === "cloud.pdf" && file.reason === "not_downloaded"));

  // The Worker's tools download and rewrite it, and add a file.
  await writeFile(join(root, "cloud.pdf"), "rewritten by the Worker");
  await writeFile(join(root, "summary.md"), "summary");
  const after = await createConnectedFolderCheckpoint(root, { reason: "post_turn", label: "After turn" });

  const changes = await compareConnectedFolderTurnCheckpoints(root, before.checkpointId, after.checkpointId);
  assert.deepEqual(changes, { added: ["summary.md"], changed: ["cloud.pdf"], removed: [], moved: [], noEarlierVersion: ["cloud.pdf"] });
  assert.deepEqual(turnFileChanges(before, after)?.files.map((file) => file.path), ["cloud.pdf", "summary.md"]);

  const undone = await undoConnectedFolderTurnChanges(root, before.checkpointId, after.checkpointId);
  assert.deepEqual(undone.undone, ["summary.md"]);
  assert.deepEqual(undone.noEarlierVersion, ["cloud.pdf"]);
  assert.equal(await readFile(join(root, "cloud.pdf"), "utf8"), "rewritten by the Worker", "left as it is");
  assert.equal(existsSync(join(root, "summary.md")), false);

  // With nothing else to undo, Undo refuses and says why.
  await writeFile(join(root, "cloud.pdf"), "");
  await truncate(join(root, "cloud.pdf"), 4096);
  const second = await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  await writeFile(join(root, "cloud.pdf"), "again");
  const third = await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  await assert.rejects(undoConnectedFolderTurnChanges(root, second.checkpointId, third.checkpointId), /no earlier version/);
});

test("a file that was online-only when the turn began and was only downloaded is not a change", { skip: process.platform !== "darwin" }, async (t) => {
  const { root } = await sandbox(t);
  const stamp = Math.floor(Date.now() / 1000) - 3600;
  await writeFile(join(root, "report.pdf"), "");
  await truncate(join(root, "report.pdf"), 4096);
  await utimes(join(root, "report.pdf"), stamp, stamp);
  setDatalessPathsForTests(async (_root, paths) => new Set(paths));
  const before = await createConnectedFolderCheckpoint(root, { reason: "pre_turn" });
  assert.ok(before.skippedFiles.some((file) => file.path === "report.pdf" && file.reason === "not_downloaded"));

  // The Worker reads it: the sync service brings its bytes, keeping its size and modification time.
  await writeFile(join(root, "report.pdf"), Buffer.alloc(4096, 7));
  await utimes(join(root, "report.pdf"), stamp, stamp);
  await writeFile(join(root, "summary.md"), "summary");
  const after = await createConnectedFolderCheckpoint(root, { reason: "post_turn" });
  assert.ok(after.files.some((file) => file.path === "report.pdf"), "it is captured once downloaded");

  const changes = await compareConnectedFolderTurnCheckpoints(root, before.checkpointId, after.checkpointId);
  assert.deepEqual(changes, { added: ["summary.md"], changed: [], removed: [], moved: [], noEarlierVersion: [] });
  assert.deepEqual(turnFileChanges(before, after)?.files.map((file) => file.path), ["summary.md"]);
  const undone = await undoConnectedFolderTurnChanges(root, before.checkpointId, after.checkpointId);
  assert.deepEqual(undone.noEarlierVersion, []);
  assert.deepEqual(await readFile(join(root, "report.pdf")), Buffer.alloc(4096, 7), "left as it is");
});
