import { createHash } from "node:crypto";
import { readFileSync, statSync } from "node:fs";
import feedModule from "./mac-release-feed.cjs";

const { sameRepository } = feedModule;

// How a release reaches its feeds. Every GitHub command goes through an
// injected `gh` runner, so the whole sequence, and each guard in it, can be
// tested against a stand-in for GitHub.

/**
 * Publish one built release to the next feed that does not serve it yet.
 *
 * `github` is `createGitHubReleases(...)`. `assets` lists the files to
 * upload as `{ name, path }`. `beforePublic` rechecks the source and the
 * build immediately before the draft becomes public; `afterSourcePublication`
 * confirms the annotated source tag is the one verified before upload.
 *
 * Returns the feed published to and, for the bridge's first run, the feed
 * still waiting for a later run.
 */
export async function publishMacRelease({
  feed,
  version,
  productName,
  arch,
  teamId,
  assets,
  github,
  replaceBridge = "",
  beforePublic,
  afterSourcePublication,
  log = () => {},
}) {
  const tag = `v${version}`;
  for (const target of feed.targets) github.assertPublic(target, productName);

  const plans = feed.targets.map((target) => ({
    target,
    action: planTargetPublication({ target, tag, existing: github.existingRelease(target, tag), publishesToSeveral: feed.targets.length > 1 }),
  }));
  const local = assets.map((asset) => ({
    ...asset,
    bytes: statSync(asset.path).size,
    sha256: createHash("sha256").update(readFileSync(asset.path)).digest("hex"),
  }));
  const remote = (repository, expectDraft) => assertRemoteRelease({
    release: github.release(repository, tag), repository, tag, productName, assets: local, expectDraft,
  });

  // The bridge is published to one feed per run. A feed that already serves
  // these exact bytes is done; any other release under this tag was refused.
  const alreadyPublished = plans.filter((plan) => plan.action === "verify-published").map((plan) => plan.target);
  for (const held of alreadyPublished) {
    remote(held, false);
    log(`${held.slug} already serves ${tag} with identical assets.`);
  }
  const target = nextPublicationTarget({ plans });
  if (!target) throw new Error(`${tag} is already published to ${feed.targets.map((entry) => entry.slug).join(" and ")}.`);

  assertFeedContinuity({
    feed,
    version,
    latest: { separate: github.latestRelease(feed.separate), source: github.latestRelease(feed.source) },
    separateReleases: feed.stage === "separate-repository" ? github.publishedReleases(feed.separate) : [],
    replaceBridge,
    alreadyPublished,
  });

  // The draft is uploaded and verified before anything becomes public.
  log(`Uploading ${tag} to ${target.slug} as a draft.`);
  github.createDraft(releaseCreateArguments({
    target,
    source: feed.source,
    tag,
    title: `${productName} ${version} for macOS`,
    notes: releaseNotes({ feed, target, productName, version, arch, teamId }),
    assetPaths: local.map((asset) => asset.path),
  }), `Could not create draft ${productName} macOS release ${tag} in ${target.slug}`);
  remote(target, true);

  // Uploads take time. Recheck authority and bytes at the public effect boundary.
  await beforePublic();
  // And, for the bridge's second run, that the source repository still offers the bridge.
  if (alreadyPublished.some((held) => sameRepository(held, feed.source)) && !sameRepository(target, feed.source)) {
    assertBridgeServed({ feed, version, sourceLatest: github.latestRelease(feed.source) });
  }
  github.publishDraft(target, tag, `Could not publish ${productName} macOS release ${tag} in ${target.slug}`);
  const release = remote(target, false);
  // Installed copies are offered the release GitHub marks latest, so it must be this one.
  const latest = github.latestTag(target);
  if (latest !== tag) {
    throw new Error(
      `${target.slug} serves ${latest || "no release"} as its latest release, not ${tag}. Installed copies will not be offered ${tag} `
      + `until it is marked latest (gh release edit ${tag} --repo ${target.slug} --latest).`,
    );
  }
  // In the source repository the release attached to the annotated tag; it must not have replaced it.
  if (sameRepository(target, feed.source)) await afterSourcePublication();
  log(`Published ${release.url}`);

  const remaining = plans.find((plan) => plan.action === "publish" && plan.target !== target)?.target ?? null;
  return { published: target, remaining, url: release.url };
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

    /** Every published release in the repository as `{ tag, feed }`, with `feed` as `latestRelease` gives it. */
    publishedReleases(repository) {
      const pages = JSON.parse(gh(
        ["api", `repos/${repository.slug}/releases?per_page=100`, "--paginate", "--slurp"],
        `Could not list the releases in ${repository.slug}`,
      ));
      return pages.flat().filter((release) => !release.draft).map((release) => ({
        tag: release.tag_name,
        feed: hasManifest(release) ? manifestFeedOf(repository, release.tag_name) : null,
      }));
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
  return release;
}

/**
 * How a release manifest disagrees with the feed this checkout resolves:
 * the feed the packaged app checks, the stage, and the publication targets.
 * A manifest written before the stage existed has neither of the last two.
 */
export function releaseManifestFeedFailures(manifest, feed) {
  const failures = [];
  if (!sameRepository(manifestFeed(manifest), feed.packaged)) failures.push("Release manifest feed does not match the embedded Mac feed.");
  if (manifest?.feedStage !== feed.stage) failures.push(`Release manifest feed stage ${manifest?.feedStage || "missing"} does not match ${feed.stage}.`);
  const targets = (manifest?.publishTargets ?? []).map((target) => `${target?.owner}/${target?.repo}`);
  const expected = feed.targets.map((target) => target.slug);
  if (JSON.stringify(targets) !== JSON.stringify(expected)) {
    failures.push(`Release manifest publication targets ${targets.join(", ") || "missing"} do not match ${expected.join(", ")}.`);
  }
  return failures;
}

/**
 * The stage in use must be the one the tagged source records.
 * `taggedIdentity` is product-identity.json as the release tag holds it.
 */
export function assertTaggedFeedStage({ feed, tag, taggedIdentity }) {
  const tagged = typeof taggedIdentity?.macUpdateFeedStage === "string" ? taggedIdentity.macUpdateFeedStage : "";
  if (tagged !== feed.stage) {
    throw new Error(
      `Source tag ${tag} records the Mac update feed stage ${tagged || "(none)"}, but this publication uses ${feed.stage}. `
      + "A stage change belongs in the release commit, before the tag.",
    );
  }
}

function manifestFeed(manifest) {
  const owner = typeof manifest?.feed?.owner === "string" ? manifest.feed.owner.trim() : "";
  const repo = typeof manifest?.feed?.repo === "string" ? manifest.feed.repo.trim() : "";
  return owner && repo ? { owner, repo } : null;
}

function compactText(value) {
  return String(value).replace(/\s+/g, " ").trim().slice(0, 1800);
}

/** A public release records its feed stage in the tagged source, not in a workstation's environment. */
export function assertCheckedInFeedStage(feed) {
  if (feed.stage !== feed.checkedInStage) {
    throw new Error(
      `This build uses the Mac update feed stage ${feed.stage}, but the release source records ${feed.checkedInStage}. `
      + "AMPLEFILE_MAC_UPDATE_FEED_STAGE is for candidate builds; commit macUpdateFeedStage in src/shared/product-identity.json to publish.",
    );
  }
}

/**
 * Refuse a publication that would leave installed copies checking a feed
 * that never receives another release.
 *
 * `latest.separate` and `latest.source` describe the release each repository
 * serves as its latest (what an installed copy is offered): `null` when it
 * has none, otherwise `{ tag, feed }`, where `feed` is the repository that
 * release's packaged app checks, read from its release manifest, or `null`
 * when the release carries no AmpleFile Mac manifest.
 *
 * `separateReleases` lists every published release in the separate
 * repository as `{ tag, feed }`; it is read in the `separate-repository`
 * stage, where a bridge anywhere in that history closes the feed.
 *
 * `alreadyPublished` lists the repositories that already hold this exact
 * release, from the bridge's earlier run.
 */
export function assertFeedContinuity({ feed, version, latest, separateReleases = [], replaceBridge = "", alreadyPublished = [] }) {
  const { stage, source, separate } = feed;
  const tag = `v${version}`;
  const held = (repository) => alreadyPublished.some((entry) => sameRepository(entry, repository));
  const separateLatest = held(separate) ? null : latest.separate;
  const sourceLatest = held(source) ? null : latest.source;

  if (stage === "separate-repository") {
    if (separateLatest) {
      assertMacRelease(separate, separateLatest);
      if (!sameRepository(separateLatest.feed, separate)) {
        throw new Error(
          `${separate.slug} ends with the bridge release ${separateLatest.tag}: copies installed from it check ${describe(separateLatest.feed)} `
          + `and would never see ${tag}. Publish with the source-repository stage.`,
        );
      }
    }
    // The latest release is not the whole story: an older release can be
    // marked latest again, and a bridge can be public in the source
    // repository without having reached the separate one.
    const bridge = separateReleases.find((release) => release.feed && !sameRepository(release.feed, separate));
    if (bridge) {
      throw new Error(
        `${separate.slug} holds the bridge release ${bridge.tag}, although it is not its latest release: copies installed from it check `
        + `${describe(bridge.feed)} and would never see ${tag}. Mark ${bridge.tag} latest again and publish with the source-repository stage.`,
      );
    }
    if (latest.source?.feed && sameRepository(latest.source.feed, source)) {
      throw new Error(
        `${source.slug} already serves the Mac release ${latest.source.tag}, and copies installed from it check ${source.slug}: `
        + `they would never see ${tag} in ${separate.slug}. Finish the move with the bridge stage.`,
      );
    }
  } else if (stage === "bridge") {
    if (!latest.separate) {
      throw new Error(`${separate.slug} has no release, so there is nothing to bridge from. Publish with the source-repository stage.`);
    }
    if (separateLatest) {
      assertMacRelease(separate, separateLatest);
      if (sameRepository(separateLatest.feed, source)) {
        if (replaceBridge !== separateLatest.tag) {
          throw new Error(
            `${separate.slug} already ends with the bridge release ${separateLatest.tag}. Later releases belong in ${source.slug} alone. `
            + `To replace a bridge that cannot update from ${source.slug}, set AMPLEFILE_MAC_REPLACE_BRIDGE=${separateLatest.tag}.`,
          );
        }
      } else if (!sameRepository(separateLatest.feed, separate)) {
        throw new Error(`${separate.slug}'s latest release ${separateLatest.tag} checks ${describe(separateLatest.feed)}, which this bridge does not publish to.`);
      } else if (replaceBridge) {
        throw new Error(`AMPLEFILE_MAC_REPLACE_BRIDGE names ${replaceBridge}, but ${separate.slug}'s latest release ${separateLatest.tag} is not a bridge.`);
      }
    }
    if (sourceLatest) assertSourceFeedRelease(source, sourceLatest);
    // The second run publishes to the feed installed copies read. Each copy
    // that takes the bridge checks the source repository from then on, so it
    // must still be offered the bridge there, not merely find it published.
    if (held(source)) assertBridgeServed({ feed, version, sourceLatest: latest.source });
  } else {
    if (latest.separate) {
      assertMacRelease(separate, latest.separate);
      if (sameRepository(latest.separate.feed, separate)) {
        throw new Error(
          `Copies installed from ${separate.slug} still check it: its latest release ${latest.separate.tag} does not name ${source.slug}, `
          + `so they would never see ${tag}. Publish the bridge release first.`,
        );
      }
      if (!sameRepository(latest.separate.feed, source)) {
        throw new Error(`${separate.slug}'s latest release ${latest.separate.tag} checks ${describe(latest.separate.feed)}, not ${source.slug}.`);
      }
      if (!latest.source) {
        throw new Error(`${source.slug} has no Mac release, although ${separate.slug} sends its copies there. Publish the bridge release to both first.`);
      }
    }
    if (sourceLatest) assertSourceFeedRelease(source, sourceLatest);
  }

  // An installed copy is only offered a higher version, and the published
  // release becomes the one the feed serves as latest.
  for (const [repository, current] of [[separate, separateLatest], [source, sourceLatest]]) {
    if (!current || !feed.targets.some((target) => sameRepository(target, repository))) continue;
    if (compareReleaseVersions(version, current.tag) <= 0) {
      throw new Error(`${tag} is not higher than ${current.tag}, the latest release in ${repository.slug}. Installed copies would not be offered it.`);
    }
  }
}

/**
 * The source repository must serve the bridge as its latest release, or a
 * later Mac release that checks the source repository. A release that took
 * "latest" since the bridge's first run would fail the update check of every
 * copy that takes the bridge.
 */
export function assertBridgeServed({ feed, version, sourceLatest }) {
  const { source, separate } = feed;
  const tag = `v${version}`;
  if (sourceLatest?.tag === tag) return;
  if (sourceLatest?.feed && sameRepository(sourceLatest.feed, source) && isReleaseVersion(sourceLatest.tag)
    && compareReleaseVersions(sourceLatest.tag, version) > 0) return;
  throw new Error(
    `${source.slug} serves ${sourceLatest ? sourceLatest.tag : "no release"} as its latest release, not ${tag}. `
    + `Copies that take ${tag} from ${separate.slug} check ${source.slug} and would fail their update check. `
    + `Mark ${tag} latest again in ${source.slug} (gh release edit ${tag} --repo ${source.slug} --latest), then run the publisher again.`,
  );
}

/**
 * What to do with one publication target. `existing` is the release already
 * there under this tag, or `null`.
 */
export function planTargetPublication({ target, tag, existing, publishesToSeveral }) {
  if (!existing) return "publish";
  if (existing.isDraft) {
    throw new Error(`${target.slug} already contains ${tag} as a draft. Delete only a failed draft before retrying. ${existing.url ?? ""}`.trim());
  }
  // Publishing to two repositories can stop between them. A repository that
  // already serves these exact bytes is done; the caller verifies them.
  if (publishesToSeveral) return "verify-published";
  throw new Error(`${target.slug} already contains ${tag}. Bump the shared version: a published release is never replaced. ${existing.url ?? ""}`.trim());
}

/**
 * The one feed this run publishes to: the first, in publication order, that
 * does not serve the release yet, or `null` when every feed does. `plans`
 * pairs every target with its `planTargetPublication` action.
 *
 * A run never publishes to two feeds. The bridge goes to the source
 * repository in one run and to the separate repository in a later one, so
 * the built bridge can be checked against the source repository before any
 * installed copy is offered it, and so nothing, not even a draft, reaches
 * the separate repository until the source repository serves the release.
 */
export function nextPublicationTarget({ plans }) {
  return plans.find((plan) => plan.action === "publish")?.target ?? null;
}

/**
 * What to do after a run that published the bridge to the source repository
 * and left the separate repository for the next run.
 */
export function bridgePauseMessage({ feed, version, productName, published, remaining }) {
  return [
    `${productName} ${version} is published in ${published.slug} only. No installed copy reads that feed yet.`,
    `Publishing to ${remaining.slug} is the step that cannot be taken back, so check first:`,
    `  1. npm run desktop:verify:feed:mac -- --feed ${published.slug} --version ${version}`,
    `  2. Open a copy of the signed candidate and confirm that Check for Updates... reports ${version} is up to date`,
    `     (docs/macos-release.md, "The bridge release").`,
    `Merge nothing to main until the next run has finished: publication requires origin/main to be the tagged commit.`,
    `Then publish to ${remaining.slug} with: npm run desktop:release:mac:resume`,
  ].join("\n");
}

/**
 * `gh release create` arguments for a draft. In the source repository the
 * annotated `v<version>` tag already exists and the release attaches to it:
 * `--verify-tag` refuses to create a tag, and no `--target` is given, so a
 * tag is never created or moved there. The separate release repository has
 * no source history, and GitHub tags its `main` when the draft is published.
 */
export function releaseCreateArguments({ target, source, tag, title, notes, assetPaths }) {
  return [
    "release", "create", tag,
    "--repo", target.slug,
    ...(sameRepository(target, source) ? ["--verify-tag"] : ["--target", "main"]),
    "--title", title,
    "--notes", notes,
    "--draft",
    ...assetPaths,
  ];
}

export function releaseNotes({ feed, target, productName, version, arch, teamId }) {
  const lines = [
    `${productName} ${version} for macOS`,
    "",
    `Signed with Apple Team ID ${teamId}, notarized by Apple, and published for ${arch}.`,
    "Use the DMG for a first install. Existing updater-capable Mac installs consume the ZIP and latest-mac.yml assets.",
  ];
  if (version === "0.2.0") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Cut across windows.** Cut files in one AmpleFile window and paste them as a move in another. Refresh and the AmpleFile Agent shortcut work without a Connected Folder.",
      "- **Moves and Merge.** Moves between Connected Folders and plain folders preserve the item on the same disk. Across disks, AmpleFile keeps the original when the copy would lose access rules or other checked metadata. Each merged folder follows its own conflict choice, and Undo checks retained copies before removing them.",
      "- **Extract and Mac packages.** Extract places an archive’s single visible item beside the archive. Mac packages open as one item and keep their contents together. Extract carries a downloaded archive’s quarantine mark to its contents.",
      "- **Drives and Trash.** Eject checks unfinished work on all volumes that leave with the disk. Drives that stop answering stay listed without a space estimate, and Trash identifies drives it couldn’t check.",
    );
  }
  if (version === "0.2.1") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **GPT‑6.2 Sol and Astra.** Pi 1.6.0 adds both models to the ChatGPT sign-in catalog. The Codex connection uses the selected reasoning effort when a new context starts.",
      "- **AI Models settings.** Pick a model for This Worker or the AmpleFile Agent and it saves immediately. Manage shared provider connections and see the account details your connection returns.",
      "- **File manager fixes.** Moves verify copies before removing originals. Restoring from Recently Deleted, merging extracted archives, dragging files back from Finder, and undoing file changes are more reliable.",
      "- **Chat and window fixes.** Reopening the Chat panel keeps failed drafts without sending them again. Browser tabs keep their window ownership, and quitting waits for an update that is already being prepared.",
    );
  }
  if (version === "0.2.3") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Get Info.** Choose Get Info from the File menu, an item’s menu, or the folder background, or press ⌘I. It opens the panel at Info for the selection, or for the folder shown.",
      "- **Undo a Worker’s changes.** After a reply that changed files, Undo puts back only what is still as the Worker left it, and keeps anything you changed since.",
      "- **Copies into Connected Folders.** Copies made by the `amplefile` command, a handoff, or an Automation keep links as links, leave the source’s own AmpleFile records behind, and name a clash “copy” the way the window does.",
      "- **Names and History.** A name longer than 240 characters is refused with a message rather than quietly shortened. History restores renames, moves, New Folder, and New File reliably, including names that begin or end with a space.",
      "- **Windows, Chat, and drives.** A Worker’s browser page opens in the window whose tab in front shows its Connected Folder. “Thought for …” keeps the right length after the window reconnects to a reply. Eject refuses with the same reasons as deleting a Connected Folder while work is running or waiting on that drive. Info no longer prints a note under a folder size it could not finish counting.",
      "",
      "Version 0.2.3 matches the Linux preview with the same changes; there is no 0.2.2 for macOS.",
    );
  }
  if (version === "0.2.4") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Open Terminal Here.** Choose it from the File menu, a folder’s menu, the folder background, or the menu of a Standard Folder or Connected Folder in the sidebar, and a new Terminal window opens in that folder.",
    );
  }
  if (version === "0.2.5") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Folder watches notice only real changes.** Opening, previewing, tagging, or renaming a file no longer starts an Automation. A file that arrives while an Automation is running now gets one follow-up run instead of being missed.",
      "- **Run an Automation from the command line without waiting on it.** `amplefile automations run` returns as soon as the run starts, so the run’s own steps can use `amplefile` while it runs. `automations status` and `automations wait` follow it, and a run refused because another is still going says it started nothing.",
      "- **Agents learn why work failed.** When a model provider refuses a turn, Chats, Automations, and the AmpleFile Agent say why instead of “The model stopped responding”: a model this account can’t use, a rejected key, a rate limit, an image the model can’t take, a conversation too long for the model, or a billing limit. The next turn in a Chat is told how the last one ended.",
      "- **Trace a command after you stop waiting.** Every `amplefile` act takes `--request-id`, and `amplefile receipts show --id` says whether it ran and how it ended.",
      "- **Writing Automations.** `amplefile help automations` says what each declaration version adds and shows a shape for every trigger, including a Connected Folder’s own top level.",
    );
  }
  if (version === "0.2.6") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Names that begin or end with a space.** Restoring a save point, renaming, moving, and deleting now act on exactly that item. Before, the space was dropped, so a whole-folder restore could put a file back under a different name, and an action could reach a file with the same name minus the space.",
      "- **Answer a Worker’s question right away.** An answer sent while the Worker is still finishing the turn that asked is no longer refused. It waits for that turn and continues the Chat once.",
      "- **Search by name from the command line.** `amplefile search` finds files and folders by name, beside its matches in file text, and the window’s search uses the same rules. A search that matches more than 500 names stops there; narrow it to find the rest.",
      "- **Remove a Skill you added.** `amplefile tools remove-skill` moves an imported Skill to Recently Deleted, like Remove Skill in Skills & Extensions. `tools remove` now says so when there is no such package instead of reporting success.",
      "- **Errors for scripts.** With `--json`, the `amplefile` command reports its own errors as JSON too, with the same exit codes.",
      "- **Saved keys stay private.** The file that holds your encrypted provider credentials, and its backup, are readable only by your account from the next time a credential is saved.",
      "",
      "Version 0.2.6 matches the Linux preview with the same changes.",
    );
  }
  if (version === "0.2.7") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Search finds everything.** A search keeps going until it reaches the end, adding matches as they arrive, with Stop and Keep Searching. In a Connected Folder it now finds names past the first 20,000 items, and thousands of results scroll quickly.",
      "- **A new window works in its own folder.** A window opened at a folder shows that folder, and its message box sends to that folder’s Worker, from its first moment. Before, a message sent right away could reach another Connected Folder’s Worker.",
      "- **Connect This Folder in Info.** Outside a Connected Folder, Info shows a card under the folder with Connect This Folder, and Set Up AI when none is connected, instead of a line at the foot of the panel.",
      "- **Notices that say what happened.** A move across disks names what moved and what was only copied, with the original still in its folder. A stopped reply, or one a provider refused for billing, mentions a saved reply only when there is one.",
      "- **Set Up for Me once.** The card is offered once for each Connected Folder, and not again after the folder is moved, relinked, or reconnected.",
      "- **Delegated work.** A question from handed-out work that the AmpleFile Agent has already shown you isn’t repeated in a later turn, and a result it has already read isn’t delivered to it again. Reads name their turn with `--parent-task`, which `amplefile chat wait` passes on.",
      "- **Service Connections.** Check says whether a connection is signed in, needs no sign-in, or needs you to sign in, and its details keep saying so when you reopen them.",
    );
  }
  if (version === "0.2.8") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Search by meaning.** Each Connected Folder keeps an index of its files and Chats on this computer. Search shows **Best Matches** above the usual results: the passages closest to what you typed, with where each is (a page, lines, a heading, a sheet), even when the words differ. Text files, Markdown, PDF, Word, PowerPoint, and spreadsheets are read; code and data files are matched by their words.",
      "- **Roles.** A Connected Folder can say what it is for: a purpose, what to ask it for, what it produces, and what it accepts. Info shows the Role first and edits it in place, Set Up for Me writes one, and the `@` menu shows each Worker’s purpose. A Worker is told its own folder’s Role, and a parent’s Worker sees the Roles of the Connected Folders inside it.",
      "- **Recall for Workers.** A Worker can ask the index where to look before it reads, and across the files of Connected Folders nested inside its own. The AmpleFile Agent finds which Worker knows about something with `amplefile search --everywhere --ranked`.",
      "- **Info.** A Connected Folder’s Info says how much of it is indexed and why the rest was left out, and a selected file lists **Related** files.",
      "- **@ in a Chat.** The window’s Chat composer offers Workers after `@` again.",
      "- **A Worker’s first turn.** A Worker whose model comes from an Extension’s provider no longer sometimes fails its first turn with “No API key found” when another Chat starts at the same moment.",
      "",
      "The index is built and kept on this computer, using macOS’s own language model; nothing is sent anywhere to build it. Indexing starts when a Connected Folder is first shown and can take a minute or two for a large folder; Search works meanwhile and says when Best Matches are still catching up.",
    );
  }
  if (version === "0.2.9") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Turn it off.** **Settings → Search → Search by Meaning and Recall** turns the index off for this computer. Off stops its background work, ends its helpers, and deletes the indexes; searching by name and file text works as before. Turning it on again rebuilds them as folders are used.",
      "- **Recall for the AmpleFile Agent.** The AmpleFile Agent has its own `recall`: it finds which Connected Folder holds something, grouped by each folder’s Role, and searches its own earlier Chats.",
      "- **A language model that ships with AmpleFile.** Search by meaning now uses a multilingual model inside the app (IBM Granite Embedding, run by llama.cpp) in place of macOS’s own. It runs in a helper of its own that starts when needed and exits about a minute after it was last used.",
      "- **PDFs.** PDF text is read by a small helper of its own, so a PDF that cannot be read never slows the window. Info says how many PDFs were damaged, need a password, or are too large to read.",
      "- **Recall only quotes what it may.** A match is shown only if its file is still in that Connected Folder and not ignored at that moment, and a Chat message only if it is still in the Chat. A busy Chat no longer hides the one older match you were looking for.",
      "- **Roles keep your edits.** Saving a Role in Info changes only what you edited, tells you when that part changed underneath you, and never overwrites a Role file it cannot read.",
      "- **Quieter in the background.** Nothing is indexed on a timer. A file or passage that could not be read is tried once more and then left until it changes. The index’s helpers always exit when idle, and Info stops checking once indexing has finished.",
      "- **It says what it knows.** Info, Best Matches, a Worker’s recall, and the command line say when an index is partial, waiting, or could not be read, and no longer say indexing is under way when it is not. Long Chats are indexed without pausing the window.",
      "",
      "Search by meaning needs macOS 14 or later; on macOS 12 and 13, Search ranks by words. The download is about 315 MB, larger than 0.2.8’s because the model is inside it. The helper holds between about 0.7 and 1.9 GB of memory while it indexes or answers, depending on the Mac and the folder, and nothing when idle.",
      "",
      "After updating, each Connected Folder’s index is built again for the new model the first time the folder is shown or searched: a minute or two for a large folder. Search works meanwhile. Nothing in a Connected Folder is changed by this.",
    );
  }
  if (version === "0.3.0") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Find words inside pictures and scans.** Smart Search reads English text in receipt photos, scanned PDFs and TIFFs on your Mac. A match in a PDF or multi-page TIFF shows its page number. AmpleFile recognizes up to 300 scanned pages per file. Open Details in Info to see which files are only partly searchable.",
      "- **Search more documents.** Find text inside Pages, Numbers, Keynote, older Office files, email and EPUBs. An Excel match shows the sheet and row. Workers can use the same search to answer questions about your files.",
      "- **Control when search runs.** Info shows progress and a time estimate when one is available. Pause a Connected Folder and resume where it left off, or turn Smart Search off for that folder. Settings → Search lets you pause or resume all enabled folders together.",
      "- **Keep working while search catches up.** AmpleFile notices new and edited files in the background and resumes unfinished indexing after a restart. Updating from 0.2.9 keeps compatible search data and automatically revisits files the new reader can handle.",
      "- **Edit a Connected Folder’s Role in Customize.** You can dismiss its Role in Info. Opening Settings from Customize now gives you a Back button that returns to where you were.",
      "",
      "Search by meaning requires macOS 14 or later. On macOS 12 and 13, Search ranks by words. HEIC and HEIF photos are outside this release’s picture support.",
    );
  }
  if (version === "0.3.1") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **See Smart Search at a glance.** In a Connected Folder’s Info panel, the Smart Search tile shows its status. Open it to pause search, see which files need attention, or change whether AmpleFile reads text in pictures and scans. Changes appear in other open windows.",
      "- **Customize a Connected Folder in one place.** Choose its icon and color, describe its Role, and pick its Worker’s model and instructions. The Role travels with the folder. Worker instructions stay on this Mac and are also available in Settings → AI Models.",
      "- **Find text that older indexes missed.** Search can recover spreadsheet cells and small or rotated picture labels, and read scanned text on a PDF page that also has selectable text. PDF matches keep their page numbers.",
      "- **Search logs and exports.** Search recognizes more UTF-16 files, preserves the ends of long Markdown passages, and can search part of a large JSON export. Details shows when only part of a file was read.",
      "",
      "After updating from 0.3.0, Smart Search revisits affected files automatically. It keeps compatible embeddings, so you can leave your existing index in place.",
    );
  }
  if (version === "0.3.2") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Choose which folders use Smart Search.** Open a Connected Folder’s Info tab and choose **Turn On Smart Search** to start indexing it. Folders indexed only under the old default start off. Explicit saved choices carry forward, and ordinary file search stays available.",
      "- **Get current search results.** Smart Search notices replaced or edited files even when their size and modification time stay the same. It catches up after a gap in folder monitoring, reuses completed text extraction and OCR for identical documents, and identifies folders where indexing is off.",
      "- **Find and open the right file.** Live search checks logs across page boundaries. Filename matches take priority as results arrive, each file appears once, and Mac apps and document bundles open correctly from search results.",
      "- **Run folder Automations more reliably.** A new file at a name vacated during a run can trigger its follow-up even when the replacement has the same size and timestamp. Extension filters, including compound suffixes such as .tar.gz, work consistently at the top level and in watched subfolders.",
      "- **Review Worker changes in History.** The change card lives above History when nothing is selected. Long filenames fit the card, and **Done** clears the card and change dots across windows. Marking files after a large change is faster.",
      "- **Navigate large folders faster.** Date and Kind sorting do less work, measured folder sizes sort by the value shown, and typing a search skips redundant sorting. Shift–Arrow selection reverses cleanly, repeated letters cycle through names, and the keyboard keeps the active Search or Recents row in view. Go to Folder completes paths faster and respects Escape even while a request is running.",
      "- **Get accurate Info and previews.** Folders and links in search results show their own details. Recalculate measures the selected folder, and partial sizes are labeled correctly. Info shows the selected picture immediately or a placeholder while it loads. Edited SVGs refresh, and visible tiles and Info share recovered thumbnails.",
      "- **Keep your place across tabs and windows.** New folder tabs start at the top and the original tab remembers its scroll position. Reopened Recents tabs load immediately. Restoring tabs keeps the right one in front, disconnecting a folder clears stale navigation history, and menu commands follow the focused window while another opens. Tab dragging stays within its window, and new windows use available space beside an existing one.",
      "- **Keep Worker settings and Chat input current.** Customize saves replacement models, instructions, and Role edits reliably. Role reads can be retried, and keyboard focus returns to the editor. Chat suggestions respect Shift–Return and Shift–Tab, reveal the chosen command or Worker mention, and keep input-method composition intact in model pickers. Typing a draft skips unnecessary model catalog checks.",
      "- **Use less memory in image-heavy Chats.** Generated pictures load near the visible conversation and release preview memory when scrolled away or hidden. A picture saved to the folder can still be shown if its local preview is missing. Reopened Chat file links resolve against the current folder.",
      "- **Type naturally in the Browser pane.** Confirming composed text in the address bar or Find in Page keeps the text in the field. History suggestions wait for a pause in typing, and late results stay dismissed.",
      "- **Updated dependencies.** This build includes security updates for file pattern matching, archive handling, WebSocket connections, and process launching.",
      "- **Lighter startup and tab switching.** Sample Connected Folders load only for the demo. File selections and search edits skip rebuilding saved tab histories.",
    );
  }
  if (version === "0.3.3") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Dock icon.** On macOS Tahoe, AmpleFile uses its layered app icon. The manila folder fills the icon without the extra gray frame.",
      "- **Info and History.** Smart Search fits on one line in Info. A gray minus shows when it’s off, and clicking it turns it on. Undo and Restore are the same size in History.",
      "- **AI Models.** Provider Connections is at the top of both This Worker and AmpleFile Agent. Saved provider rows start collapsed, and **+ Connect Provider** is in the section heading.",
    );
  }
  if (version === "0.3.4") {
    lines.push(
      "",
      "## What’s new",
      "",
      "- **Faster Worker replies in large folders.** The restore points History takes before and after each reply read only the files that may have changed, not every file in the Connected Folder. Restores and Undo still compare every file they touch.",
      "- **Online-only files stay in the cloud.** History no longer downloads iCloud Drive or Google Drive files that are online-only. If a Worker changes one, the reply’s changes list it, but Undo leaves it as it is, since History never had its earlier version. Restoring an older restore point still downloads the files it needs.",
      "- **Less reloading.** Opening or closing a panel, copying or moving files, switching tabs, and minimizing a window no longer reload the folder or the open Chats. A folder you open is listed once, and a Worker Chat is read again only when it has changed.",
      "- **Long Chats open faster.** A long Worker Chat opens at its newest 50 messages. **Load Earlier Messages** shows more without losing your place.",
      "- **Large folders and long lists.** Searching a very large folder reads it once, not once per page of results. A long Chat resolves its file links in one pass, and History and the Trash load faster when they hold many entries.",
      "- **Quieter in the background.** A Chat in a tab behind checks its work every 45 seconds instead of every 2, and the AmpleFile Agent popover stops checking while it’s hidden. The main window starts with less code to load.",
      "- **Faster `amplefile` commands.** A command sent while AmpleFile is running hands off to it without loading the whole app first.",
      "- **Fixes.** Shift–Up and Shift–Down in the Trash extend a selection from its moving end. A bare file name in a Chat links to the right file.",
    );
  }
  if (version === "0.3.5") {
    lines.push(
      "",
      "## What’s fixed",
      "",
      "- **Clean `amplefile` output when AmpleFile isn’t running.** A command that has to start AmpleFile no longer prints the app’s own startup messages ahead of its answer, so `--json` output is always valid JSON. The command also returns as soon as it has its answer, instead of waiting for the AmpleFile it started to close.",
      "- **A failed start answers the command.** If AmpleFile can’t start for a command, the command ends at once with the reason, instead of waiting up to 30 minutes.",
    );
  }
  if (feed.stage === "bridge" && sameRepository(target, feed.separate)) {
    lines.push(
      "",
      `This is the last release published here. ${productName} ${version} checks https://github.com/${feed.source.slug}/releases for updates, and later releases are published there.`,
    );
  }
  return lines.join("\n");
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

