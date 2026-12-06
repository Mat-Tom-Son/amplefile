import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import feedModule from "../scripts/mac-release-feed.cjs";
import { createGitHubReleases, publishMacRelease, releaseManifestFeedFailures } from "../scripts/mac-release-publication.mjs";
import { assertCompatibleReleaseState } from "../scripts/mac-release-state.mjs";

// The publisher's whole GitHub sequence, driven against a stand-in for
// GitHub that answers the exact `gh` commands the publisher runs.

const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const identity = JSON.parse(readFileSync(join(rootDir, "src", "shared", "product-identity.json"), "utf8"));
const repository = feedModule.macReleaseRepository(identity);
const sourceSlug = "Mat-Tom-Son/amplefile";
const manifestName = "AmpleFile-mac-release-manifest.json";

type FakeAsset = { name: string; size: number; digest: string; content: string };
type FakeRelease = {
  tagName: string; isDraft: boolean; isPrerelease: boolean; title: string; notes: string;
  verifyTag: boolean; target: string | null; assets: FakeAsset[];
};
type FakeRepository = { isPrivate: boolean; tags: Set<string>; releases: FakeRelease[]; latest: string | null; keepsLatest: boolean };

class FakeGitHub {
  readonly repositories = new Map<string, FakeRepository>();
  readonly calls: string[][] = [];
  /** Return the error text a command should fail with, or null to let it run. */
  failure: (args: string[]) => string | null = () => null;
  /** Change a draft as GitHub stored it, to stand in for an upload GitHub got wrong. */
  afterCreate: (release: FakeRelease) => void = () => {};

  constructor() {
    // The source repository serving 0.3.5 as its latest Mac release, with a
    // Linux preview prerelease beside it.
    this.add(feedModule.legacyMacBridge.repository.slug);
    this.seedMacRelease(feedModule.legacyMacBridge.repository.slug, "v0.1.5", sourceSlug);
    this.add(sourceSlug, ["linux-0.3.5"]);
    this.seedMacRelease(sourceSlug, "v0.3.5", sourceSlug);
    this.repository(sourceSlug).releases.push({
      tagName: "linux-0.3.5", isDraft: false, isPrerelease: true, title: "Linux Preview", notes: "", verifyTag: false, target: "main",
      assets: [asset("SHA256SUMS", "linux")],
    });
  }

  add(slug: string, tags: string[] = []): FakeRepository {
    const repository = { isPrivate: false, tags: new Set(tags), releases: [], latest: null, keepsLatest: false };
    this.repositories.set(slug, repository);
    return repository;
  }

  repository(slug: string): FakeRepository {
    const repository = this.repositories.get(slug);
    assert.ok(repository, `unknown repository ${slug}`);
    return repository;
  }

  /** A published Mac release whose manifest says which feed its packaged app checks. */
  seedMacRelease(slug: string, tag: string, feedSlug: string | null): void {
    const [owner, repo] = (feedSlug ?? "/").split("/");
    const repository = this.repository(slug);
    repository.tags.add(tag);
    repository.releases.push({
      tagName: tag, isDraft: false, isPrerelease: false, title: tag, notes: "", verifyTag: false, target: "main",
      assets: feedSlug ? [asset(manifestName, JSON.stringify({ feed: { owner, repo } }))] : [asset("notes.txt", "no manifest")],
    });
    repository.latest = tag;
  }

  release(slug: string, tag: string): FakeRelease | undefined {
    return this.repository(slug).releases.find((release) => release.tagName === tag);
  }

  deleteRelease(slug: string, tag: string): void {
    const repository = this.repository(slug);
    repository.releases = repository.releases.filter((release) => release.tagName !== tag);
  }

  /** The commands that change GitHub, as `<verb> <tag> <repository>`. */
  changes(): string[] {
    return this.calls
      .filter((args) => args[0] === "release" && (args[1] === "create" || args[1] === "edit"))
      .map((args) => `${args[1]} ${args[2]} ${option(args, "--repo")}`);
  }

