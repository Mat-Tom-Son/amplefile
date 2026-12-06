import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { chmod, link, mkdtemp, mkdir, readdir, readFile, rename, rm, stat, symlink, unlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, before, test } from "node:test";

import { createConnectedFolderCheckpoint } from "../src/local/history.js";
import {
  configureAmpleFileStateRoot,
  connectedFolderManifestFile,
  connectedFolderRegistryFile,
  connectedFolderStateDir,
} from "../src/local/state-paths.js";
import {
  beginConnectedFolderRemoval,
  copyPathIntoConnectedFolder,
  createManagedConnectedFolder,
  createConnectedFolderFolder,
  createConnectedFolderTextFile,
  finalizeConnectedFolderRemoval,
  listConnectedFolders,
  listPendingConnectedFolderRemovals,
  readConnectedFolderTextFile,
  registerManagedConnectedFolder,
  renameConnectedFolder,
  registerLinkedConnectedFolder,
  resolveConnectedFolderPath,
  scanConnectedFolderTree,
  writeUploadedFiles,
  writeConnectedFolderTextFile,
} from "../src/local/connected-folder.js";
import { readConnectedFolderIgnoreState, setConnectedFolderIgnoreState } from "../src/local/connected-folder-ignore.js";

let sandbox = "";
let stateRoot = "";
let contentRoot = "";

before(async () => {
  sandbox = await mkdtemp(join(tmpdir(), "connected-folder-local-test-"));
  stateRoot = join(sandbox, "state");
  contentRoot = join(sandbox, "content");
  configureAmpleFileStateRoot(stateRoot);
});

after(async () => {
  configureAmpleFileStateRoot(undefined);
  await rm(sandbox, { recursive: true, force: true });
});

test("an unreadable registry never becomes an empty Connected Folder list", async () => {
  await mkdir(stateRoot, { recursive: true });
  const file = connectedFolderRegistryFile();
  const previous = await readFile(file).catch(() => null);
  try {
    await writeFile(file, "{ incomplete registry");
    await assert.rejects(listConnectedFolders(), /Connected Folder registry could not be read safely/);
    assert.equal(await readFile(file, "utf8"), "{ incomplete registry", "reading leaves the recoverable file untouched");
  } finally {
    if (previous) await writeFile(file, previous);
    else await rm(file, { force: true });
  }
});

test("managed Connected Folders keep portable identity metadata inside a hidden .amplefile folder", async () => {
  const connectedFolder = await createManagedConnectedFolder("Personal Connected Folder", contentRoot);
  const initialManifest = JSON.parse(await readFile(connectedFolderManifestFile(connectedFolder.connectedFolderRoot), "utf8")) as Record<string, unknown>;
  initialManifest.futurePortableField = { retained: true };
  await writeFile(connectedFolderManifestFile(connectedFolder.connectedFolderRoot), `${JSON.stringify(initialManifest, null, 2)}\n`, "utf8");
  const uploaded = await writeUploadedFiles(connectedFolder.connectedFolderRoot, "", [{
    fileName: "notes.txt",
    relativePath: "Notes/notes.txt",
    data: Buffer.from("hello space\n"),
  }]);

  assert.equal(uploaded[0]?.path, "Notes/notes.txt");
  assert.equal((await readConnectedFolderTextFile(connectedFolder.connectedFolderRoot, "Notes/notes.txt")).text, "hello space\n");
  assert.equal((await scanConnectedFolderTree(connectedFolder.connectedFolderRoot)).entries[0]?.name, "Notes");
  const currentConnectedFolder = (await listConnectedFolders()).find((item) => item.id === connectedFolder.id);
  assert.ok(currentConnectedFolder);
  assert.equal(existsSync(connectedFolderManifestFile(connectedFolder.connectedFolderRoot)), true);
  assert.deepEqual(JSON.parse(await readFile(connectedFolderManifestFile(connectedFolder.connectedFolderRoot), "utf8")), {
    version: 1,
    id: currentConnectedFolder.id,
    name: currentConnectedFolder.name,
    createdAt: currentConnectedFolder.createdAt,
    updatedAt: currentConnectedFolder.updatedAt,
    futurePortableField: { retained: true },
  });
  assert.equal((await listConnectedFolders()).length, 1);
  assert.throws(() => resolveConnectedFolderPath(connectedFolder.connectedFolderRoot, "../outside.txt"), /escapes/);
  for (const reserved of [".amplefile", ".AMPLEFILE", ".work-fold", ".WORK-FOLD", ".pi", ".PI"]) {
    assert.throws(
      () => resolveConnectedFolderPath(connectedFolder.connectedFolderRoot, `ordinary/${reserved}/secret.txt`),
      /reserved/i,
      `${reserved} stays outside ordinary Connected Folder file APIs`,
    );
  }
});

