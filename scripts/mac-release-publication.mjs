import { createHash } from "node:crypto";
import { readFileSync, statSync } from "node:fs";
import feedModule from "./mac-release-feed.cjs";
import updateMetadata from "./mac-update-metadata.cjs";

const { sameRepository, legacyMacBridge } = feedModule;

// How a release reaches the source repository's GitHub Releases, the feed
// installed copies check. Every GitHub command goes through an injected `gh`
// runner, so the whole sequence, and each guard in it, can be tested against
// a stand-in for GitHub.

/**
 * Publish one built release to `repository`.
 *
 * `github` is `createGitHubReleases(...)`. `assets` lists the files to
 * upload as `{ name, path }`. `beforePublic` rechecks the source and the
 * build immediately before the draft becomes public; `afterPublication`
 * confirms the annotated source tag is the one verified before upload.
 */
export async function publishMacRelease({
  repository,
  version,
  productName,
  arch,
  teamId,
  assets,
  github,
  beforePublic,
  afterPublication,
  log = () => {},
}) {
  const tag = `v${version}`;
  github.assertPublic(repository, productName);
  assertTagFree({ repository, tag, existing: github.existingRelease(repository, tag) });
  const checkFeeds = () => {
    github.assertPublic(legacyMacBridge.repository, productName);
    const bridge = github.latestRelease(legacyMacBridge.repository);
    if (bridge?.tag !== legacyMacBridge.tag || !sameRepository(bridge.feed, repository)) {
      throw new Error(`Copies through 0.1.4 need ${legacyMacBridge.repository.slug} to serve ${legacyMacBridge.tag} as latest with an update feed of ${repository.slug}. Restore the bridge before publishing.`);
    }
    assertFeedContinuity({ repository, version, latest: github.latestRelease(repository) });
  };
  checkFeeds();

  const local = assets.map((asset) => ({
    ...asset,
    bytes: statSync(asset.path).size,
    sha256: createHash("sha256").update(readFileSync(asset.path)).digest("hex"),
  }));
  const remote = (expectDraft) => assertRemoteRelease({
    release: github.release(repository, tag), repository, tag, productName, assets: local, expectDraft,
  });

  // The draft is uploaded and verified before anything becomes public.
  log(`Uploading ${tag} to ${repository.slug} as a draft.`);
  github.createDraft(releaseCreateArguments({
    repository,
    tag,
    title: `${productName} ${version} for macOS`,
    notes: releaseNotes({ productName, version, arch, teamId }),
    assetPaths: local.map((asset) => asset.path),
  }), `Could not create draft ${productName} macOS release ${tag} in ${repository.slug}`);
  remote(true);

  // Uploads take time. Recheck authority and bytes at the public effect boundary.
  await beforePublic();
  checkFeeds();
  remote(true);
  github.publishDraft(repository, tag, `Could not publish ${productName} macOS release ${tag} in ${repository.slug}`);
  const release = remote(false);
  // Installed copies are offered the release GitHub marks latest, so it must be this one.
  const latest = github.latestTag(repository);
  if (latest !== tag) {
    throw new Error(
      `${repository.slug} serves ${latest || "no release"} as its latest release, not ${tag}. Installed copies will not be offered ${tag} `
      + `until it is marked latest (gh release edit ${tag} --repo ${repository.slug} --latest).`,
    );
  }
  // The release attached to the annotated tag; it must not have replaced it.
  await afterPublication();
  log(`Published ${release.url}`);
  return { url: release.url };
}

/**
 * GitHub Releases as the publisher needs them, over `run(args, { timeoutMs })`,
 * which runs `gh` with those arguments and returns `{ status, stdout, stderr,
 * error }` as `spawnSync` does. `manifestName` is the release manifest asset.
 */