  readonly run = (args: string[]): { status: number; stdout: string; stderr: string } => {
    this.calls.push(args);
    const failed = this.failure(args);
    if (failed) return { status: 1, stdout: "", stderr: failed };
    try {
      return { status: 0, stdout: this.answer(args), stderr: "" };
    } catch (error) {
      return { status: 1, stdout: "", stderr: (error as Error).message };
    }
  };

  private answer(args: string[]): string {
    const [command, verb] = args;
    if (command === "repo" && verb === "view") {
      const repository = this.repositories.get(args[2]!);
      if (!repository) throw new Error("GraphQL: Could not resolve to a Repository");
      return JSON.stringify({ isPrivate: repository.isPrivate, visibility: repository.isPrivate ? "PRIVATE" : "PUBLIC", url: `https://github.com/${args[2]}` });
    }
    if (command === "api") {
      const match = /^repos\/(.+)\/releases\/latest$/.exec(verb!);
      assert.ok(match, `unexpected api call ${verb}`);
      const repository = this.repository(match[1]!);
      const latest = repository.releases.find((release) => release.tagName === repository.latest && !release.isDraft && !release.isPrerelease);
      if (!latest) throw new Error("gh: Not Found (HTTP 404)");
      return JSON.stringify({ tag_name: latest.tagName, assets: latest.assets.map(({ name }) => ({ name })) });
    }
    assert.equal(command, "release", `unexpected gh command ${args.join(" ")}`);
    const tag = args[2]!;
    const slug = option(args, "--repo");
    const repository = this.repository(slug);
    const existing = repository.releases.find((release) => release.tagName === tag);
    if (verb === "view") {
      if (!existing) throw new Error("release not found");
      return JSON.stringify({
        tagName: existing.tagName, isDraft: existing.isDraft, isPrerelease: existing.isPrerelease,
        url: `https://github.com/${slug}/releases/tag/${tag}`,
        assets: existing.assets.map(({ name, size, digest }) => ({ name, size, digest })),
      });
    }
    if (verb === "download") {
      const found = existing?.assets.find(({ name }) => name === option(args, "--pattern"));
      if (!found) throw new Error("no assets match the file pattern");
      return found.content;
    }
    if (verb === "create") {
      const verifyTag = args.includes("--verify-tag");
      if (verifyTag && !repository.tags.has(tag)) throw new Error(`tag ${tag} doesn't exist in the repo ${slug}, aborting due to --verify-tag flag`);
      if (existing) throw new Error("a release with the same tag name already exists");
      assert.ok(args.includes("--draft"), "the publisher only ever creates drafts");
      repository.releases.push({
        tagName: tag, isDraft: true, isPrerelease: false, title: option(args, "--title"), notes: option(args, "--notes"),
        verifyTag, target: args.includes("--target") ? option(args, "--target") : null,
        assets: args.slice(args.indexOf("--draft") + 1).map((path) => asset(path.split("/").pop()!, readFileSync(path, "utf8"))),
      });
      this.afterCreate(repository.releases.at(-1)!);
      return `https://github.com/${slug}/releases/tag/untagged-draft`;
    }
    if (verb === "edit") {
      assert.deepEqual(args.slice(5), ["--draft=false", "--latest"]);
      if (!existing) throw new Error("release not found");
      existing.isDraft = false;
      // Publishing creates a lightweight tag only where none exists.
      repository.tags.add(tag);
      if (!repository.keepsLatest) repository.latest = tag;
      return "";
    }
    throw new Error(`unexpected gh command ${args.join(" ")}`);
  }
}

function asset(name: string, content: string): FakeAsset {
  return { name, content, size: Buffer.byteLength(content), digest: `sha256:${createHash("sha256").update(content).digest("hex")}` };
}

function option(args: string[], name: string): string {
  return args[args.indexOf(name) + 1]!;
}