test("a moved linked folder preserves its manifest identity when it is relinked", async () => {
  const originalRoot = join(sandbox, "portable-connected-folder-original");
  const movedRoot = join(sandbox, "portable-connected-folder-moved");
  await mkdir(originalRoot, { recursive: true });
  const original = await registerLinkedConnectedFolder(originalRoot);
  await rename(originalRoot, movedRoot);

  const relinked = await registerLinkedConnectedFolder(movedRoot);
  assert.equal(relinked.id, original.id);
  assert.equal(relinked.name, original.name);
  assert.equal(relinked.connectedFolderRoot, movedRoot);
  assert.equal((await listConnectedFolders()).filter((connectedFolder) => connectedFolder.id === original.id).length, 1);

  const duplicateRoot = join(sandbox, "portable-connected-folder-copy");
  await mkdir(join(duplicateRoot, ".amplefile"), { recursive: true });
  await writeFile(connectedFolderManifestFile(duplicateRoot), await readFile(connectedFolderManifestFile(movedRoot), "utf8"), "utf8");
  await assert.rejects(registerLinkedConnectedFolder(duplicateRoot), /identity is already linked to another folder/);
});

test("blocked portable metadata does not leave a failed linked registration in the registry", async () => {
  const linkedRoot = join(sandbox, "blocked-registration-metadata");
  await mkdir(linkedRoot, { recursive: true });
  await writeFile(join(linkedRoot, ".amplefile"), "blocks the metadata directory", "utf8");

  await assert.rejects(registerLinkedConnectedFolder(linkedRoot));
  assert.equal((await listConnectedFolders()).some((item) => item.connectedFolderRoot === linkedRoot), false);
});

test("failed portable writes do not apply a Connected Folder rename", async () => {
  const linkedRoot = join(sandbox, "blocked-rename-metadata");
  await mkdir(linkedRoot, { recursive: true });
  const connectedFolder = await registerLinkedConnectedFolder(linkedRoot);
  await rm(join(linkedRoot, ".amplefile"), { recursive: true, force: true });
  await writeFile(join(linkedRoot, ".amplefile"), "blocks the metadata directory", "utf8");

  await assert.rejects(renameConnectedFolder(connectedFolder.id, "Failed rename"));
  const current = (await listConnectedFolders()).find((item) => item.id === connectedFolder.id);
  assert.equal(current?.name, connectedFolder.name);
  assert.equal(current?.updatedAt, connectedFolder.updatedAt);
});

test("a content edit succeeds when post-mutation portable metadata maintenance is blocked", async () => {
  const linkedRoot = join(sandbox, "blocked-touch-metadata");
  await mkdir(linkedRoot, { recursive: true });
  await writeFile(join(linkedRoot, "draft.txt"), "before", "utf8");
  const connectedFolder = await registerLinkedConnectedFolder(linkedRoot);
  await rm(join(linkedRoot, ".amplefile"), { recursive: true, force: true });
  await writeFile(join(linkedRoot, ".amplefile"), "blocks the metadata directory", "utf8");

  await writeConnectedFolderTextFile(linkedRoot, "draft.txt", "after");
  assert.equal(await readFile(join(linkedRoot, "draft.txt"), "utf8"), "after");
  const current = (await listConnectedFolders()).find((item) => item.id === connectedFolder.id);
  assert.equal(current?.updatedAt, connectedFolder.updatedAt);
});

test("linked folders cannot overlap Connected Folder application state", async () => {
  await mkdir(stateRoot, { recursive: true });
  await assert.rejects(registerLinkedConnectedFolder(stateRoot), /cannot contain, or be contained by/);
  await assert.rejects(registerLinkedConnectedFolder(sandbox), /cannot contain, or be contained by/);
  await assert.rejects(createConnectedFolderCheckpoint(sandbox), /does not contain AmpleFile application data/);
});

test("managed Connected Folder removal refuses a mismatched managed-content boundary", async () => {
  const connectedFolder = await createManagedConnectedFolder("Removal guard", contentRoot);
  await assert.rejects(beginConnectedFolderRemoval(connectedFolder.id, join(sandbox, "different-managed-root")), /only delete a managed Connected Folder/);
  assert.equal(existsSync(connectedFolder.connectedFolderRoot), true);
});