export function createGitHubReleases({ run, manifestName }) {
  const attempt = (args, timeoutMs = 120_000) => {
    const result = run(args, { timeoutMs });
    const stdout = String(result.stdout ?? "");
    const output = `${stdout}\n${result.stderr ?? ""}`.trim();
    return { ok: !result.error && result.status === 0, stdout: stdout.trim(), output: result.error?.message || output || `exit code ${result.status ?? 1}` };
  };
  const gh = (args, label, timeoutMs) => {
    const result = attempt(args, timeoutMs);
    if (!result.ok) throw new Error(`${label}: ${compactText(result.output)}`);
    return result.stdout;
  };
  const manifestFeedOf = (repository, tag) => manifestFeed(JSON.parse(gh(
    ["release", "download", tag, "--repo", repository.slug, "--pattern", manifestName, "--output", "-"],
    `Could not read the release manifest of ${tag} in ${repository.slug}`,
  )));
  const hasManifest = (release) => (release.assets ?? []).some((asset) => asset.name === manifestName);
  const readLatest = (repository) => {
    const result = attempt(["api", `repos/${repository.slug}/releases/latest`]);
    if (result.ok) return JSON.parse(result.stdout);
    if (/HTTP 404/.test(result.output)) return null;
    throw new Error(`Could not read the latest release in ${repository.slug}: ${compactText(result.output)}`);
  };

  return {
    assertPublic(repository, productName) {
      const info = JSON.parse(gh(["repo", "view", repository.slug, "--json", "isPrivate,visibility,url"], `Mac release feed ${repository.slug} was not found`));
      if (info.isPrivate || info.visibility !== "PUBLIC") {
        throw new Error(`${repository.slug} must be public so installed ${productName} apps can update without a GitHub token.`);
      }
    },

    /**
     * The release already published or drafted under this tag, or null. A
     * bare tag is not a release. Only GitHub saying there is none counts as
     * none: a failed lookup must not read as a free tag.
     */
    existingRelease(repository, tag) {
      const result = attempt(["release", "view", tag, "--repo", repository.slug, "--json", "tagName,isDraft,url"]);
      if (result.ok) return JSON.parse(result.stdout);
      if (/release not found|HTTP 404/i.test(result.output)) return null;
      throw new Error(`Could not tell whether ${repository.slug} already has a release for ${tag}: ${compactText(result.output)}`);
    },

    /** The release under this tag with its assets' names, sizes, and digests. */
    release(repository, tag) {
      return JSON.parse(gh(
        ["release", "view", tag, "--repo", repository.slug, "--json", "tagName,isDraft,isPrerelease,assets,url"],
        `Could not verify macOS release ${tag} in ${repository.slug}`,
      ));
    },

    /**
     * What the repository serves as its latest release: `null` when it has
     * none, otherwise `{ tag, feed }`, where `feed` is the repository that
     * release's packaged app checks, from its release manifest, or `null`
     * when it carries no manifest.
     */
    latestRelease(repository) {
      const release = readLatest(repository);
      if (!release) return null;
      return { tag: release.tag_name, feed: hasManifest(release) ? manifestFeedOf(repository, release.tag_name) : null };
    },

    /** The tag of the release GitHub marks latest, or "" when there is none. */
    latestTag(repository) {
      return String(readLatest(repository)?.tag_name ?? "");
    },

    createDraft(args, label) {
      return gh(args, label, 45 * 60_000);
    },

    publishDraft(repository, tag, label) {
      return gh(["release", "edit", tag, "--repo", repository.slug, "--draft=false", "--latest"], label);
    },
  };
}

/** The remote release must be in the expected state and hold exactly these bytes for every asset. */
export function assertRemoteRelease({ release, repository, tag, productName, assets, expectDraft }) {
  if (release.tagName !== tag || release.isDraft !== expectDraft || release.isPrerelease) {
    throw new Error(`${productName} Mac release ${tag} in ${repository.slug} has unexpected draft or prerelease state.`);
  }
  const remote = new Map((release.assets ?? []).map((asset) => [asset.name, asset]));
  for (const asset of assets) {
    const found = remote.get(asset.name);
    if (!found) throw new Error(`${productName} Mac release ${tag} in ${repository.slug} is missing ${asset.name}.`);
    if (found.size !== asset.bytes) throw new Error(`${asset.name} is ${found.size} bytes in ${repository.slug} but ${asset.bytes} bytes locally.`);
    if (found.digest !== `sha256:${asset.sha256}`) {
      throw new Error(`${asset.name} has remote digest ${found.digest || "missing"} in ${repository.slug}; expected sha256:${asset.sha256}.`);
    }
  }
  if (release.assets.length !== assets.length) {
    const extra = release.assets.find(item => !assets.some(expected => expected.name === item.name));
    throw new Error(`${productName} Mac release ${tag} contains an unexpected asset${extra ? ` (${extra.name})` : ""}. Inspect the draft before retrying.`);
  }
  return release;
}

/** How a release manifest disagrees with the feed the packaged app must check. */
export function releaseManifestFeedFailures(manifest, repository) {
  return sameRepository(manifestFeed(manifest), repository) ? [] : ["Release manifest feed does not match the embedded Mac feed."];
}

function manifestFeed(manifest) {
  const owner = typeof manifest?.feed?.owner === "string" ? manifest.feed.owner.trim() : "";
  const repo = typeof manifest?.feed?.repo === "string" ? manifest.feed.repo.trim() : "";
  return owner && repo ? { owner, repo } : null;
}