/** A built release on disk, and one publisher run against the stand-in. */
function candidate(version: string) {
  const directory = mkdtempSync(join(tmpdir(), "amplefile-publisher-"));
  const files: Record<string, string> = {
    [`AmpleFile-${version}-mac-arm64.zip`]: `zip ${version}`,
    "latest-mac.yml": `version: ${version}\npath: AmpleFile-${version}-mac-arm64.zip\n`,
    [manifestName]: JSON.stringify({ version, feed: { owner: repository.owner, repo: repository.repo } }),
  };
  for (const [name, content] of Object.entries(files)) writeFileSync(join(directory, name), content);
  const events: string[] = [];
  return {
    events,
    cleanup: () => rmSync(directory, { recursive: true, force: true }),
    publish: (github: FakeGitHub, overrides: Record<string, unknown> = {}) => publishMacRelease({
      repository,
      version,
      productName: "AmpleFile",
      arch: "arm64",
      teamId: "464JD5K8DC",
      assets: Object.keys(files).map((name) => ({ name, path: join(directory, name) })),
      github: createGitHubReleases({ run: github.run, manifestName }),
      beforePublic: async () => { events.push(`recheck before ${github.changes().at(-1)}`); },
      afterPublication: async () => { events.push("source tag rechecked"); },
      log: (message: string) => { events.push(message); },
      ...overrides,
    }),
  };
}

test("a release is drafted, verified, rechecked, published as latest, and its tag rechecked", async () => {
  const github = new FakeGitHub();
  github.repository(sourceSlug).tags.add("v0.3.6");
  const release = candidate("0.3.6");
  try {
    assert.deepEqual(await release.publish(github), { url: `https://github.com/${sourceSlug}/releases/tag/v0.3.6` });
    assert.deepEqual(github.changes(), [`create v0.3.6 ${sourceSlug}`, `edit v0.3.6 ${sourceSlug}`]);
    assert.equal(github.repository(sourceSlug).latest, "v0.3.6");
    const published = github.release(sourceSlug, "v0.3.6")!;
    assert.equal(published.verifyTag, true);
    assert.equal(published.target, null);
    assert.deepEqual(release.events.filter((event) => !event.startsWith("Uploading") && !event.startsWith("Published")), [
      `recheck before create v0.3.6 ${sourceSlug}`,
      "source tag rechecked",
    ]);
  } finally {
    release.cleanup();
  }
});

test("a run stopped between drafting and publishing leaves a draft the rerun refuses until it is deleted", async () => {
  const github = new FakeGitHub();
  github.repository(sourceSlug).tags.add("v0.3.6");
  const release = candidate("0.3.6");
  try {
    github.failure = (args) => args[1] === "edit" ? "HTTP 502: Bad Gateway" : null;
    await assert.rejects(release.publish(github), /Could not publish AmpleFile macOS release v0\.3\.6 in Mat-Tom-Son\/amplefile: HTTP 502/);
    assert.equal(github.release(sourceSlug, "v0.3.6")!.isDraft, true);
    assert.equal(github.repository(sourceSlug).latest, "v0.3.5", "a draft is offered to no one");
    github.failure = () => null;
    await assert.rejects(release.publish(github), /Mat-Tom-Son\/amplefile already contains v0\.3\.6 as a draft\. Delete only a failed draft/);
    github.deleteRelease(sourceSlug, "v0.3.6");
    await release.publish(github);
    await assert.rejects(release.publish(github), /already contains v0\.3\.6\. Bump the shared version: a published release is never replaced/);
  } finally {
    release.cleanup();
  }
});

test("nothing becomes public when the source or build changed during upload", async () => {
  const github = new FakeGitHub();
  github.repository(sourceSlug).tags.add("v0.3.6");
  const release = candidate("0.3.6");
  try {
    await assert.rejects(
      release.publish(github, { beforePublic: async () => { throw new Error("Release source changed during upload. The release remains a draft."); } }),
      /The release remains a draft/,
    );
    assert.deepEqual(github.changes(), [`create v0.3.6 ${sourceSlug}`]);
    assert.equal(github.release(sourceSlug, "v0.3.6")!.isDraft, true);
    assert.equal(github.repository(sourceSlug).latest, "v0.3.5");
  } finally {
    release.cleanup();
  }
});

