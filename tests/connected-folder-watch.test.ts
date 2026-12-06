import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import fs from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { mkdtemp, mkdir, realpath, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { canonicalConnectedFolderWatchRoot, subscribeFolderChanges } from "../src/local/connected-folder-watch.js";

test("Connected Folder watcher roots are canonicalized and missing roots remain diagnosable", async (t) => {
  const sandbox = await mkdtemp(join(tmpdir(), "Connected Folder watch root "));
  const root = join(sandbox, "Connected Folder with a long name");
  await mkdir(root);
  t.after(() => rm(sandbox, { recursive: true, force: true }));

  assert.equal(await canonicalConnectedFolderWatchRoot(root), await realpath(root));
  const missing = join(sandbox, "missing");
  assert.equal(await canonicalConnectedFolderWatchRoot(missing), missing);
});

test("a new subscription replaces a failed native watch while other subscribers are still open", (t) => {
  const created: Array<EventEmitter & { close: () => void }> = [];
  const watch = t.mock.method(fs, "watch", () => {
    const handle = Object.assign(new EventEmitter(), { close: t.mock.fn() });
    created.push(handle);
    return handle;
  });
  syncBuiltinESMExports();
  t.after(() => { watch.mock.restore(); syncBuiltinESMExports(); });
  const error = t.mock.fn();
  const listen = () => subscribeFolderChanges("shared root", () => {}, error);
  const index = listen();
  const window = listen();
  t.after(() => { index.close(); window.close(); });
  assert.equal(created.length, 1);
  created[0]!.emit("error", new Error("watch ended"));
  assert.equal(error.mock.callCount(), 2);
  const replacement = listen();
  t.after(replacement.close);
  assert.equal(created.length, 2);
  index.close();
  window.close();
  const nextWindow = listen();
  t.after(nextWindow.close);
  assert.equal(created.length, 2, "the old subscriptions leave the replacement usable");
});
