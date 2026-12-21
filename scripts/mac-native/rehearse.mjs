import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, realpathSync } from "node:fs";
import { copyFile, cp, mkdir, mkdtemp, rm, stat, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { pathToFileURL } from "node:url";
import { json, macTarget, nativeEnvironment, root, tool } from "./config.mjs";
import { verifyNativeApp } from "./verify.mjs";

// Exercise the exact bridge and staged frameworks in an independent windowless
// app. No public feed, production ID, real profile or signing key is involved.
if (process.platform !== "darwin" || process.arch !== "arm64") throw new Error("Use an Apple-silicon Mac.");
const target = macTarget("smoke");
await verifyNativeApp(target);
const scratch = await mkdtemp("/private/tmp/af-installer-");
const env = { ...nativeEnvironment("development"), TMPDIR: scratch };
const frameworks = join(target.app, "Contents/Frameworks");
const program = join(scratch, "installer-fixture");

function sign(app) {
  tool("/usr/bin/codesign", ["--force", "--sign", "-", "--timestamp=none", app], { env });
  tool("/usr/bin/codesign", ["--verify", "--deep", "--strict", app], { env });
}

async function exercise(scenario) {
  const name = `UpdateProbe${randomUUID().replaceAll("-", "")}`;
  const identifier = `org.amplefile.qualify.${name}`;
  const label = `${identifier}.ShipIt`;
  const cache = join(homedir(), "Library/Caches", label);
  const base = join(scratch, `${scenario} # 測試`);
  const app = join(base, `${name}.app`);
  const executable = join(app, "Contents/MacOS", name);
  const archive = join(base, "local.zip");
  const replace = scenario === "same";
  const version = replace ? "1.0.0" : "1.0.1";
  const plist = {
    CFBundleIdentifier: identifier, CFBundleName: name, CFBundleExecutable: name,
    CFBundlePackageType: "APPL", LSUIElement: true, CFBundleVersion: "1.0.0", CFBundleShortVersionString: "1.0.0",
  };
  const putPlist = async (bundle, info) => {
    const path = join(bundle, "Contents/Info.plist");
    await writeFile(path, JSON.stringify(info));
    tool("/usr/bin/plutil", ["-convert", "xml1", path], { env });
  };
  const job = () => spawnSync("/bin/launchctl", ["list", label], { env, encoding: "utf8", timeout: 10_000 });
  assert(!existsSync(cache) && job().status !== 0, "Expected a fresh fixture identity.");
  await mkdir(join(app, "Contents/MacOS"), { recursive: true });
  await copyFile(program, executable);
  await cp(frameworks, join(app, "Contents/Frameworks"), { recursive: true, verbatimSymlinks: true });
  await putPlist(app, plist);
  sign(app);
  let source = app;
  if (replace) {
    // A matching ad hoc signature requires identical content. Only the fixture
    // requests this reinstall. The Rust app rejects equal versions.
    await writeFile(join(base, "confirm"), "");
  } else {
    source = join(base, "different", `${name}.app`);
    await cp(app, source, { recursive: true, verbatimSymlinks: true });
    await putPlist(source, { ...plist, CFBundleVersion: version, CFBundleShortVersionString: version });
    sign(source);
  }
  tool("/usr/bin/ditto", ["-c", "-k", "--keepParent", source, archive], { env });
  if (!replace) await rm(source, { recursive: true });
  await writeFile(join(base, "request.json"), JSON.stringify({ url: pathToFileURL(archive), name: version }));

  try {
    const run = spawnSync(executable, [], { cwd: base, env, encoding: "utf8", timeout: 60_000 });
    assert.equal(run.status, 0, run.error?.message ?? run.stderr);
    const start = json(join(base, "started"));
    assert.equal(start.bundle, identifier);
    if (replace) {
      const relaunch = join(base, "relaunched");
      assert(existsSync(join(base, "ready")), run.stderr);
      for (let i = 0; i < 300 && !existsSync(relaunch); i++) await delay(100);
      const next = json(relaunch);
      assert.equal(next.bundle, identifier);
      assert.equal(next.version, start.version);
      assert.notEqual(next.pid, start.pid);
      assert.notEqual(next.inode, start.inode);
      assert.equal((await stat(app)).ino, next.inode);
    } else {
      assert(existsSync(join(base, "rejected")), run.stderr);
      assert.match(run.stderr, /SQRLCodeSignatureErrorDomain/, "Expected rejection by the signing requirement.");
      assert(!existsSync(join(base, "ready")));
      assert.equal((await stat(app)).ino, start.inode);
    }
    for (const flag of ["unexpected", "timeout", "invalid"]) assert(!existsSync(join(base, flag)), flag);
    tool("/usr/bin/codesign", ["--verify", "--deep", "--strict", app], { env });
    console.log(replace ? "Verified local bundle replacement and relaunch." : "Rejected a differently signed update.");
  } finally {
    // ShipIt registers a per-user helper. Retire only this run's unique job.
    const loaded = job();
    if (loaded.status === 0) {
      const path = loaded.stdout.match(/"Program" = "([^"]+)";/)?.[1];
      assert(path && realpathSync(path) === realpathSync(join(app, "Contents/Frameworks/Squirrel.framework/Resources/ShipIt")));
      tool("/bin/launchctl", ["remove", label], { env });
    }
    await rm(cache, { recursive: true, force: true });
  }
}

try {
  tool("/usr/bin/xcrun", [
    "clang", "-fobjc-arc", "-fblocks", "-framework", "AppKit", "-Wall", "-Werror", "-mmacosx-version-min=14.0",
    "-Wl,-rpath,@executable_path/../Frameworks", join(root, "crates/amplefile-platform/src/mac_update/installer.m"),
    join(root, "scripts/mac-native/installer-fixture.m"), "-o", program,
  ], { env });
  await exercise("different");
  await exercise("same");
} finally {
  await rm(scratch, { recursive: true, force: true });
}
