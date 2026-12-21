import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { type TestContext } from "node:test";
import { inspectNativeApp } from "../scripts/mac-native/verify.mjs";
import {
  assertArtifactReceipt,
  assertCompatibleReleaseState,
  captureArtifactReceipt,
  computeReleaseFingerprint,
  nextIncompleteStage,
  readReleaseState,
  releaseArtifactPaths,
  releaseStatePath,
  summarizeReleaseState,
  validateResumeCheckpoint,
  writeReleaseState,
} from "../scripts/mac-release-state.mjs";
import { assertPublishableMacState } from "../scripts/mac-publication-state.mjs";

const descriptor = {
  productName: "AmpleFile",
  version: "0.1.1",
  arch: "arm64",
  mode: "release",
  nodeVersion: "v24.0.0",
  signIdentity: "Developer ID Application: Example (TEAMID)",
  teamId: "TEAMID",
  feedOwner: "Example",
  feedRepo: "amplefile",
};
const fingerprint = "a".repeat(64);

test("macOS release checkpoints are atomic, staged, and source-bound", async () => {
  const directory = await mkdtemp(join(tmpdir(), "amplefile-release-state-"));
  const path = join(directory, "state.json");
  try {
    const state = await writeReleaseState(path, {
      productName: "AmpleFile",
      descriptor,
      fingerprint,
      startedAt: "2026-08-01T00:00:00.000Z",
      stages: {
        prepare: {
          startedAt: "2026-08-01T00:00:00.000Z",
          completedAt: "2026-08-01T00:00:14.000Z",
          durationMs: 14_000,
        },
      },
    });
    const loaded = await readReleaseState(path);
    assert.deepEqual(loaded, state);
    assert.equal(nextIncompleteStage(loaded), "package");
    assertCompatibleReleaseState(loaded, descriptor, fingerprint);
    assert.throws(
      () => assertCompatibleReleaseState(loaded, { ...descriptor, version: "0.1.2" }, fingerprint),
      /not release 0\.1\.2 arm64/,
    );
    assert.throws(
      () => assertCompatibleReleaseState(loaded, descriptor, "changed"),
      /Release inputs changed/,
    );
    assert.doesNotMatch(summarizeReleaseState(loaded, false).join("\n"), /next|Resume at/);
    assert.match(summarizeReleaseState(loaded, true).join("\n"), /done  prepare \(14s\)[\s\S]*next  package/);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});

test("artifact receipts reject changed bytes instead of resuming unsafe output", async () => {
  const directory = await mkdtemp(join(tmpdir(), "amplefile-release-receipt-"));
  try {
    const artifact = join(directory, "candidate.zip");
    await writeFile(artifact, "accepted artifact", "utf8");
    const receipt = await captureArtifactReceipt(directory, ["candidate.zip"]);
    await assertArtifactReceipt(directory, receipt);
    await writeFile(artifact, "different artifact", "utf8");
    await assert.rejects(assertArtifactReceipt(directory, receipt), /changed (?:size|contents)/);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});

async function checkpointFixture(t: TestContext) {
  const root = await mkdtemp(join(tmpdir(), "amplefile-checkpoint-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  await mkdir(join(root, "out/builder"), { recursive: true });
  const paths = releaseArtifactPaths(descriptor);
  const write = (path: string, value = path) => writeFile(join(root, path), value);
  for (const path of paths.verified) await write(path);
  const done = { completedAt: "2026-08-01T00:00:01.000Z" };
  const prepared = { prepare: done };
  const packaged = { ...prepared, package: {
    ...done,
    stableReceipt: await captureArtifactReceipt(root, paths.stable),
    preFinalizeReceipt: await captureArtifactReceipt(root, paths.finalized),
  } };
  const finalizing = { ...packaged, "packaged-assets": done };
  const finalized = { ...finalizing, finalize: { ...done, receipt: await captureArtifactReceipt(root, paths.finalized) } };
  const manifested = { ...finalized, manifest: { ...done, receipt: await captureArtifactReceipt(root, paths.manifest) } };
  const verified = { ...manifested, verify: { ...done, receipt: await captureArtifactReceipt(root, paths.verified) } };
  const check = (stages: object, checks = {}) => validateResumeCheckpoint(root, { descriptor, stages }, {
    verifyApp() {},
    verifyInterruptedDmg() { assert.fail("Unexpected DMG signature fallback"); },
    ...checks,
  });
  return { root, paths, write, check, prepared, packaged, finalizing, finalized, manifested, verified };
}

test("status and resume require the packaged app and the exact assets of each completed stage", async t => {
  const { root, paths, write, check, prepared, packaged, finalized, manifested, verified } = await checkpointFixture(t);
  const verifyApp = () => inspectNativeApp({ app: join(root, "missing.app"), channel: "distribution" }, undefined, {
    signer: { signer: descriptor.signIdentity, team: descriptor.teamId },
  });
  await assert.rejects(check({}), /preparation/);
  await check(prepared, { verifyApp });
  await assert.rejects(check(packaged, { verifyApp }), /Missing packaged application/);
  await check(verified);
  const state = { productName: descriptor.productName, descriptor, fingerprint, stages: verified };
  assert.match(summarizeReleaseState(state, true).join("\n"), /recorded artifacts match/);
  assert.doesNotMatch(summarizeReleaseState(state, false).join("\n"), /publication|artifacts match|Resume at/);
  const receipt = { ...verified.verify.receipt };
  delete receipt[paths.dmg];
  await assert.rejects(check({ ...verified, verify: { ...verified.verify, receipt } }), /incomplete/);
  await write(paths.manifest[0], paths.manifest[0].toUpperCase());
  await check(finalized);
  await assert.rejects(check(manifested), /changed contents/);
  await assert.rejects(check(verified), /changed contents/);
  await write(paths.manifest[0]);
  await rm(join(root, "out/builder/SHA256SUMS-mac.txt"));
  await check(manifested);
  await assert.rejects(check(verified), /Missing.*SHA256SUMS/);
});

test("only interrupted finalization can resume with a changed DMG bearing the configured signature", async t => {
  const { root, paths, write, check, packaged, finalizing, finalized } = await checkpointFixture(t);
  const verifyInterruptedDmg = t.mock.fn((path: string) => assert.equal(path, join(root, paths.dmg)));
  await check(finalizing);
  await write(paths.dmg, "signed image");
  await assert.rejects(check(packaged), /changed size/);
  await assert.rejects(check(finalized), /changed size/);
  await assert.rejects(check(finalizing, { verifyInterruptedDmg() { throw new Error("Wrong signer"); } }), /Wrong signer/);
  await check(finalizing, { verifyInterruptedDmg });
  assert.equal(verifyInterruptedDmg.mock.callCount(), 1);
  await write(paths.stable[0], "changed ZIP");
  await assert.rejects(check(finalizing), /changed size/);
  await write(paths.stable[0]);
  await rm(join(root, "out/builder/latest-mac.yml"));
  await assert.rejects(check(finalizing), /Missing.*latest-mac/);
});

test("release state rejects out-of-order stages that could skip verification", async () => {
  const directory = await mkdtemp(join(tmpdir(), "amplefile-release-order-"));
  const path = join(directory, "state.json");
  try {
    await writeFile(path, `${JSON.stringify({
      schemaVersion: 1,
      productName: "AmpleFile",
      descriptor,
      fingerprint,
      stages: {
        prepare: { completedAt: "2026-08-01T00:00:01.000Z" },
        verify: { completedAt: "2026-08-01T00:00:02.000Z" },
      },
    })}\n`, "utf8");
    await assert.rejects(readReleaseState(path), /Out-of-order macOS release stages/);
    await writeReleaseState(path, {
      productName: descriptor.productName, descriptor, fingerprint, stages: { prepare: { completedAt: "" } },
    });
    await assert.rejects(readReleaseState(path), /Malformed macOS release stage prepare/);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});

test("direct publication requires a complete checkpoint bound to current source and every asset", async () => {
  const directory = await mkdtemp(join(tmpdir(), "amplefile-publication-state-"));
  try {
    await mkdir(join(directory, "out", "builder"), { recursive: true });
    await writeFile(join(directory, "package.json"), JSON.stringify({ version: descriptor.version }));
    const assets = ["candidate.zip", "latest-mac.yml"];
    for (const asset of assets) await writeFile(join(directory, "out", "builder", asset), asset);
    const receipt = await captureArtifactReceipt(directory, assets.map((name) => `out/builder/${name}`));
    const state = {
      productName: descriptor.productName,
      descriptor,
      fingerprint: await computeReleaseFingerprint(directory, descriptor),
      stages: Object.fromEntries(["prepare", "package", "packaged-assets", "finalize", "manifest", "verify"].map((stage) => [stage, {
        completedAt: "2026-09-25T00:00:00.000Z", ...(stage === "verify" ? { receipt } : {}),
      }])),
    };
    const path = releaseStatePath(directory, descriptor.productName);
    await assert.rejects(assertPublishableMacState(directory, descriptor, assets), /complete signed release checkpoint/);
    await writeReleaseState(path, { ...state, stages: { prepare: state.stages.prepare } });
    await assert.rejects(assertPublishableMacState(directory, descriptor, assets), /complete signed release checkpoint/);
    await writeReleaseState(path, state);
    await assertPublishableMacState(directory, descriptor, assets);
    await assert.rejects(assertPublishableMacState(directory, descriptor, [...assets, "absent.dmg"]), /every publication artifact/);
    await assert.rejects(assertPublishableMacState(directory, descriptor, [assets[0]!]), /every publication artifact/);
    await writeFile(join(directory, "package.json"), JSON.stringify({ version: descriptor.version, changed: true }));
    await assert.rejects(assertPublishableMacState(directory, descriptor, assets), /Release inputs changed/);
    await writeFile(join(directory, "package.json"), JSON.stringify({ version: descriptor.version }));
    await writeFile(join(directory, "out", "builder", assets[0]!), "tampered byte");
    await assert.rejects(assertPublishableMacState(directory, descriptor, assets), /changed (size|contents)/);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});