test("a removal-intent persistence failure leaves the Connected Folder and managed folder untouched", async () => {
  const connectedFolder = await createManagedConnectedFolder("Removal intent failure", contentRoot);
  await writeFile(join(connectedFolder.connectedFolderRoot, "keep.txt"), "keep", "utf8");

  await assert.rejects(beginConnectedFolderRemoval(connectedFolder.id, contentRoot, {
    async persistRegistry() {
      throw new Error("simulated registry write failure");
    },
  }), /simulated registry write failure/);

  assert.equal((await listConnectedFolders()).some((item) => item.id === connectedFolder.id), true);
  assert.equal(await readFile(join(connectedFolder.connectedFolderRoot, "keep.txt"), "utf8"), "keep");
  assert.deepEqual(await listPendingConnectedFolderRemovals(), []);
});

test("managed-folder cleanup failure leaves a hidden, recoverable removal intent", async () => {
  const connectedFolder = await createManagedConnectedFolder("Removal cleanup retry", contentRoot);
  await writeFile(join(connectedFolder.connectedFolderRoot, "retry.txt"), "retry", "utf8");
  await beginConnectedFolderRemoval(connectedFolder.id, contentRoot);

  const pending = await finalizeConnectedFolderRemoval(connectedFolder.id, {
    async claimManagedRoot() {
      throw new Error("simulated managed-folder lock");
    },
  });
  assert.deepEqual(pending, {
    removed: true,
    deleted: false,
    connectedFolderRoot: connectedFolder.connectedFolderRoot,
    cleanupPending: true,
  });
  assert.equal((await listConnectedFolders()).some((item) => item.id === connectedFolder.id), false);
  assert.equal(await readFile(join(connectedFolder.connectedFolderRoot, "retry.txt"), "utf8"), "retry");
  assert.equal((await listPendingConnectedFolderRemovals())[0]?.phase, "requested");

  const recovered = await finalizeConnectedFolderRemoval(connectedFolder.id);
  assert.equal(recovered.cleanupPending, false);
  assert.equal(recovered.deleted, true);
  assert.equal(existsSync(connectedFolder.connectedFolderRoot), false);
  assert.deepEqual(await listPendingConnectedFolderRemovals(), []);
});

test("a preserve-disposition removal unregisters a managed Connected Folder while its folder provably survives", async () => {
  const connectedFolder = await createManagedConnectedFolder("Managed keep-folder", contentRoot);
  await writeFile(join(connectedFolder.connectedFolderRoot, "keep.md"), "still here", "utf8");

  const intent = await beginConnectedFolderRemoval(connectedFolder.id, contentRoot, {}, { folderDisposition: "preserve" });
  assert.equal(intent.folderDisposition, "preserve");
  assert.equal(intent.storage, "managed");
  assert.equal(intent.managedBase, null, "a preserve intent records no managed-content boundary");
  assert.equal(intent.managedRootIdentity, null, "a preserve intent holds no deletion identity");

  // The durable intent round-trips the strict registry read, and an
  // in-flight preserve intent cannot be converted into a deletion.
  assert.equal((await listPendingConnectedFolderRemovals())[0]?.folderDisposition, "preserve");
  await assert.rejects(beginConnectedFolderRemoval(connectedFolder.id, contentRoot), /different folder disposition/);

  // A crash between app-state cleanup and registry finalization keeps the
  // preserve semantics: the pending result never claims a deletion.
  const pending = await finalizeConnectedFolderRemoval(connectedFolder.id, {
    async removeConnectedFolderState() {
      throw new Error("simulated app-state lock");
    },
  });
  assert.deepEqual(pending, {
    removed: true,
    deleted: false,
    connectedFolderRoot: connectedFolder.connectedFolderRoot,
    cleanupPending: true,
  });

  const removed = await finalizeConnectedFolderRemoval(connectedFolder.id, {
    async claimManagedRoot() {
      throw new Error("a preserve removal must never claim the managed root");
    },
    async removeClaimedManagedRoot() {
      throw new Error("a preserve removal must never delete the managed root");
    },
  });
  assert.deepEqual(removed, {
    removed: true,
    deleted: false,
    connectedFolderRoot: connectedFolder.connectedFolderRoot,
    cleanupPending: false,
  });
  assert.equal(await readFile(join(connectedFolder.connectedFolderRoot, "keep.md"), "utf8"), "still here");
  assert.equal(existsSync(connectedFolderManifestFile(connectedFolder.connectedFolderRoot)), true, "the portable identity persists");
  assert.deepEqual(await listPendingConnectedFolderRemovals(), []);
  assert.equal((await listConnectedFolders()).some((item) => item.id === connectedFolder.id), false);

  // The preserved folder registers again with the same portable identity.
  const reRegistered = await registerLinkedConnectedFolder(connectedFolder.connectedFolderRoot);
  assert.equal(reRegistered.id, connectedFolder.id, "re-registration restores the persisted identity");
});

