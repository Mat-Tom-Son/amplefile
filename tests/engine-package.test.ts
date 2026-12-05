import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { enginePackageDigest } from "../scripts/engine-package.mjs";

test("a built engine folder is identified by every file in it but the Node that signing rewrites", async t => {
  const folder = await mkdtemp(join(tmpdir(), "amplefile-engine-package-"));
  t.after(() => rm(folder, { recursive: true, force: true }));
  await mkdir(join(folder, "chunks"));
  await writeFile(join(folder, "bin.mjs"), "one");
  await writeFile(join(folder, "chunks", "a.mjs"), "two");
  await writeFile(join(folder, "node"), "as downloaded");
  const built = enginePackageDigest(folder);

  await writeFile(join(folder, "node"), "as signed");
  assert.equal(enginePackageDigest(folder), built);

  await writeFile(join(folder, "chunks", "a.mjs"), "changed");
  const changed = enginePackageDigest(folder);
  assert.notEqual(changed, built);

  await writeFile(join(folder, "chunks", "a.mjs"), "two");
  await writeFile(join(folder, "extra.mjs"), "");
  assert.notEqual(enginePackageDigest(folder), built);
  await rm(join(folder, "extra.mjs"));
  assert.equal(enginePackageDigest(folder), built);
});
