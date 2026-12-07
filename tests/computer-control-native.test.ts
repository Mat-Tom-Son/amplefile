import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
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

test("Computer Control withholds text until it can classify a control", { skip: process.platform !== "darwin" }, async t => {
  const cache = await mkdtemp(join(tmpdir(), "amplefile-ax-contract-"));
  t.after(() => rm(cache, { recursive: true, force: true }));
  const contract = await readFile(new URL("../native/computer-control/accessibility_contract.swift", import.meta.url), "utf8");
  const cases = `
    let field = AXTextRead.string("AXTextField")
    for (role, subrole) in [(field, AXTextRead(status: .cannotComplete, value: nil)),
                            (field, AXTextRead(status: .success, value: NSNumber(value: 1))),
                            (field, AXTextRead(status: .notImplemented, value: nil)), (.unknown, .empty), (.empty, .empty),
                            (field, .string("AXSecureTextField")), (.string("AXSecureTextField"), .empty)] {
        precondition(axControlText(role: role, subrole: subrole) {
            fatalError("A protected value was requested")
        }.stringValue == nil)
    }
    precondition(axControlText(role: field, subrole: .empty) { .string("visible") }.stringValue == "visible")
  `;
  const result = spawnSync("xcrun", ["swift", "-module-cache-path", cache, "-"], { input: contract + cases, encoding: "utf8", timeout: 45_000 });
  assert.equal(result.status, 0, result.stderr || result.error?.message);
});