test("a draft is published only when it holds these exact bytes", async () => {
  const release = candidate("0.3.6");
  const tamper = async (change: (zip: FakeAsset, release: FakeRelease) => void, expected: RegExp) => {
    const github = new FakeGitHub();
    github.repository(sourceSlug).tags.add("v0.3.6");
    github.afterCreate = (created) => change(created.assets.find(({ name }) => name.endsWith(".zip"))!, created);
    await assert.rejects(release.publish(github), expected);
    assert.deepEqual(github.changes(), [`create v0.3.6 ${sourceSlug}`], "the draft stays a draft");
  };
  try {
    await tamper((zip) => { zip.digest = `sha256:${"0".repeat(64)}`; }, /AmpleFile-0\.3\.6-mac-arm64\.zip has remote digest sha256:0+ in Mat-Tom-Son\/amplefile; expected sha256:/);
    await tamper((zip) => { zip.size += 1; }, /is \d+ bytes in Mat-Tom-Son\/amplefile but \d+ bytes locally/);
    await tamper((_zip, created) => { created.assets.pop(); }, /in Mat-Tom-Son\/amplefile is missing AmpleFile-mac-release-manifest\.json/);
  } finally {
    release.cleanup();
  }
});

test("a changed draft or a newer latest release during final verification leaves the candidate private", async t => {
  const release = candidate("0.3.6");
  t.after(release.cleanup);
  for (const change of ["bytes", "extra asset", "latest"]) {
    const github = new FakeGitHub();
    github.repository(sourceSlug).tags.add("v0.3.6");
    const beforePublic = () => {
      const draft = github.release(sourceSlug, "v0.3.6")!;
      if (change === "bytes") draft.assets[0]!.digest = "sha256:changed";
      if (change === "extra asset") draft.assets.push(asset("extra.zip", "unexpected"));
      if (change === "latest") github.seedMacRelease(sourceSlug, "v0.3.7", sourceSlug);
    };
    await assert.rejects(release.publish(github, { beforePublic }), /remote digest|unexpected asset|not higher/);
    assert.equal(github.release(sourceSlug, "v0.3.6")!.isDraft, true, change);
  }
});

