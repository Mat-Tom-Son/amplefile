import { spawnSync } from "node:child_process";
import { strict as assert } from "node:assert";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const python = "/usr/bin/python3";
const hasGio = process.platform === "linux" && spawnSync(python, ["-c", "from gi.repository import Gio"]).status === 0;
test("Linux picker preserves portal preferences and validates selections", { skip: !hasGio }, () => {
  const tests = fileURLToPath(new URL("./linux-file-picker/model_test.py", import.meta.url));
  const run = spawnSync(python, ["-B", tests], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
});
