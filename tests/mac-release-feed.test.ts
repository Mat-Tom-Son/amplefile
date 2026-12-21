import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import feedModule from "../scripts/mac-release-feed.cjs";
import {
  assertFeedContinuity,
  assertTagFree,
  compareReleaseVersions,
  releaseCreateArguments,
} from "../scripts/mac-release-publication.mjs";
import { readPublicUpdateFeed } from "../scripts/verify-mac-feed.mjs";

const { macReleaseRepository } = feedModule;
const rootDir = resolve(fileURLToPath(new URL("..", import.meta.url)));
const identity = JSON.parse(read("src/shared/product-identity.json"));
const sourceSlug = "Mat-Tom-Son/amplefile";
const source = macReleaseRepository(identity);

test("the Mac feed and the publication target are the source repository", () => {
  assert.equal(source.slug, sourceSlug);
  assert.equal(identity.macUpdateFeedStage, "source-repository");
  for (const macUpdateFeedStage of ["bridge", "legacy", "", undefined]) {
    assert.throws(() => macReleaseRepository({ ...identity, macUpdateFeedStage }), /feed stage/);
  }
  assert.throws(() => macReleaseRepository({ ...identity, sourceRepositoryName: "amplefile-mac-releases" }), /feed stage/);
  assert.throws(() => macReleaseRepository({ sourceRepositoryOwner: "Mat-Tom-Son", sourceRepositoryName: "bad repo" }), /Invalid GitHub repository/);
});

test("the builder writes the source repository into the app as its only feed", () => {
  const require = createRequire(import.meta.url);
  const builderPath = join(rootDir, "electron-builder.desktop.cjs");
  delete require.cache[require.resolve(builderPath)];
  try {
    assert.deepEqual(require(builderPath).publish, [{ provider: "github", owner: "Mat-Tom-Son", repo: "amplefile", releaseType: "release" }]);
  } finally {
    delete require.cache[require.resolve(builderPath)];
  }
});

test("the publisher refuses a release installed copies would not be offered", () => {
  const mac = (tag: string) => ({ tag, feed: { owner: "Mat-Tom-Son", repo: "amplefile" } });
  assertFeedContinuity({ repository: source, version: "0.3.6", latest: mac("v0.3.5") });
  assertFeedContinuity({ repository: source, version: "0.1.0", latest: null });
  assert.throws(
    () => assertFeedContinuity({ repository: source, version: "0.3.6", latest: { tag: "linux-0.3.5", feed: null } }),
    /serves linux-0\.3\.5 as its latest release.*mark it latest again \(gh release edit v<version> --repo Mat-Tom-Son\/amplefile --latest\); otherwise make linux-0\.3\.5 a prerelease \(gh release edit linux-0\.3\.5 --repo Mat-Tom-Son\/amplefile --prerelease\)/,
    "the remedy has to work on a release that is already published",
  );
  assert.throws(
    () => assertFeedContinuity({ repository: source, version: "0.3.6", latest: { tag: "v0.3.5", feed: { owner: "Mat-Tom-Son", repo: "elsewhere" } } }),
    /is not an AmpleFile Mac release that checks Mat-Tom-Son\/amplefile/,
  );
  assert.throws(() => assertFeedContinuity({ repository: source, version: "0.3.5", latest: mac("v0.3.5") }), /v0\.3\.5 is not higher than v0\.3\.5/);
});

test("a published release is never replaced, and a leftover draft is refused", () => {
  const published = { tagName: "v0.3.6", isDraft: false, url: "https://example.test/release" };
  assertTagFree({ repository: source, tag: "v0.3.6", existing: null });
  assert.throws(
    () => assertTagFree({ repository: source, tag: "v0.3.6", existing: published }),
    /already contains v0\.3\.6\. Bump the shared version: a published release is never replaced/,
  );
  assert.throws(() => assertTagFree({ repository: source, tag: "v0.3.6", existing: { ...published, isDraft: true } }), /already contains v0\.3\.6 as a draft/);
});