test("a managed folder registers again with its portable identity, and only inside the managed base", async () => {
  // How a Connected Folder's folder comes back from Recently deleted
  // (docs/act-ledger.md): the folder is already in the managed
  // base, and its `.amplefile/connected-folder.json` identity is what makes it the same
  // Connected Folder rather than a copy.
  const connectedFolder = await createManagedConnectedFolder("Restorable", contentRoot);
  await writeFile(join(connectedFolder.connectedFolderRoot, "brief.md"), "# brief\n", "utf8");
  await beginConnectedFolderRemoval(connectedFolder.id, contentRoot, {});
  // The removal moves the claimed folder away instead of erasing it, exactly
  // as the trash io does; putting it back is what a restore then does.
  const parked = join(dirname(connectedFolder.connectedFolderRoot), "parked-managed-folder");
  await finalizeConnectedFolderRemoval(connectedFolder.id, {
    removeClaimedManagedRoot: async (claimPath) => { await rename(claimPath, parked); },
  });
  assert.equal((await listConnectedFolders()).some((item) => item.id === connectedFolder.id), false);
  assert.equal(existsSync(connectedFolder.connectedFolderRoot), false);

  await rename(parked, connectedFolder.connectedFolderRoot);
  const restored = await registerManagedConnectedFolder(connectedFolder.connectedFolderRoot, "Restorable", contentRoot);
  assert.equal(restored.id, connectedFolder.id, "the portable identity comes back with the folder");
  assert.equal(restored.location.storage, "managed");
  assert.equal(await readFile(join(connectedFolder.connectedFolderRoot, "brief.md"), "utf8"), "# brief\n");

  // Nothing outside the managed base is a managed Connected Folder, and a missing
  // folder is refused rather than created.
  const outside = join(dirname(contentRoot), "outside-managed-base");
  await mkdir(outside, { recursive: true });
  await assert.rejects(
    () => registerManagedConnectedFolder(outside, "Outside", contentRoot),
    /inside its managed-content folder/,
  );
  await assert.rejects(
    () => registerManagedConnectedFolder(join(contentRoot, "never-existed"), "Ghost", contentRoot),
    /does not exist/,
  );
  await assert.rejects(
    () => registerManagedConnectedFolder(contentRoot, "The base itself", contentRoot),
    /inside its managed-content folder/,
  );
});

test("an unclaimed replacement folder or junction keeps managed removal pending", async () => {
  const connectedFolder = await createManagedConnectedFolder("Removal replacement guard", contentRoot);
  await writeFile(join(connectedFolder.connectedFolderRoot, "approved-original.txt"), "original", "utf8");
  await beginConnectedFolderRemoval(connectedFolder.id, contentRoot);

  const originalAside = join(contentRoot, "approved-original-aside");
  await rename(connectedFolder.connectedFolderRoot, originalAside);
  await mkdir(connectedFolder.connectedFolderRoot, { recursive: false });
  const replacementSentinel = join(connectedFolder.connectedFolderRoot, "unrelated-replacement.txt");
  await writeFile(replacementSentinel, "do not delete", "utf8");

  const refusedReplacement = await finalizeConnectedFolderRemoval(connectedFolder.id);
  assert.equal(refusedReplacement.cleanupPending, true);
  assert.equal(refusedReplacement.deleted, false);
  assert.equal(await readFile(replacementSentinel, "utf8"), "do not delete");
  assert.equal(await readFile(join(originalAside, "approved-original.txt"), "utf8"), "original");

  await rm(connectedFolder.connectedFolderRoot, { recursive: true, force: true });
  const junctionTarget = join(sandbox, "unrelated-junction-target");
  const junctionSentinel = join(junctionTarget, "outside-managed-root.txt");
  await mkdir(junctionTarget, { recursive: true });
  await writeFile(junctionSentinel, "also do not delete", "utf8");
  await symlink(junctionTarget, connectedFolder.connectedFolderRoot, process.platform === "win32" ? "junction" : "dir");
  assert.equal(
    (await listPendingConnectedFolderRemovals())[0]?.connectedFolderId,
    connectedFolder.id,
    "a later link at the pending path must not make intent parsing inspect live content",
  );
  const refusedJunction = await finalizeConnectedFolderRemoval(connectedFolder.id);
  assert.equal(refusedJunction.cleanupPending, true);
  assert.equal(refusedJunction.deleted, false);
  assert.equal(await readFile(junctionSentinel, "utf8"), "also do not delete");

  await unlink(connectedFolder.connectedFolderRoot);
  await rm(junctionTarget, { recursive: true, force: true });
  await rename(originalAside, connectedFolder.connectedFolderRoot);
  const recovered = await finalizeConnectedFolderRemoval(connectedFolder.id);
  assert.equal(recovered.cleanupPending, false);
  assert.equal(recovered.deleted, true);
  assert.deepEqual(await listPendingConnectedFolderRemovals(), []);
});

