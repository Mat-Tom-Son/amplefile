import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

for (const [name, path, marker] of [
  ["tools per Chat and quiet startup", "./fixtures/computer-control/computer-native.mts", "PASS computer wrapper"],
  ["unsupported hosts never enter native setup", "./fixtures/computer-control/computer-unsupported.mts", "PASS computer wrapper"],
]) test(`Computer Control: ${name}`, { timeout: 45_000 }, async () => {
  const child = spawn(process.execPath, ["--import", "tsx", fileURLToPath(new URL(path, import.meta.url))], { stdio: ["ignore", "pipe", "pipe"] });
  let output = "";
  child.stdout.on("data", (chunk: Buffer) => { output += chunk.toString(); });
  child.stderr.on("data", (chunk: Buffer) => { output += chunk.toString(); });
  const timer = setTimeout(() => child.kill("SIGKILL"), 40_000);
  const code = await new Promise<number | null>((resolve, reject) => { child.once("error", reject); child.once("close", resolve); });
  clearTimeout(timer);
  assert.equal(code, 0, output);
  assert.ok(output.includes(marker), output);
});