test("a release attaches to its annotated tag and never creates one", () => {
  const args = releaseCreateArguments({
    repository: source, tag: "v0.3.6", title: "AmpleFile 0.3.6 for macOS", notes: "notes", assetPaths: ["/out/a.dmg", "/out/latest-mac.yml"],
  });
  assert.deepEqual(args, [
    "release", "create", "v0.3.6", "--repo", sourceSlug, "--verify-tag",
    "--title", "AmpleFile 0.3.6 for macOS", "--notes", "notes", "--draft", "/out/a.dmg", "/out/latest-mac.yml",
  ]);
  assert.ok(!args.includes("--target"), "a target would let GitHub create the tag");
  for (const script of ["scripts/publish-mac-release.mjs", "scripts/mac-release-publication.mjs"]) {
    assert.doesNotMatch(read(script), /cleanup-tag|release", "delete|"tag", "-d|push.*--force/, `${script} never deletes or moves a tag`);
  }
});

test("release versions compare by number, and a prerelease is below its release", () => {
  assert.equal(compareReleaseVersions("0.1.10", "v0.1.9"), 1);
  assert.equal(compareReleaseVersions("v0.2.0", "0.10.0"), -1);
  assert.equal(compareReleaseVersions("1.0.0", "v1.0.0"), 0);
  assert.equal(compareReleaseVersions("1.0.0-rc.1", "1.0.0"), -1);
  assert.equal(compareReleaseVersions("1.0.0", "1.0.0-rc.1"), 1);
  assert.throws(() => compareReleaseVersions("0.1.5", "linux-test-0.1.4"), /is not a release version/);
});

test("the public feed is read the way an installed copy reads it", async () => {
  const feed = source;
  const base = `https://github.com/${sourceSlug}/releases`;
  const pages = (overrides: Record<string, string | number>) => {
    const answers: Record<string, string | number> = {
      [`${base}.atom`]: "<feed><entry><title>v0.1.5</title></entry></feed>",
      [`${base}/latest`]: JSON.stringify({ tag_name: "v0.1.5" }),
      [`${base}/download/v0.1.5/latest-mac.yml`]: "version: 0.1.5\nfiles:\n  - url: AmpleFile-0.1.5-mac-arm64.zip\npath: AmpleFile-0.1.5-mac-arm64.zip\nsha512: abc\n",
      ...overrides,
    };
    const requests: Array<{ url: string; accept: string }> = [];
    const fetch = async (url: string, init: { headers: { Accept: string } }) => {
      requests.push({ url, accept: init.headers.Accept });
      const answer = answers[url];
      return typeof answer === "string"
        ? new Response(answer)
        : { ok: false, status: answer ?? 404, text: async () => "" };
    };
    return { fetch: fetch as unknown as typeof globalThis.fetch, requests };
  };

  const served = pages({});
  const { metadata, ...latest } = await readPublicUpdateFeed({ feed, fetch: served.fetch });
  assert.equal(metadata.update.version, "0.1.5");
  assert.equal(metadata.update.files[0].url, latest.path);
  assert.match(metadata.sha256, /^[a-f0-9]{64}$/);
  assert.deepEqual(latest, {
    feed: sourceSlug,
    tag: "v0.1.5",
    version: "0.1.5",
    path: "AmpleFile-0.1.5-mac-arm64.zip",
    downloadUrl: `${base}/download/v0.1.5/AmpleFile-0.1.5-mac-arm64.zip`,
  });
  assert.deepEqual(served.requests.map((request) => request.url), [`${base}.atom`, `${base}/latest`, `${base}/download/v0.1.5/latest-mac.yml`]);
  assert.equal(served.requests[1]!.accept, "application/json", "the updater asks github.com, not the API, for the latest tag");

  // A repository with only prereleases answers the latest request with its
  // releases page, which names no tag.
  await assert.rejects(
    readPublicUpdateFeed({ feed, fetch: pages({ [`${base}/latest`]: JSON.stringify({ payload: { releasesIndexRoute: {} } }) }).fetch }),
    /has no latest release \(prereleases and drafts do not count\)/,
  );
  await assert.rejects(readPublicUpdateFeed({ feed, fetch: pages({ [`${base}/latest`]: "<html>" }).fetch }), /has no latest release/);
  await assert.rejects(readPublicUpdateFeed({ feed, fetch: pages({ [`${base}.atom`]: "<feed></feed>" }).fetch }), /has no releases or tags/);
  await assert.rejects(
    readPublicUpdateFeed({ feed, fetch: pages({ [`${base}/latest`]: JSON.stringify({ tag_name: "linux-test-0.1.5" }) }).fetch }),
    /serves linux-test-0\.1\.5 as its latest release, and it has no latest-mac\.yml/,
  );
  await assert.rejects(
    readPublicUpdateFeed({ feed, fetch: pages({ [`${base}/download/v0.1.5/latest-mac.yml`]: "files: []\n" }).fetch }),
    /names no version or update archive/,
  );
});

function read(path: string): string {
  return readFileSync(join(rootDir, path), "utf8");
}