test("a root swap during the managed claim never deletes either directory", async () => {
  const connectedFolder = await createManagedConnectedFolder("Removal claim swap", contentRoot);
  await writeFile(join(connectedFolder.connectedFolderRoot, "approved-original.txt"), "original", "utf8");
  await beginConnectedFolderRemoval(connectedFolder.id, contentRoot);

  const originalAside = join(contentRoot, "claim-swap-original-aside");
  let claimedReplacement = "";
  const pending = await finalizeConnectedFolderRemoval(connectedFolder.id, {
    async claimManagedRoot(connectedFolderRoot, claimPath) {
      claimedReplacement = claimPath;
      await rename(connectedFolderRoot, originalAside);
      await mkdir(connectedFolderRoot, { recursive: false });
      await writeFile(join(connectedFolderRoot, "replacement-sentinel.txt"), "replacement", "utf8");
      await rename(connectedFolderRoot, claimPath);
    },
  });

  assert.equal(pending.cleanupPending, true);
  assert.equal(pending.deleted, false);
  assert.equal(await readFile(join(originalAside, "approved-original.txt"), "utf8"), "original");
  assert.equal(existsSync(claimedReplacement), false, "the mismatched claim is restored when the root name is still free");
  assert.equal(await readFile(join(connectedFolder.connectedFolderRoot, "replacement-sentinel.txt"), "utf8"), "replacement");
  assert.equal((await listPendingConnectedFolderRemovals())[0]?.managedRootClaimed, false);

  await rm(connectedFolder.connectedFolderRoot, { recursive: true, force: true });
  await rename(originalAside, connectedFolder.connectedFolderRoot);
  const recovered = await finalizeConnectedFolderRemoval(connectedFolder.id);
  assert.equal(recovered.cleanupPending, false);
  assert.equal(recovered.deleted, true);
});

test("a replacement created after the managed claim survives approved-folder deletion", async () => {
  const connectedFolder = await createManagedConnectedFolder("Removal post-claim replacement", contentRoot);
  await writeFile(join(connectedFolder.connectedFolderRoot, "approved-original.txt"), "original", "utf8");
  await beginConnectedFolderRemoval(connectedFolder.id, contentRoot);

  let claimPath = "";
  const replacementSentinel = join(connectedFolder.connectedFolderRoot, "replacement-sentinel.txt");
  const removed = await finalizeConnectedFolderRemoval(connectedFolder.id, {
    async claimManagedRoot(connectedFolderRoot, destination) {
      claimPath = destination;
      await rename(connectedFolderRoot, destination);
      await mkdir(connectedFolderRoot, { recursive: false });
      await writeFile(replacementSentinel, "replacement", "utf8");
      await mkdir(join(connectedFolderRoot, ".amplefile"), { recursive: false });
      await writeFile(join(connectedFolderRoot, ".amplefile", "replacement-metadata.txt"), "replacement metadata", "utf8");
    },
  });

  assert.equal(removed.cleanupPending, false);
  assert.equal(removed.deleted, true);
  assert.equal(existsSync(claimPath), false, "only the identity-verified claim is recursively deleted");
  assert.equal(await readFile(replacementSentinel, "utf8"), "replacement");
  assert.equal(
    await readFile(join(connectedFolder.connectedFolderRoot, ".amplefile", "replacement-metadata.txt"), "utf8"),
    "replacement metadata",
    "external Connected Folder state cleanup must not touch a replacement folder's portable metadata",
  );
  assert.deepEqual(await listPendingConnectedFolderRemovals(), []);
});

