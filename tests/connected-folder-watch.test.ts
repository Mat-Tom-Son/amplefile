import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { EventEmitter } from "node:events";
import fs from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { mkdtemp, mkdir, realpath, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import test from "node:test";

import { canonicalConnectedFolderWatchRoot, subscribeFolderChanges } from "../src/local/connected-folder-watch.js";

const execFileAsync = promisify(execFile);

test("Connected Folder watcher roots are canonicalized and missing roots remain diagnosable", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "Connected Folder watch root "));
  const root = join(sandbox, "Connected Folder with a long name");
  await mkdir(root);
  t.after(() => rm(sandbox, { recursive: true, force: true }));

  assert.equal(await canonicalConnectedFolderWatchRoot(root), await realpath(root));
  const missing = join(sandbox, "missing");
  assert.equal(await canonicalConnectedFolderWatchRoot(missing), missing);
});

test("Windows 8.3 Connected Folder roots expand before reaching the native watcher", { skip: process.platform !== "win32" }, async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "Connected Folder watch short path "));
  const root = join(sandbox, "Connected Folder folder with a long name");
  await mkdir(root);
  t.after(() => rm(sandbox, { recursive: true, force: true }));

  const command = `for %I in ("${root.replaceAll('"', '""')}") do @echo %~sI`;
  const { stdout } = await execFileAsync(
    process.env.ComSpec || "cmd.exe",
    ["/d", "/c", command],
    { windowsVerbatimArguments: true },
  );
  const shortRoot = stdout.trim();
  if (!shortRoot || shortRoot.toLocaleLowerCase() === root.toLocaleLowerCase()) {
    t.skip("8.3 short names are unavailable on this volume.");
    return;
  }

  assert.equal(await canonicalConnectedFolderWatchRoot(shortRoot), await realpath(root));
});

test("a new subscription replaces a failed native watch while other subscribers are still open", async (t) => {
  const created: Array<EventEmitter & { close: () => void }> = [];
  const watch = t.mock.method(fs, "watch", () => {
    const handle = Object.assign(new EventEmitter(), { close: t.mock.fn() });
    created.push(handle);
    return handle;
  });
  syncBuiltinESMExports();
  t.after(() => { watch.mock.restore(); syncBuiltinESMExports(); });
  const error = t.mock.fn();
  const root = await mkdtemp(join(tmpdir(), "amplefile-shared-watch-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const listen = () => subscribeFolderChanges(root, { id: "shared", connectedFolderRoot: root }, () => {}, error);
  const index = listen();
  const window = listen();
  t.after(() => { index.close(); window.close(); });
  await window.ready;
  assert.equal(created.length, 1);
  created[0]!.emit("error", new Error("watch ended"));
  assert.equal(error.mock.callCount(), 2);
  const replacement = listen();
  t.after(replacement.close);
  await replacement.ready;
  assert.equal(created.length, 2);
  index.close();
  window.close();
  const nextWindow = listen();
  t.after(nextWindow.close);
  await nextWindow.ready;
  assert.equal(created.length, 2, "the old subscriptions leave the replacement usable");
});