test("the source repository must already hold the tag, and a private or missing feed is refused", async () => {
  const github = new FakeGitHub();
  const release = candidate("0.3.6");
  try {
    await assert.rejects(release.publish(github), /Could not create draft AmpleFile macOS release v0\.3\.6 in Mat-Tom-Son\/amplefile: tag v0\.3\.6 doesn't exist/);
    assert.equal(github.release(sourceSlug, "v0.3.6"), undefined);
    assert.ok(!github.repository(sourceSlug).tags.has("v0.3.6"), "the publisher does not create the source tag");

    github.repository(sourceSlug).isPrivate = true;
    await assert.rejects(release.publish(github), /Mat-Tom-Son\/amplefile must be public so installed AmpleFile apps can update/);
    github.repositories.delete(sourceSlug);
    await assert.rejects(release.publish(github), /Mac release feed Mat-Tom-Son\/amplefile was not found/);
  } finally {
    release.cleanup();
  }
});

test("publishing requires the public bridge to direct older installs to the source repository", async t => {
  const github = new FakeGitHub();
  const legacy = feedModule.legacyMacBridge.repository.slug;
  github.repository(sourceSlug).tags.add("v0.3.6");
  const release = candidate("0.3.6");
  t.after(release.cleanup);
  github.seedMacRelease(legacy, "v0.1.4", legacy);
  await assert.rejects(release.publish(github), /Restore the bridge/);
  assert.deepEqual(github.changes(), []);
  github.repository(legacy).latest = "v0.1.5";
  github.afterCreate = () => {
    github.deleteRelease(legacy, "v0.1.5");
    github.seedMacRelease(legacy, "v0.1.5", legacy);
  };
  await assert.rejects(release.publish(github), /Restore the bridge/);
  assert.equal(github.release(sourceSlug, "v0.3.6")?.isDraft, true);
});

test("a latest release that is not a Mac release, or not lower, stops the run before anything is uploaded", async () => {
  const github = new FakeGitHub();
  github.repository(sourceSlug).tags.add("v0.3.6").add("v0.3.5");
  const linux = github.release(sourceSlug, "linux-0.3.5")!;
  linux.isPrerelease = false;
  github.repository(sourceSlug).latest = "linux-0.3.5";
  const release = candidate("0.3.6");
  const stale = candidate("0.3.5");
  try {
    await assert.rejects(release.publish(github), /serves linux-0\.3\.5 as its latest release, and it is not an AmpleFile Mac release/);
    github.repository(sourceSlug).latest = "v0.3.5";
    github.deleteRelease(sourceSlug, "v0.3.5");
    github.seedMacRelease(sourceSlug, "v0.3.5", null);
    await assert.rejects(release.publish(github), /serves v0\.3\.5 as its latest release, and it is not an AmpleFile Mac release/, "a release without a manifest");
    github.deleteRelease(sourceSlug, "v0.3.5");
    github.seedMacRelease(sourceSlug, "v0.3.4", sourceSlug);
    github.repository(sourceSlug).tags.add("v0.3.5");
    await stale.publish(github);
    await assert.rejects(release.publish(github, { version: "0.3.5-rc.1" }), /v0\.3\.5-rc\.1 is not higher than v0\.3\.5/);
    assert.deepEqual(github.changes(), [`create v0.3.5 ${sourceSlug}`, `edit v0.3.5 ${sourceSlug}`], "the refusals changed nothing");
  } finally {
    release.cleanup();
    stale.cleanup();
  }
});

test("a release GitHub does not serve as latest fails the run that published it", async () => {
  const github = new FakeGitHub();
  github.repository(sourceSlug).tags.add("v0.3.6");
  github.repository(sourceSlug).keepsLatest = true;
  const release = candidate("0.3.6");
  try {
    await assert.rejects(
      release.publish(github),
      /Mat-Tom-Son\/amplefile serves v0\.3\.5 as its latest release, not v0\.3\.6\. Installed copies will not be offered v0\.3\.6 until it is marked latest \(gh release edit v0\.3\.6 --repo Mat-Tom-Son\/amplefile --latest\)/,
    );
    assert.ok(!release.events.includes("source tag rechecked"));
  } finally {
    release.cleanup();
  }
});

test("a failed lookup of the existing release stops the run before anything is uploaded", async () => {
  const github = new FakeGitHub();
  github.repository(sourceSlug).tags.add("v0.3.6");
  github.failure = (args) => args[0] === "release" && args[1] === "view" ? "HTTP 503: Service Unavailable" : null;
  const release = candidate("0.3.6");
  try {
    await assert.rejects(release.publish(github), /Could not tell whether Mat-Tom-Son\/amplefile already has a release for v0\.3\.6: HTTP 503/);
    assert.deepEqual(github.changes(), []);
  } finally {
    release.cleanup();
  }
});

test("the strict verifier and the publisher refuse a manifest built for another feed", () => {
  assert.deepEqual(releaseManifestFeedFailures({ feed: { owner: "Mat-Tom-Son", repo: "amplefile" } }, repository), []);
  for (const manifest of [{ feed: { owner: "Mat-Tom-Son", repo: "amplefile-mac-releases" } }, {}]) {
    assert.deepEqual(releaseManifestFeedFailures(manifest, repository), ["Release manifest feed does not match the embedded Mac feed."]);
  }
});

test("a checkpoint built for one feed cannot be resumed or published for another", () => {
  const descriptor = (feedRepo: string) => ({
    productName: "AmpleFile", version: "0.3.6", arch: "arm64", mode: "release", nodeVersion: "v24.0.0",
    signIdentity: "Developer ID Application: Example (TEAMID)", teamId: "TEAMID",
    feedOwner: "Mat-Tom-Son", feedRepo,
  });
  const fingerprint = "a".repeat(64);
  const current = descriptor("amplefile");
  const saved = { descriptor: current, fingerprint };
  assertCompatibleReleaseState(saved, current, fingerprint);
  assert.throws(
    () => assertCompatibleReleaseState({ descriptor: descriptor("amplefile-mac-releases"), fingerprint }, current, fingerprint),
    /belongs to release 0\.3\.6 arm64 checking Mat-Tom-Son\/amplefile-mac-releases, not release 0\.3\.6 arm64 checking Mat-Tom-Son\/amplefile \(it differs in feedRepo\)\. Run a fresh release build/,
  );
  assert.throws(
    () => assertCompatibleReleaseState(saved, { ...current, nodeVersion: "v24.1.0" }, fingerprint),
    /\(it differs in nodeVersion\)/,
    "two descriptions that read the same still say what differs",
  );
});