test("the Connected Folder tree keeps a stable order under batched inspection and survives unreadable entries", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "connected-folder-tree-scan-"));
  t.after(async () => {
    await chmod(join(sandbox, "unreadable"), 0o755).catch(() => undefined);
    await rm(sandbox, { recursive: true, force: true });
  });

  // Wide enough to span several inspection batches.
  const names = Array.from({ length: 200 }, (_, index) => `file-${String(index).padStart(3, "0")}.txt`);
  await Promise.all(names.map((name) => writeFile(join(sandbox, name), name, "utf8")));
  await mkdir(join(sandbox, "zeta-folder"), { recursive: true });

  const tree = (await scanConnectedFolderTree(sandbox, 2)).entries;
  assert.deepEqual(
    tree.map((entry) => entry.name),
    ["zeta-folder", ...names],
    "folders sort before files and batching does not disturb the order",
  );

  // A directory that can be listed but not traversed makes stat fail for every
  // child. That must degrade to an empty folder, not break the whole Connected Folder.
  await mkdir(join(sandbox, "unreadable"), { recursive: true });
  await writeFile(join(sandbox, "unreadable", "hidden.txt"), "x", "utf8");
  await chmod(join(sandbox, "unreadable"), 0o444);
  if ((await stat(join(sandbox, "unreadable", "hidden.txt")).catch(() => null)) !== null) {
    t.skip("filesystem does not enforce directory traversal permission");
    return;
  }

  const degraded = (await scanConnectedFolderTree(sandbox, 2)).entries;
  const unreadable = degraded.find((entry) => entry.name === "unreadable");
  assert.equal(unreadable?.kind, "folder");
  assert.deepEqual(unreadable?.children, [], "children that cannot be inspected are skipped");
  assert.equal(degraded.filter((entry) => entry.kind === "file").length, names.length, "the rest of the Connected Folder still lists");
});

test("the Connected Folder tree stops at its entry budget and reports a partial listing", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "connected-folder-tree-budget-"));
  const previous = process.env.AMPLEFILE_TREE_MAX_ENTRIES;
  process.env.AMPLEFILE_TREE_MAX_ENTRIES = "5";
  t.after(async () => {
    if (previous === undefined) delete process.env.AMPLEFILE_TREE_MAX_ENTRIES;
    else process.env.AMPLEFILE_TREE_MAX_ENTRIES = previous;
    await rm(sandbox, { recursive: true, force: true });
  });

  await mkdir(join(sandbox, "nested"), { recursive: true });
  await Promise.all([
    ...Array.from({ length: 8 }, (_, index) => writeFile(join(sandbox, `top-${index}.txt`), "x", "utf8")),
    ...Array.from({ length: 8 }, (_, index) => writeFile(join(sandbox, "nested", `deep-${index}.txt`), "x", "utf8")),
  ]);

  const capped = await scanConnectedFolderTree(sandbox, 5);
  assert.equal(capped.truncated, true, "reaching the budget is disclosed rather than silently trimming");
  assert.ok(countTreeEntries(capped.entries) <= 5, `budget must bound total entries, saw ${countTreeEntries(capped.entries)}`);

  // The budget spans the whole walk, not each folder, so a deep Connected Folder cannot
  // multiply it by depth.
  process.env.AMPLEFILE_TREE_MAX_ENTRIES = "1000";
  const whole = await scanConnectedFolderTree(sandbox, 5);
  assert.equal(whole.truncated, false);
  assert.equal(countTreeEntries(whole.entries), 17, "8 top files + nested folder + 8 nested files");
});

