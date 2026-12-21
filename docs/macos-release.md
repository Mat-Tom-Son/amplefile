# macOS release runbook

This runbook publishes the Apple-silicon AmpleFile desktop release to GitHub Releases in the source repository, [`Mat-Tom-Son/amplefile`](https://github.com/Mat-Tom-Son/amplefile), which also holds the source and the release tags. It is the feed installed copies check. Versions 0.1.0 through 0.1.4 check [`Mat-Tom-Son/amplefile-mac-releases`](https://github.com/Mat-Tom-Son/amplefile-mac-releases), whose last release, 0.1.5, checks the source repository; nothing more is published there.

## One-time workstation setup

Prepare the [native Mac toolchain and model cache](native-macos.md#prepare-the-mac) first. Mac packages require Apple silicon and macOS 14.0 or later. Keep `package.json` and both root entries in `package-lock.json` at the same stable version. Use a higher version that has no existing tag.

1. Install the `Developer ID Application: James Thompson (464JD5K8DC)` certificate and private key in the login Keychain.
2. Store notarization credentials with `xcrun notarytool store-credentials`. The release workstation's profile is `kai-workspace-notary`; a profile name is only a local label.
3. Create ignored `.env.macos.local` using the non-secret variable template in [macOS build and release lane](macos-build.md).
4. Confirm `gh auth status` uses the `Mat-Tom-Son` account and that the Mac feed repository is public.

Do not export or commit the certificate, private key, app-specific password, or notary credentials.

## Update feed

A distribution checks the repository named in its signed `Contents/Resources/app-update.yml`. The Rust packager writes this file in the JSON subset of YAML. Electron versions use the same configuration keys. Local Smoke and the app-only candidate omit that file and cannot contact the production update feed. The archiver always runs with `--publish never`. Only the guarded publisher uploads artifacts.

`scripts/mac-release-feed.cjs` requires `macUpdateFeedStage` to be
`source-repository` and rejects the retired bridge repository. It makes both decisions the same, for the
builder configuration, every release script, and the website: the source
repository, from `src/shared/product-identity.json`. The release manifest
records the feed its packaged app checks (`feed`); strict verification and the
publisher refuse a manifest or `app-update.yml` that names another.

### How an installed copy reads a feed

Rust reads `AmpleFile-mac-release-manifest.json` from the latest public release. The [native updater](native-macos.md#update-and-restart) validates the repository, architecture, runtime, version, minimum macOS and exact archive. After download, the person explicitly confirms a restart. Squirrel.Mac checks the signed replacement. Keep the native manifest and the Electron metadata together on every public release.

The Electron updater runs with prereleases off. On each check it asks github.com,
anonymously, for the repository's `releases.atom`, then for
`releases/latest`, and downloads `latest-mac.yml` from the release GitHub
marks latest. It offers that version when it is higher than its own.

- Drafts, prereleases, and tags without a release are never offered.
- A repository with no latest release is an error, not "up to date": the
  check ends with "Update check failed." A repository whose only releases
  are prereleases, as the source repository's Linux releases (`linux-*`) are,
  is in that state, however many tags it has.
- Whatever is marked latest is what every copy is offered. A latest release
  without `latest-mac.yml` fails every check. Once copies check the source
  repository, every other release there has to be a prerelease, never the
  latest release: see [Release ownership](#release-ownership).

`npm run desktop:verify:feed:mac` checks the Electron metadata and the native latest-manifest endpoint independently. They must name the same release and ZIP. On a Rust release the command matches the exact size and SHA-256 of the served `latest-mac.yml` against the public manifest. It checks the archive sizes, required Darwin version and Electron download information. The version in this checkout must identify the Rust runtime and macOS minimum. You can still inspect a previous Electron release with a legacy manifest. Add `-- --version <version>` to require a specific version.

### What the publisher checks about the feed

Besides the source, receipt, and artifact checks in
[Release procedure](#release-procedure), the publisher refuses a publication
installed copies would not be offered.

- The repository must be public.
- Its latest release, when it has one, must be an AmpleFile Mac release whose
  manifest names this repository as its feed; anything else marked latest is
  refused with the command that fixes it. The version must be higher than
  that release's.
- After publication the repository must serve this release as its latest.
- The release attaches to the annotated `v<version>` tag that already exists:
  the draft is created with `--verify-tag` and no target, so GitHub cannot
  create a tag, and the publisher confirms afterwards that the annotated tag
  object is the one it verified before upload.
- A published release is never replaced, and a draft left behind by an
  interrupted run is refused until it is deleted.

## Release workflow and checkpoints

Use `npm run desktop:rc:mac` for ordinary packaged interaction testing. It
Developer ID-signs and notarizes only the app under `out/mac-rc`, avoiding DMG
and ZIP compression, the second Apple notarization wait, and publication. It deliberately omits the updater configuration. Check the full distribution to verify update enrollment.

The full distribution lane records these timed stages under ignored `out/`:

1. Smart Search model and DMG artwork preparation;
2. app packaging, Developer ID signing, app notarization, DMG/ZIP creation;
3. packaged-asset verification;
4. DMG signing, notarization, stapling, and updater-metadata refresh;
5. release-manifest generation;
6. strict application, DMG, updater, manifest, and checksum verification.

The build checkpoint is a recovery aid. `npm run desktop:release:mac:status`
checks the source and release environment, local verification receipt, signed
app and files recorded by the completed stages. It reads the bundle without
running its programs or changing the checkpoint. A compatible checkpoint
names the next unfinished stage or confirms that the local build is complete.
Resume also runs the packaged CLI, Engine and Smart Search worker to verify
their behavior. Local Smoke removes the signed checkpoint before replacing
the files in `out/builder`.

The separate local verification receipt records a successful full check of the
exact release SHA. Publication requires both, along with canonical pushed
`main` and its matching annotated source tag, before upload and again immediately
before publishing the draft. It independently runs strict artifact verification.
These requirements also apply to direct publisher invocation. Never commit or
hand-edit either receipt.

For a routine release, finish review, fixes, versioning, and release notes,
merge to `main`, and run local verification on the final exact commit before
building. An identical tree at a different SHA does not inherit the local
check receipt. Do not edit source or run dependency installs during packaging.
The full signed build requires successful local verification before starting.
Only a compatible `:resume` checkpoint from after the current receipt completed
may preserve signing and notarization. A fresh check reinstalls dependencies
and requires a subsequent fresh distribution build. The same Node/npm versions
and dependency state must remain in place; hidden lockfile hashes detect
ordinary dependency changes. A shared per-worktree lock serializes local
checks, all macOS builds, and publication to prevent preparation or installs
from racing packaging. The app-only RC lane needs no receipt, but holds the same lock for preparation.
This is a record from a trusted release workstation, not a tamper-resistant
attestation: hidden lockfiles detect ordinary npm installation drift, not manual
edits to installed package files. Do not edit installed dependencies between
verification and packaging.
GitHub Actions is off in the source repository; publication uses the local
receipt and checks source identity directly. Release-tooling-only changes need
focused regression tests and normal local checks, not a version bump or an
Apple submission.

## Release procedure

1. Check both local and remote tags before selecting a higher unused version.
   If tag creation fails, never push an existing tag as a fallback. Complete
   review and fixes. Check the release notes in `scripts/mac-release-publication.mjs`
   against the [Mac upgrade guidance](native-macos.md#upgrading-from-electron).
   Then merge and push the final release commit to canonical `main` in
   `Mat-Tom-Son/amplefile`.
2. On an Apple-silicon Mac with Node 24, supported npm, and Google Chrome
   installed for real CSS tests, run the complete local release check from that
   clean committed checkout:

   ```bash
   npm run desktop:release:mac:check
   ```

   It executes these stages in order:

   - `npm ci`;
   - `npm run check`;
   - the complete unsharded `npm test`;
   - `npm run desktop:prepare` for the Electron reference
   - `npm run desktop:check:native:mac` for the Rust workspace and Mac assembler.

   Success writes ignored `out/release-checks/local-verification.json` with the
   exact SHA, tree, build-input fingerprint, Node, npm, Cargo, Rust, CMake, Xcode, SDK, dependency
   lockfile hashes, and every successful stage. The install stages explicitly
   use `--ignore-scripts=false --dry-run=false --include=dev` with `/bin/sh`;
   test-filter environment flags are cleared so the full suite runs. Starting
   a new run invalidates any old receipt; failure or a source change during
   the checks cannot leave valid success evidence. A local
   failure before tagging means fix the cause, commit, and rerun the check;
   it does not by itself consume a version. Inspect a saved receipt read-only:

   ```bash
   npm run desktop:release:mac:check -- --status
   ```

   Run local verification again after any commit change, including a merge
   whose tree is identical. Do not copy or hand-edit a receipt to qualify a
   different commit. GitHub Actions results are not substitutes for this
   receipt and are not a publication dependency.
3. After the check succeeds, build the complete signed/notarized distribution
   candidate under the same Node/npm toolchain, keeping source and dependencies
   unchanged during packaging:

   ```bash
   npm run desktop:make:mac:release
   ```

   Exercise the candidate's required native QA. If fixes change the source,
   commit them, run local verification again, and build a fresh candidate
   before tagging. Review dependency audit results separately with
   `npm audit --audit-level=high` as part of release review.
4. Create and push the annotated source tag for the checked release commit.
   Nothing else may be merged to `main` from the push of the release commit
   until publication has finished. The publisher requires `origin/main` to be
   the tagged commit. The following commands read the version from the release
   checkout and stop before tagging if `main` has moved.

   ```bash
   version=$(node -p 'require("./package.json").version') &&
     git fetch origin main &&
     test "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" &&
     git tag -a "v$version" -m "amplefile $version" &&
     git push origin "refs/tags/v$version:refs/tags/v$version"
   ```

   GitHub Actions is off, so pushing the tag starts no remote workflow.
   Publication verifies the package version, annotated tag, and canonical source
   identity directly. `npm run desktop:release:mac:ci` is an optional
   diagnostic for the dormant workflows.
5. Confirm the build checkpoint and local receipt still match, and that the
   status command names `Mat-Tom-Son/amplefile` as the feed. Then publish through the resume lane without
   repeating completed Apple work:

   ```bash
   npm run desktop:release:mac:status
   npm run desktop:release:mac:check -- --status
   npm run desktop:release:mac:resume
   ```

   For a fresh build-and-publish after local verification and tagging, use
   `npm run desktop:release:mac` instead. If a build or pre-publication check is
   interrupted, inspect status before retrying. Changed source, version,
   architecture, Node runtime, signing identity, feed, or artifact bytes require
   a fresh build. Changed source, Node/npm, or dependencies also requires
   fresh local verification. Every
   fresh local check requires a subsequent fresh build. A draft already
   created on GitHub is intentionally not overwritten by resume; apply the
   failed-draft recovery rule below before retrying publication.
6. Confirm the command reports a public, non-draft `v<version>` release with
   the DMG, ZIP, both blockmaps, `latest-mac.yml`, checksums, and both
   manifests, in `Mat-Tom-Son/amplefile`. Then read the feed
   as an installed copy does:

   ```bash
   version=$(node -p 'require("./package.json").version') &&
     npm run desktop:verify:feed:mac -- --version "$version"
   ```
7. When installation is authorized, install or update the app and verify it:

   ```bash
   npm run desktop:verify:installed:mac
   ```

8. Open AmpleFile normally and check **Settings > About** and
   **AmpleFile > Check for Updates...**. If the person reserved the update
   click, verify the installed lower version offers the new version and leave
   installation to them; do not report the new version as installed.

The publisher refuses a dirty/unpushed source tree, a mismatched annotated
source tag, a private source repository, an existing release or draft for
the tag, a publication that breaks [feed continuity](#what-the-publisher-checks-about-the-feed),
missing or stale local verification, changed Node/npm or dependency state, an
incompatible signed artifact checkpoint or one begun before local checks passed,
an unsigned manifest, a missing asset, or any remote size/digest mismatch.
It does not inspect or require GitHub Actions status. Installer-only artwork is generated under
ignored `out/` build output so the release build cannot dirty its own checkout.
The publisher uploads a draft first and verifies every asset's GitHub SHA-256
against the local file. Immediately before making it public, it rechecks the
local receipt, canonical source identity, signed artifact evidence, both update feeds,
and the complete set of draft asset names, sizes, and digests. Direct
publisher invocation has the same checks.

## Updater evidence

Test the Electron-to-Rust transition from a lower signed installation. The next update from a signed Rust installation must exercise the native manifest reader, the download and restart confirmation, and replacement by ShipIt. A structural package, an app-only candidate and a mock release server cannot establish these public-feed transitions. Confirm the public download page reflects the macOS minimum when publishing the new package.

Repeat a lower-version-to-current installed update whenever updater code, Electron, Electron Builder, signing identity, bundle id, feed, artifact names, or Squirrel.Mac behavior changes.

The accepted proof must show:

- the lower app is Developer ID-signed, notarized, stapled, and installed under `/Applications`;
- `Contents/Resources/app-update.yml` in the lower app names `Mat-Tom-Son/amplefile`;
- the lower app's **AmpleFile > Check for Updates...** command offers the expected higher version and the Settings update surface reports the same state;
- the downloaded ZIP SHA-256 equals the published GitHub asset digest, recorded before the confirmed restart clears the native cache;
- AmpleFile shuts down, replaces the app, and relaunches at the higher version;
- `npm run desktop:verify:installed:mac` passes;
- a full quit and reopen does not ask for repeated Keychain passwords.

Record the two versions, date, and output of `npm run desktop:verify:feed:mac` with the release evidence.

## Recovery rules

- Never replace assets in a published release. Correct a bad release with a higher shared version.
- Never move, reuse, or delete a failed candidate's pushed source tag. It is immutable evidence even when no Mac-feed draft or public release exists; a correction to tagged source requires a higher version, release commit, and tag. Before tagging, fix an ordinary local-check failure, commit, and rerun verification without consuming a version. GitHub Actions status does not determine publication eligibility.
- A failed draft may be deleted only after confirming it was never published or consumed by an installed app (`gh release view v<version> --repo Mat-Tom-Son/amplefile --json isDraft`). Delete a draft or release without `--cleanup-tag`, which would delete the source tag: `gh release delete v<version> --repo Mat-Tom-Son/amplefile --yes`.
- Inspect `npm run desktop:release:mac:check -- --status` for the exact-commit local receipt and `npm run desktop:release:mac:status` for the build before retrying. If its checkpoint is compatible, use the matching `:resume` build/release command instead of rebuilding the app and repeating notarization.
- If a build fails inside DMG finalization before its checkpoint is written, the resumable lane reruns the finalizer. It detects an already valid signed/stapled DMG and refreshes only updater metadata.
- If notarization fails with `HTTP status code: 403. A required agreement is missing or has expired`, Apple has published an agreement the team has not accepted. The team's Account Holder accepts it at developer.apple.com/account, where it may take a few minutes to appear. Apple can take several more minutes to honor it: `xcrun notarytool history --keychain-profile <profile>` reports "Successfully received submission history." once it does. Then resume with `npm run desktop:make:mac:release:resume`. The local receipt stays valid because nothing in the checkout changed.
- Never rename or install `AmpleFile Local Smoke.app` over the production app. A user-data override does not isolate Keychain; use the signed candidate or a disposable macOS account for interactive testing.
- For repeated Keychain prompts, check which app and signing identity macOS names. Keep the [Safe Storage reset](macos-build.md#keychain-behavior) limited to Electron recovery. It deletes legacy credentials. For the Rust app, follow the [Image Provider setup](native-macos.md#upgrading-from-electron). Never request the Keychain secret with `security ... -g`.
- The current public lane is arm64 only. Do not publish x64 until an Intel Mac passes launch and updater smoke.

## Release ownership

The source repository owns code, exact release tags, issues, and documentation, and its GitHub Releases are the Mac update feed. `Mat-Tom-Son/amplefile-mac-releases` stays public, under its name, with 0.1.5 as its latest release, for copies through 0.1.4 that have not updated yet; deleting, renaming, or making it private strands them. The publisher checks that the bridge is public, is latest there, and names the source repository as its update feed before upload and publication. Do not develop or hand-edit release metadata in either repository's releases, and do not add a competing tag publisher.

The source repository's GitHub Releases also hold Linux prereleases, tagged `linux-*` (the earlier ones `linux-test-*`). Its latest release is what every installed Mac copy from 0.1.5 on is offered, so two rules hold for anything else published in it:

- A Linux preview is published as a prerelease and never as the latest release. `gh release create` marks a release latest unless it is given `--prerelease` or `--latest=false`. If one does take latest, every Mac copy's update check fails until it is undone: mark the last Mac release latest again with `gh release edit v<version> --repo Mat-Tom-Son/amplefile --latest`, or make the other release a prerelease with `gh release edit <tag> --repo Mat-Tom-Son/amplefile --prerelease`. Then confirm with `npm run desktop:verify:feed:mac`. The Mac publisher refuses to publish while a release that is not a Mac release is latest there, and checks after publishing that its own release is.
- The updater reads only the latest release. If Linux ever gets an updater feed of its own in this repository, both platforms have to ship in the same release for each version, with `latest-mac.yml` and the Linux update metadata as assets of that one release.