function isReleaseVersion(value) {
  return /^v?\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.test(String(value ?? "").trim());
}

function parseReleaseVersion(value) {
  const match = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/.exec(String(value ?? "").trim());
  if (!match) throw new Error(`${JSON.stringify(value)} is not a release version.`);
  return { core: [Number(match[1]), Number(match[2]), Number(match[3])], prerelease: match[4] ?? "" };
}

function assertMacRelease(repository, release) {
  if (!release.feed) {
    throw new Error(
      `${repository.slug} serves ${release.tag} as its latest release, and it carries no AmpleFile Mac release manifest, `
      + "so the feed its installed copies check is unknown.",
    );
  }
}

function assertSourceFeedRelease(source, release) {
  if (!release.feed || !sameRepository(release.feed, source)) {
    throw new Error(
      `${source.slug} serves ${release.tag} as its latest release, and it is not an AmpleFile Mac release that checks ${source.slug}. `
      + "Installed copies are offered whatever is marked latest there. If a Mac release is already published there, mark it latest again "
      + `(gh release edit v<version> --repo ${source.slug} --latest); otherwise make ${release.tag} a prerelease `
      + `(gh release edit ${release.tag} --repo ${source.slug} --prerelease).`,
    );
  }
}

function describe(repository) {
  return repository?.owner && repository?.repo ? `${repository.owner}/${repository.repo}` : "an unknown feed";
}
