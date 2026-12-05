import assert from "node:assert/strict";
import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { createPackage } from "@electron/asar";
import { verifyPackagedPiRecovery, verifyPackagedPiIdentity, verifyPackagedReviewedPatches } from "../scripts/verify-packaged-native-tools.mjs";

async function copyReviewedParser(source: string, packageName: string) {
  const manifest = JSON.parse(await readFile(new URL("../patches/included-tools/manifest.json", import.meta.url), "utf8"));
  const entry = manifest.find((item: { package: string }) => item.package === packageName);
  for (const relative of ["package.json", ...entry.files.map((file: { path: string }) => file.path)]) {
    const path = join(source, "node_modules", packageName, relative);
    await mkdir(dirname(path), { recursive: true });
    await copyFile(new URL(`../node_modules/${packageName}/${relative}`, import.meta.url), path);
  }
}

test("packaged Pi AI rejects missing or replaced OAuth and reasoning runtime bytes", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-packaged-pi-identity-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  for (const state of ["reviewed", "missing", "replaced", "missing-reasoning"]) {
    const source = join(root, state), archive = join(root, `${state}.asar`);
    await mkdir(source); await copyReviewedParser(source, "@earendil-works/pi-ai");
    const path = join(source, "node_modules/@earendil-works/pi-ai/dist/auth/oauth/openai-chatgpt.js");
    if (state === "missing") await rm(path);
    if (state === "replaced") await writeFile(path, "export {};\n");
    if (state === "missing-reasoning") await rm(join(source, "node_modules/@earendil-works/pi-ai/dist/api/openai-codex-responses.js"));
    await createPackage(source, archive);
    if (state === "reviewed") assert.match(await verifyPackagedPiIdentity(archive), /PASS packaged Pi identity/);
    else await assert.rejects(() => verifyPackagedPiIdentity(archive), /Packaged Pi identity verification failed/);
  }
});

test("packaged Pi recovery accepts pruned declarations and refuses unpatched or missing runtime bytes", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-packaged-pi-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  for (const state of ["reviewed", "unpatched", "missing-session", "missing-exports", "replaced-exports"]) {
    const source = join(root, state), archive = join(root, `${state}.asar`);
    await mkdir(source); await copyReviewedParser(source, "@earendil-works/pi-coding-agent");
    // Match the real Electron Builder dependency payload, which excludes .d.ts.
    await rm(join(source, "node_modules/@earendil-works/pi-coding-agent/dist/index.d.ts"));
    if (state === "unpatched") {
      const path = join(source, "node_modules/@earendil-works/pi-coding-agent/dist/core/agent-session.js");
      const current = await readFile(path, "utf8");
      await writeFile(path, current.replace("isBeforeCompaction(assistantMessage)", "false"));
    }
    if (state === "missing-session") await rm(join(source, "node_modules/@earendil-works/pi-coding-agent/dist/core/agent-session.js"));
    if (state === "missing-exports") await rm(join(source, "node_modules/@earendil-works/pi-coding-agent/dist/index.js"));
    if (state === "replaced-exports") await writeFile(join(source, "node_modules/@earendil-works/pi-coding-agent/dist/index.js"), "export {};\n");
    await createPackage(source, archive);
    if (state === "reviewed") assert.match(await verifyPackagedPiRecovery(archive), /PASS packaged Pi 1\.6\.0/);
    else await assert.rejects(() => verifyPackagedPiRecovery(archive), /Packaged Pi recovery verification failed/);
  }
});

test("every platform's package is checked for the reviewed Pi bytes, Linux included", async t => {
  const root = await mkdtemp(join(tmpdir(), "amplefile-packaged-reviewed-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  for (const state of ["reviewed", "unpatched-pi-ai"]) {
    const source = join(root, state), archive = join(root, `${state}.asar`);
    await mkdir(source);
    for (const name of ["@earendil-works/pi-coding-agent", "@earendil-works/pi-ai"]) await copyReviewedParser(source, name);
    if (state === "unpatched-pi-ai") await writeFile(join(source, "node_modules/@earendil-works/pi-ai/dist/api/openai-codex-responses.js"), "export {};\n");
    await createPackage(source, archive);
    if (state === "reviewed") assert.equal((await verifyPackagedReviewedPatches(archive)).length, 2);
    else await assert.rejects(() => verifyPackagedReviewedPatches(archive), /Packaged Pi identity verification failed/);
  }
  // The afterPack hook checks them before its Mac-only steps, so a Linux package cannot skip them.
  const hook = await readFile(new URL("../scripts/sign-computer-helper.cjs", import.meta.url), "utf8");
  assert.match(hook, /verifyPackagedReviewedPatches\(join\(resources, "app\.asar"\)\)[\s\S]*?if \(context\.electronPlatformName !== "darwin"\) return;/);
});