function compactText(value) {
  return String(value).replace(/\s+/g, " ").trim().slice(0, 1800);
}

/**
 * Refuse a publication installed copies would not be offered, or that would
 * replace what they are offered now.
 *
 * `latest` describes the release the repository serves as its latest (what an
 * installed copy is offered): `null` when it has none, otherwise `{ tag, feed }`,
 * where `feed` is the repository that release's packaged app checks, read from
 * its release manifest, or `null` when it carries no AmpleFile Mac manifest.
 */
export function assertFeedContinuity({ repository, version, latest }) {
  if (!latest) return;
  if (!latest.feed || !sameRepository(latest.feed, repository)) {
    throw new Error(
      `${repository.slug} serves ${latest.tag} as its latest release, and it is not an AmpleFile Mac release that checks ${repository.slug}. `
      + "Installed copies are offered whatever is marked latest there. If a Mac release is already published there, mark it latest again "
      + `(gh release edit v<version> --repo ${repository.slug} --latest); otherwise make ${latest.tag} a prerelease `
      + `(gh release edit ${latest.tag} --repo ${repository.slug} --prerelease).`,
    );
  }
  // An installed copy is only offered a higher version.
  if (compareReleaseVersions(version, latest.tag) <= 0) {
    throw new Error(`v${version} is not higher than ${latest.tag}, the latest release in ${repository.slug}. Installed copies would not be offered it.`);
  }
}

/**
 * A published release is never replaced, and a draft left by a failed run
 * is deleted by a person before a retry. `existing` is the release already
 * there under this tag, or `null`.
 */
export function assertTagFree({ repository, tag, existing }) {
  if (!existing) return;
  if (existing.isDraft) {
    throw new Error(`${repository.slug} already contains ${tag} as a draft. Delete only a failed draft before retrying. ${existing.url ?? ""}`.trim());
  }
  throw new Error(`${repository.slug} already contains ${tag}. Bump the shared version: a published release is never replaced. ${existing.url ?? ""}`.trim());
}

/**
 * `gh release create` arguments for a draft. The annotated `v<version>` tag
 * already exists and the release attaches to it: `--verify-tag` refuses to
 * create a tag, and no `--target` is given, so a tag is never created or moved.
 */
export function releaseCreateArguments({ repository, tag, title, notes, assetPaths }) {
  return [
    "release", "create", tag,
    "--repo", repository.slug,
    "--verify-tag",
    "--title", title,
    "--notes", notes,
    "--draft",
    ...assetPaths,
  ];
}

export function releaseNotes({ productName, version, arch, teamId }) {
  return [
    `${productName} ${version} for macOS`,
    "",
    `The native Rust app requires **Apple silicon and macOS ${updateMetadata.nativeMinimumMacVersion.macOS} or later**.`,
    "",
    `For a first install, open the DMG and drag ${productName} to Applications. To update an installed copy, choose **${productName} → Check for Updates…**. Finish active work before you restart.`,
    "",
    "Before updating from 0.4.0, check any snoozed Chats. This version keeps Archive and Restore but no longer wakes snoozed Chats. It also leaves out the in-app Browser pane and its Worker tools.",
    "",
    "In Settings, use **AI Providers** to connect an AI agent app and **AI Models** to choose a model. **Computer Control** lets you give Workers access to other apps on your Mac.",
    "",
    "If you used OpenAI or Google to generate images in the Electron app, re-enter those keys under **Settings → AI Providers → Image Providers**. The Rust app keeps them in separate Keychain entries.",
    "",
    `Signed with Apple Team ID ${teamId}, notarized by Apple, and published for ${arch}.`,
  ].join("\n");
}

/** Compare two release versions (`0.1.5` or `v0.1.5`); a prerelease sorts below its release. */
export function compareReleaseVersions(left, right) {
  const a = parseReleaseVersion(left);
  const b = parseReleaseVersion(right);
  for (let index = 0; index < 3; index += 1) {
    if (a.core[index] !== b.core[index]) return a.core[index] < b.core[index] ? -1 : 1;
  }
  if (a.prerelease === b.prerelease) return 0;
  if (!a.prerelease) return 1;
  if (!b.prerelease) return -1;
  return a.prerelease < b.prerelease ? -1 : 1;
}

function parseReleaseVersion(value) {
  const match = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/.exec(String(value ?? "").trim());
  if (!match) throw new Error(`${JSON.stringify(value)} is not a release version.`);
  return { core: [Number(match[1]), Number(match[2]), Number(match[3])], prerelease: match[4] ?? "" };
}
