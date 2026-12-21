import { execFileSync } from "node:child_process";
import { mkdir, mkdtemp, realpath, rm, stat } from "node:fs/promises";
import { join } from "node:path";
import { nativeEnvironment, root, tool } from "./config.mjs";

if (process.platform !== "darwin" || process.arch !== "arm64") throw new Error("Native Mac verification requires Apple silicon.");
const env = nativeEnvironment("development");
// The Darwin Unix socket limit is 104 bytes. Avoid the long, symlinked
// per-user TMPDIR for the host, CLI and profile recovery tests.
const scratch = await mkdtemp(join(await realpath("/tmp"), "af-check-"));
const mount = join(scratch, "volume");
const image = join(scratch, "cross-volume.dmg");
const mounted = async () => (await stat(mount)).dev !== (await stat(scratch)).dev;
await mkdir(mount);
try {
  env.TMPDIR = scratch;
  const cargo = (...args) => execFileSync("cargo", args, { cwd: root, env, stdio: "inherit" });
  const locked = ["--locked", "--offline", "-j", "3"];
  // Cargo need not cache either GPUI archive when both crates come from the checkout.
  console.log(tool("python3", ["-I", "scripts/check-gpui-vendor.py", "--from-tree"], { env }));
  cargo("fmt", "--all", "--check");
  cargo("check", "--workspace", "--all-targets", ...locked);
  // Test recovery and moves across a real filesystem boundary. Never ask
  // contributors to choose a user volume or silently skip these tests.
  tool("/usr/bin/hdiutil", ["create", "-size", "256m", "-fs", "APFS", "-volname", "AmpleFile Tests", image], { env });
  tool("/usr/bin/hdiutil", ["attach", "-nobrowse", "-mountpoint", mount, image], { env });
  if (!await mounted()) throw new Error("The cross-volume fixture did not mount.");
  env.AMPLEFILE_TEST_SECOND_VOLUME = await mkdtemp(join(mount, "fixtures-"));
  cargo("test", "--workspace", "--no-fail-fast", ...locked);
  cargo("test", "-p", "amplefile-host", "--example", "local_macos", ...locked);
  // Reuse only our disposable image to exercise the same mount flag as a
  // downloaded, read-only DMG. chmod alone would test app permissions.
  delete env.AMPLEFILE_TEST_SECOND_VOLUME;
  tool("/usr/bin/hdiutil", ["detach", mount], { env });
  tool("/usr/bin/hdiutil", ["attach", "-nobrowse", "-readonly", "-mountpoint", mount, image], { env });
  if (!await mounted()) throw new Error("The read-only update fixture did not mount.");
  env.AMPLEFILE_TEST_READ_ONLY_VOLUME = mount;
  cargo("test", "-p", "amplefile-platform", "--lib", ...locked,
    "mac_update::tests::updater_detects_a_read_only_disk_image", "--", "--ignored", "--exact");
} finally {
  if (await mounted()) tool("/usr/bin/hdiutil", ["detach", mount], { env });
  await rm(scratch, { recursive: true, force: true });
}
