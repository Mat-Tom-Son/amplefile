import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import test from "node:test";

import {
  AmpleFileCliError,
  AmpleFileCliExitCode,
} from "../src/local/cli/protocol.js";
import { ampleFileCliHelp, createAmpleFileCliRequest, executeAmpleFileCliRequest } from "../src/local/cli/index.js";
import { AmpleFileCliKernelAdapter } from "../src/local/amplefile-cli-adapter.js";
import { AmpleFileKernel } from "../src/local/amplefile-kernel.js";
import type { ConnectedFolderSummary } from "../src/local/connected-folder.js";

test("AmpleFileCliKernelAdapter resolves --connected-folder by exact id before case-insensitive name", async () => {
  const alphaRoot = join(process.cwd(), "cli-adapter", "alpha");
  const betaRoot = join(process.cwd(), "cli-adapter", "beta");
  const alphaId = "space-aaaaaaaaaaaaaaaa";
  const betaId = "space-bbbbbbbbbbbbbbbb";
  const connectedFolders = [
    connectedFolder(alphaId, "Primary", alphaRoot),
    connectedFolder(betaId, alphaId.toUpperCase(), betaRoot),
  ];
  const adapter = new AmpleFileCliKernelAdapter(new AmpleFileKernel(connectedFolderDependencies(connectedFolders)));
  const actor = { kind: "cli" as const, cwd: join(betaRoot, "documents") };

  const byId = await adapter.getContext(actor, { connectedFolder: ` ${alphaId} ` });
  assert.equal(byId.connectedFolder?.id, alphaId, "an exact id must win over another Connected Folder's matching name");

  const byName = await adapter.getContext(actor, { connectedFolder: "primary" });
  assert.equal(byName.connectedFolder?.id, alphaId);

  const inferred = await adapter.listConnectedFolders(actor, {});
  assert.deepEqual(inferred.map(({ id, active }) => ({ id, active })), [
    { id: alphaId, active: false },
    { id: betaId, active: true },
  ]);

  const selected = await adapter.listConnectedFolders(actor, { connectedFolder: "PRIMARY" });
  assert.deepEqual(selected.map(({ id, active }) => ({ id, active })), [{ id: alphaId, active: true }]);
});

test("AmpleFileCliKernelAdapter reports missing and ambiguous Connected Folder selectors as CLI errors", async () => {
  const root = join(process.cwd(), "cli-adapter-errors");
  const connectedFolders = [
    connectedFolder("space-1111111111111111", "Shared", join(root, "one")),
    connectedFolder("space-2222222222222222", "SHARED", join(root, "two")),
  ];
  const adapter = new AmpleFileCliKernelAdapter(new AmpleFileKernel(connectedFolderDependencies(connectedFolders)));
  const actor = { kind: "cli" as const, cwd: root };

  await assert.rejects(
    adapter.getContext(actor, { connectedFolder: "shared" }),
    (error: unknown) => error instanceof AmpleFileCliError
      && error.code === "conflict"
      && error.exitCode === AmpleFileCliExitCode.conflict
      && /ambiguous/i.test(error.message),
  );
  await assert.rejects(
    adapter.listTasks(actor, { connectedFolder: "missing" }),
    (error: unknown) => error instanceof AmpleFileCliError
      && error.code === "notFound"
      && error.exitCode === AmpleFileCliExitCode.notFound
      && /not found/i.test(error.message),
  );
});

test("AmpleFileCliKernelAdapter flattens scoped kernel tasks", async () => {
  const alphaRoot = join(process.cwd(), "cli-adapter-tasks", "alpha");
  const betaRoot = join(process.cwd(), "cli-adapter-tasks", "beta");
  const alphaId = "space-3333333333333333";
  const betaId = "space-4444444444444444";
  const connectedFolders = [
    connectedFolder(alphaId, "Alpha", alphaRoot),
    connectedFolder(betaId, "Beta", betaRoot),
  ];
  const timestamps = [new Date("2026-07-11T12:00:00.000Z"), new Date("2026-07-11T12:01:00.000Z")];
  const kernel = new AmpleFileKernel({
    ...connectedFolderDependencies(connectedFolders),
    now: () => timestamps.shift() ?? new Date("2026-07-11T12:02:00.000Z"),
  });
  kernel.startTask({ id: "turn-alpha", kind: "assistant_turn", connectedFolderId: alphaId, actor: { kind: "assistant" } });
  kernel.startTask({ id: "compact-beta", kind: "compaction", connectedFolderId: betaId, actor: { kind: "assistant" } });
  const adapter = new AmpleFileCliKernelAdapter(kernel);

  const outside = await adapter.listTasks({ kind: "cli", cwd: process.cwd() }, {});
  assert.deepEqual(outside, { connectedFolderId: null, tasks: [] });
  const human = await executeAmpleFileCliRequest(createAmpleFileCliRequest({
    id: randomUUID(), cwd: process.cwd(), argv: ["tasks", "list"],
  }), adapter, { version: "test" });
  assert.match(human.stdout, /outside every Connected Folder.*--connected-folder/);
  assert.match(ampleFileCliHelp("AmpleFile", "tasks"), /Outside every Connected Folder, pass --connected-folder/);
  const tasks = await adapter.listTasks(
    { kind: "cli", cwd: join(alphaRoot, "documents") },
    { connectedFolder: "beta" },
  );
  assert.equal(tasks.connectedFolderId, betaId);
  assert.deepEqual(tasks.tasks, [{
    id: "compact-beta",
    label: "Chat compaction",
    status: "running",
    connectedFolderId: betaId,
    updatedAt: "2026-07-11T12:01:00.000Z",
  }]);
});

function connectedFolderDependencies(connectedFolders: ConnectedFolderSummary[]) {
  return {
    async listConnectedFolders() { return connectedFolders; },
    async getConnectedFolder(connectedFolderId: string) {
      const connectedFolderSummary = connectedFolders.find((item) => item.id === connectedFolderId);
      if (!connectedFolderSummary) throw new Error(`Unknown Connected Folder: ${connectedFolderId}`);
      return connectedFolderSummary;
    },
  };
}

function connectedFolder(id: string, name: string, connectedFolderRoot: string): ConnectedFolderSummary {
  return {
    id,
    name,
    connectedFolderRoot,
    location: { kind: "local", storage: "linked" },
    createdAt: "2026-01-01T00:00:00.000Z",
    updatedAt: "2026-07-11T00:00:00.000Z",
  };
}

test("a Connected Folder can be selected by its own folder's path, however the disk spells it, and a path nothing is connected at says so", async () => {
  const { mkdtemp, realpath, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const { resolveAmpleFileCliConnectedFolderSelector } = await import("../src/local/amplefile-cli-adapter.js");
  // On macOS the temporary folder is reached through a link, so the two spellings differ.
  const written = await mkdtemp(join(tmpdir(), "amplefile-selector-"));
  try {
    const folders = [{ id: "space-1111111111111111", name: "Recipes", connectedFolderRoot: await realpath(written) }];
    assert.equal(resolveAmpleFileCliConnectedFolderSelector(folders, written)?.id, "space-1111111111111111");
    assert.equal(resolveAmpleFileCliConnectedFolderSelector(folders, `${await realpath(written)}/`)?.id, "space-1111111111111111");
    assert.throws(() => resolveAmpleFileCliConnectedFolderSelector(folders, join(written, "inside")), /No Connected Folder is connected at .*inside/);
  } finally {
    await rm(written, { recursive: true, force: true });
  }
});