test("parent file mutations respect nested ownership while allowing siblings and child-owned changes", async () => {
  const parent = await createManagedConnectedFolder("Nested write boundaries", contentRoot);
  const childRoot = join(parent.connectedFolderRoot, "Group", "Child");
  await mkdir(childRoot, { recursive: true });
  await writeFile(join(childRoot, "note.txt"), "child original");
  const alias = join(sandbox, "nested-parent-alias");
  await symlink(parent.connectedFolderRoot, alias);
  await registerLinkedConnectedFolder(join(alias, "Group", "Child"));
  const childPath = "Group//./Child";

  await assert.rejects(beginConnectedFolderRemoval(parent.id, contentRoot), /nested Connected Folder/);
  await assert.rejects(writeConnectedFolderTextFile(parent.connectedFolderRoot, `${childPath}/note.txt`, "parent overwrite"), /belongs to.*Connected Folder/);
  await assert.rejects(createConnectedFolderTextFile(parent.connectedFolderRoot, childPath, "new.txt", "parent create"), /belongs to.*Connected Folder/);
  await assert.rejects(createConnectedFolderFolder(parent.connectedFolderRoot, childPath, "new-folder"), /belongs to.*Connected Folder/);
  await assert.rejects(writeUploadedFiles(parent.connectedFolderRoot, childPath, [{ fileName: "upload.txt", data: Buffer.from("parent upload") }]), /belongs to.*Connected Folder/);
  await assert.rejects(writeUploadedFiles(parent.connectedFolderRoot, "", [
    { fileName: "first.txt", relativePath: "Preflight/first.txt", data: Buffer.from("first") },
    { fileName: "second.txt", relativePath: "Group/Child/new-directory/second.txt", data: Buffer.from("second") },
  ]), /belongs to.*Connected Folder/);
  assert.equal(existsSync(join(parent.connectedFolderRoot, "Preflight")), false, "a refused batch has no earlier writes or created directories");
  assert.equal(existsSync(join(childRoot, "new-directory")), false);

  const source = join(sandbox, "nested-copy-source", "Child");
  await mkdir(source, { recursive: true });
  await writeFile(join(source, "copy.txt"), "copied sibling");
  await assert.rejects(copyPathIntoConnectedFolder(source, parent.connectedFolderRoot, childPath), /belongs to.*Connected Folder/);
  assert.equal(await readFile(join(childRoot, "note.txt"), "utf8"), "child original");
  assert.equal(existsSync(join(childRoot, "new.txt")), false);
  assert.equal(existsSync(join(childRoot, "new-folder")), false);
  assert.equal(existsSync(join(childRoot, "upload.txt")), false);
  assert.equal(existsSync(join(childRoot, "Child")), false);

  await createConnectedFolderFolder(parent.connectedFolderRoot, "Group", "Sibling");
  await createConnectedFolderTextFile(parent.connectedFolderRoot, "Group/Sibling", "note.txt", "parent sibling");
  await writeConnectedFolderTextFile(parent.connectedFolderRoot, "Group/Sibling/note.txt", "updated sibling");
  assert.equal(await readFile(join(parent.connectedFolderRoot, "Group", "Sibling", "note.txt"), "utf8"), "updated sibling");
  assert.deepEqual(await writeUploadedFiles(parent.connectedFolderRoot, "Group", [{ fileName: "Child", data: Buffer.from("collision sibling") }]), [
    { path: "Group/Child (2)", sizeBytes: 17 },
  ], "a colliding nested folder name can become an ordinary sibling file");
  // A copy into a taken name gets Finder's " copy" name, as the window's Copy does.
  assert.equal(await copyPathIntoConnectedFolder(source, parent.connectedFolderRoot, "Group"), "Group/Child copy");
  assert.equal(await readFile(join(parent.connectedFolderRoot, "Group", "Child copy", "copy.txt"), "utf8"), "copied sibling");

  await writeConnectedFolderTextFile(childRoot, "note.txt", "child update");
  await createConnectedFolderTextFile(childRoot, "", "own.txt", "child create");
  await writeUploadedFiles(childRoot, "", [{ fileName: "own-upload.txt", data: Buffer.from("child upload") }]);
  assert.equal(await readFile(join(childRoot, "note.txt"), "utf8"), "child update");
  assert.equal(await readFile(join(childRoot, "own.txt"), "utf8"), "child create");
  assert.equal(await readFile(join(childRoot, "own-upload.txt"), "utf8"), "child upload");
});

test("a pending managed deletion cannot gain a newly registered nested Connected Folder", async () => {
  const parent = await createManagedConnectedFolder("Pending nested registration", contentRoot);
  const childRoot = join(parent.connectedFolderRoot, "Child");
  await mkdir(childRoot);
  await writeFile(join(childRoot, "note.txt"), "still present");
  await beginConnectedFolderRemoval(parent.id, contentRoot);
  await assert.rejects(registerLinkedConnectedFolder(childRoot), /still being removed/);
  const alias = join(sandbox, "removing-parent-alias");
  await symlink(parent.connectedFolderRoot, alias);
  await assert.rejects(registerLinkedConnectedFolder(join(alias, "Child")), /still being removed/);
  assert.equal(existsSync(connectedFolderManifestFile(childRoot)), false, "the refused registration creates no portable identity");
  assert.equal(await readFile(join(childRoot, "note.txt"), "utf8"), "still present");
  assert.equal((await finalizeConnectedFolderRemoval(parent.id)).cleanupPending, false);
});

function countTreeEntries(entries: Awaited<ReturnType<typeof scanConnectedFolderTree>>["entries"]): number {
  return entries.reduce((total, entry) => total + 1 + countTreeEntries(entry.children ?? []), 0);
}

test("ignore rule changes in flight each land, and the rules file is replaced whole", async () => {
  const connectedFolder = await createManagedConnectedFolder("Ignore rules", contentRoot);
  const names = Array.from({ length: 8 }, (_, index) => `item-${index}.txt`);
  await Promise.all(names.map((name) => writeFile(join(connectedFolder.connectedFolderRoot, name), name, "utf8")));

  await Promise.all(names.map((name) => setConnectedFolderIgnoreState(connectedFolder.connectedFolderRoot, [name], true)));
  assert.deepEqual((await readConnectedFolderIgnoreState(connectedFolder.connectedFolderRoot)).patterns, [...names].sort());
  const stateFiles = await readdir(connectedFolderStateDir(connectedFolder.connectedFolderRoot));
  assert.equal(stateFiles.some((name) => name.endsWith(".tmp")), false, "no temporary rules file is left behind");

  await setConnectedFolderIgnoreState(connectedFolder.connectedFolderRoot, [names[0]!], false);
  assert.equal((await readConnectedFolderIgnoreState(connectedFolder.connectedFolderRoot)).patterns.includes(names[0]!), false);
});

test("an in-app text save writes in place and keeps the file's identity", async () => {
  const connectedFolder = await createManagedConnectedFolder("In-place save", contentRoot);
  const file = join(connectedFolder.connectedFolderRoot, "draft.txt");
  await writeFile(file, "before", "utf8");
  await chmod(file, 0o640);
  await link(file, join(connectedFolder.connectedFolderRoot, "draft-link.txt"));
  const before = await stat(file);
  const read = await readConnectedFolderTextFile(connectedFolder.connectedFolderRoot, "draft.txt");

  const saved = await writeConnectedFolderTextFile(connectedFolder.connectedFolderRoot, "draft.txt", "after", { expectedHashSha256: read.hashSha256 });
  const after = await stat(file);
  assert.equal(await readFile(file, "utf8"), "after");
  assert.equal(after.ino, before.ino, "the file is written in place, not replaced");
  assert.equal(after.mode & 0o777, 0o640);
  assert.equal(await readFile(join(connectedFolder.connectedFolderRoot, "draft-link.txt"), "utf8"), "after", "a hard link still shares the text");
  assert.equal(saved.hashSha256, (await readConnectedFolderTextFile(connectedFolder.connectedFolderRoot, "draft.txt")).hashSha256);
});

test("an in-app text save keeps extended attributes such as Finder tags", { skip: process.platform !== "darwin" }, async () => {
  const connectedFolder = await createManagedConnectedFolder("Tagged save", contentRoot);
  const file = join(connectedFolder.connectedFolderRoot, "tagged.txt");
  await writeFile(file, "before", "utf8");
  execFileSync("xattr", ["-w", "com.amplefile.test-tag", "kept", file]);
  await writeConnectedFolderTextFile(connectedFolder.connectedFolderRoot, "tagged.txt", "after");
  assert.equal(execFileSync("xattr", ["-p", "com.amplefile.test-tag", file], { encoding: "utf8" }).trim(), "kept");
});

test("an in-app text save refuses a read-only file", { skip: process.getuid?.() === 0 }, async () => {
  const connectedFolder = await createManagedConnectedFolder("Read-only save", contentRoot);
  const file = join(connectedFolder.connectedFolderRoot, "locked.txt");
  await writeFile(file, "locked", "utf8");
  await chmod(file, 0o444);
  try {
    await assert.rejects(writeConnectedFolderTextFile(connectedFolder.connectedFolderRoot, "locked.txt", "overwritten"), (error: unknown) => (error as NodeJS.ErrnoException).code === "EACCES");
    assert.equal(await readFile(file, "utf8"), "locked");
  } finally {
    await chmod(file, 0o644);
  }
});
