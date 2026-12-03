# macOS release runbook

This runbook publishes the Apple-silicon AmpleFile desktop release to GitHub Releases in the source repository, [`Mat-Tom-Son/amplefile`](https://github.com/Mat-Tom-Son/amplefile), which also holds the source and the release tags. It is the feed every version from 0.1.5 on checks. Versions 0.1.0 through 0.1.4 check the separate public feed at [`Mat-Tom-Son/amplefile-mac-releases`](https://github.com/Mat-Tom-Son/amplefile-mac-releases), whose last release is the bridge, 0.1.5.

[Update feed](#update-feed) describes the stages, and [Moving the feed to the source repository](#moving-the-feed-to-the-source-repository) is the procedure the feed moved by.

## One-time workstation setup

1. Install the `Developer ID Application: James Thompson (464JD5K8DC)` certificate and private key in the login Keychain.
2. Store notarization credentials with `xcrun notarytool store-credentials`. The release workstation's profile is `kai-workspace-notary`; a profile name is only a local label.
3. Create ignored `.env.macos.local` using the non-secret variable template in [macOS build and release lane](macos-build.md).
4. Confirm `gh auth status` uses the `Mat-Tom-Son` account and that the Mac feed repository is public.

Do not export or commit the certificate, private key, app-specific password, or notary credentials.

## Update feed

An installed copy checks one GitHub repository for updates: the one named in
its own `Contents/Resources/app-update.yml`. Electron Builder writes that file
when it packages the app, from the single `publish` entry in
`electron-builder.desktop.cjs`. Nothing overrides it at run time:
`desktop/src/updater.ts` never sets a feed. The build uploads nothing
(`--publish never`); `scripts/publish-mac-release.mjs` uploads the finished
artifacts with `gh`. So the feed a version checks is fixed when it is built,
and where a release is published is a separate decision.

`scripts/mac-release-feed.cjs` makes both decisions, for the builder
configuration and every release script, from the feed stage:
`macUpdateFeedStage` in `src/shared/product-identity.json`.

| Stage | The packaged app checks | The release is published to |
| --- | --- | --- |
| `separate-repository` | `Mat-Tom-Son/amplefile-mac-releases` | `Mat-Tom-Son/amplefile-mac-releases` |
| `bridge` | `Mat-Tom-Son/amplefile` | `Mat-Tom-Son/amplefile`, then `Mat-Tom-Son/amplefile-mac-releases` |
| `source-repository` | `Mat-Tom-Son/amplefile` | `Mat-Tom-Son/amplefile` |

**The checked-in stage is `source-repository`.** A release cut from this
source checks `Mat-Tom-Son/amplefile` and is published there alone. 0.1.5
was the bridge, published to both repositories; versions 0.1.0 through
0.1.4 check `Mat-Tom-Son/amplefile-mac-releases`.

`AMPLEFILE_MAC_RELEASE_OWNER` and `AMPLEFILE_MAC_RELEASE_REPO` name the
separate release repository in every stage; they never select the source
repository. `AMPLEFILE_MAC_UPDATE_FEED_STAGE` overrides the stage for a
candidate build, for example to inspect a bridge's `app-update.yml` from the
ad hoc lane. The publisher refuses an overridden stage: a public release uses
the stage its tagged source records. The build checkpoint and the release
manifest record the stage, the packaged feed (`feed`), and the publication
targets (`publishTargets`), so a candidate built in one stage cannot be
published in another.

### How an installed copy reads a feed

The updater runs with prereleases off. On each check it asks github.com,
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

`npm run desktop:verify:feed:mac` reads a feed the same way and prints the
version an installed copy would be offered. It reads the feed the checkout
packages; `-- --feed <owner>/<repo>` names another, and `-- --version
<version>` fails unless that version is offered.

### What the publisher checks about the feed

Besides the source, receipt, and artifact checks in
[Release procedure](#release-procedure), the publisher refuses a publication
that would leave installed copies on a feed that gets no further release. It
reads the latest release of both repositories and, from that release's
manifest, the feed its copies check.

- In every stage, the version must be higher than the latest release of each
  feed it is published to, each of those feeds must be public, and after
  publication each must serve this release as its latest.
- `separate-repository`: the separate repository's latest release must check
  the separate repository. Once a bridge is published, nothing more is
  published this way: the publisher refuses when any release in the
  separate repository names the source repository, latest or not, and when
  the source repository already serves a Mac release that checks it.
- `bridge`: the separate repository must have a release to bridge from. A
  run publishes to one feed. The first run publishes to the source
  repository, which nothing reads until a bridged copy is installed, and
  stops, saying what to check. Only a later run, which finds the identical
  release already served there, publishes to the separate repository; until
  then nothing, not even a draft, is created in it. That later run also
  requires the source repository to serve the bridge as its latest release,
  before the upload and again immediately before publication: if another
  release took "latest" during the pause, it refuses and says to mark the
  bridge latest again. A second bridge needs
  `AMPLEFILE_MAC_REPLACE_BRIDGE=v<bridge version>`, naming the bridge it
  replaces.
- `source-repository`: the separate repository's latest release must already
  check the source repository, and the source repository must already serve
  a Mac release. A release that skips the bridge is refused.
- In the source repository, the release attaches to the annotated
  `v<version>` tag that already exists: the draft is created with
  `--verify-tag` and no target, so GitHub cannot create a tag, and the
  publisher confirms afterwards that the annotated tag object is the one it
  verified before upload. The separate release repository has no source
  history; GitHub creates a lightweight `v<version>` tag on its `main` when
  the draft is published.
- A feed that already serves the identical assets is verified and skipped.
  A draft left behind by an interrupted run is refused until it is deleted,
  in either repository.

## Release workflow and checkpoints

Use `npm run desktop:rc:mac` for ordinary packaged interaction testing. It
Developer ID-signs and notarizes only the app under `out/mac-rc`, avoiding DMG
and ZIP compression, the second Apple notarization wait, and publication. It is
not updater evidence because unpacked Electron Builder output does not contain
the release updater metadata.

The full distribution lane records these timed stages under ignored `out/`:

1. desktop preparation;
2. app packaging, Developer ID signing, app notarization, DMG/ZIP creation;
3. packaged-asset verification;
4. DMG signing, notarization, stapling, and updater-metadata refresh;
5. release-manifest generation;
6. strict application, DMG, updater, manifest, and checksum verification.

The build checkpoint is a recovery aid. Resume validates its source/configuration
fingerprint, non-secret release environment, signed app, and artifact receipts.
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

## Release record

- **0.1.0**, the first public AmpleFile release, was published to
  `Mat-Tom-Son/amplefile-mac-releases` on November 7, 2026, from the
  annotated source tag `v0.1.0` (commit `7ea62a0`). It is an arm64 DMG and ZIP
  with blockmaps, `latest-mac.yml`, checksums, and both manifests.
- The signed app uses `com.amplefile.desktop`, the `AmpleFile`
  application-data profile, and only the `Mat-Tom-Son/amplefile-mac-releases`
  feed. A new install starts with an empty profile and is installed from its
  DMG.
- **0.1.1** was published to `Mat-Tom-Son/amplefile-mac-releases` on
  November 8, 2026, from the annotated source tag `v0.1.1` (commit
  `bd8f4e1`). It is the fresh-start release: the file manager is the only
  window layout, and the earlier apps, pages, Checks, Windows lanes, and
  older-product compatibility are gone. It carries the same assets as 0.1.0.
- The first in-place update, installed `0.1.0` to `0.1.1`, passed on
  November 8, 2026. See [Updater evidence](#updater-evidence).
- **0.1.2** was published to `Mat-Tom-Son/amplefile-mac-releases` on
  November 8, 2026, from the annotated source tag `v0.1.2` (commit
  `999292f`): the AmpleFile Agent name and the redrawn menu-bar chat.
- **0.1.3** was published to `Mat-Tom-Son/amplefile-mac-releases` on
  November 8, 2026, from the annotated source tag `v0.1.3` (commit
  `10cd011`): the G app icon, provider sign-in finished in the app, and a
  first run without Chrome.
- **0.1.4** was published to `Mat-Tom-Son/amplefile-mac-releases` on
  November 9, 2026, from the annotated source tag `v0.1.4` (commit
  `16eae93`): the renderer inside `app.asar`, the redrawn Chat, and an
  update staged before the app shuts down to install it.
- **0.1.5**, the bridge release, was published on November 10, 2026, from
  the annotated source tag `v0.1.5` (commit `360ed59`), first to
  `Mat-Tom-Son/amplefile` and then to `Mat-Tom-Son/amplefile-mac-releases`.
  Copies of it check `Mat-Tom-Son/amplefile`. It adds the update indicator
  at the foot of the sidebar, asks before an update restarts the app, and
  reworks the Skills & Extensions dialog.
- The update from the separate feed to the bridge, installed `0.1.4` to
  `0.1.5`, passed on November 10, 2026. See
  [Updater evidence](#updater-evidence).
- **0.1.6** was published to `Mat-Tom-Son/amplefile` alone on November 10,
  2026, from the annotated source tag `v0.1.6` (commit `86f3249`): the first
  release in the `source-repository` stage, with download links moved to
  the source repository and no other application change.
- The update from the bridge to the first release in the source repository,
  installed `0.1.5` to `0.1.6`, passed on November 10, 2026. Both proofs the
  feed move requires are recorded, and the move is complete. See
  [Updater evidence](#updater-evidence).
- **0.1.7** was published to `Mat-Tom-Son/amplefile` on November 10, 2026,
  from the annotated source tag `v0.1.7` (commit `1f5579e`): the Browser
  pane, which shows the built-in browser's pages in the window; Chrome
  removed from the included tools, leaving four; and Organize moved from the
  toolbar into the Action menu. The signed candidate was exercised on a
  temporary profile before publication; an installed update from `0.1.6` to
  `0.1.7` is not recorded here.
- **0.1.8** was published to `Mat-Tom-Son/amplefile` on November 19, 2026,
  from the annotated source tag `v0.1.8` (commit `360d78e`): the message
  box's menus kept inside the panel, the reasoning levels reachable from the
  keyboard, and a narrow command list that gives each description its own
  line. The signed candidate launched on a temporary profile and read the
  source repository's feed before publication; an installed update from
  `0.1.7` to `0.1.8` is not recorded here.
- **0.1.9** was published to `Mat-Tom-Son/amplefile` on November 23, 2026,
  from the annotated source tag `v0.1.9` (commit `5e9807a`): the window as a
  full file manager on the Mac, with any folder on the computer, Drives with
  Eject, the system Trash, folder tabs, and more than one window, and Finder's
  Open With for folders. The signed candidate was not launched before
  publication. `npm run desktop:verify:feed:mac -- --version 0.1.9` reported
  that the source repository's feed offers it; an installed update from
  `0.1.8` to `0.1.9` is not recorded here.
- **0.2.0** was published to `Mat-Tom-Son/amplefile` on November 23, 2026,
  from the annotated source tag `v0.2.0` (commit `fd9d82b`): Cut in one
  window and paste as a move in another, moves and Merge that keep the
  original when a copy across disks would lose checked metadata, Extract that
  places a single item beside its archive and carries a download's
  quarantine mark, Mac packages opened as one item, and Eject that checks
  every volume leaving with the disk. An installed update from `0.1.9` to
  `0.2.0` is not recorded here.
- **0.2.1** was published to `Mat-Tom-Son/amplefile` on November 24, 2026,
  from the annotated source tag `v0.2.1` (commit `5c0626b`): Pi 1.6.0 with
  GPT‑6.2 Sol and Astra in the ChatGPT sign-in catalog, AI Models settings
  that save a model choice at once, and fixes to moves, restoring from
  Recently Deleted, undo, failed Chat drafts, and browser tabs' windows. An
  installed update from `0.2.0` to `0.2.1` is not recorded here.
- **0.2.3** was published to `Mat-Tom-Son/amplefile` on November 25, 2026,
  from the annotated source tag `v0.2.3` (commit `da95fed`): the shared work
  the Linux preview gained after 0.2.1 (Get Info, Undo of a Worker's changes
  that keeps later edits, copies into a Connected Folder made as the window
  makes them, names over 240 characters refused, and the desktop IPC
  contract declared once). Its version matches the Linux 0.2.3 preview with
  the same changes; there is no Mac 0.2.2. The first build stopped at app
  notarization because the notary profile was missing from the Keychain;
  once it was restored, `npm run desktop:make:mac:release:resume` continued
  from packaging. Before tagging, a copy of the signed candidate launched on
  its own profile at 0.2.3 and reported itself up to date from the source
  repository. `npm run desktop:verify:feed:mac -- --version 0.2.3` reported
  that the feed offers it; an installed update from `0.2.1` to `0.2.3` is not
  recorded here.
- **0.2.4** was published to `Mat-Tom-Son/amplefile` on November 25, 2026,
  from the annotated source tag `v0.2.4` (commit `bf32f95`): Open Terminal
  Here on the Mac, which opens a new Terminal window in a folder from File,
  the folder background menu, a folder's own menu, and the sidebar's folder
  menus. The first build stopped in desktop preparation on an intermittent
  check in the built-in browser smoke (a tab count one higher than expected
  after a popup's blocked `window.open`); a fresh build passed. Before
  tagging, a copy of the signed candidate launched on its own profile at
  0.2.4, opened Terminal through Open Terminal Here, refused a file and a
  `..` path, and reported itself up to date from the source repository.
  `npm run desktop:verify:feed:mac -- --version 0.2.4` reported that the
  feed offers it; an installed update from `0.2.3` to `0.2.4` is not recorded
  here.
- **0.2.5** was published to `Mat-Tom-Son/amplefile` on November 25, 2026,
  from the annotated source tag `v0.2.5` (commit `2aa47e6`, PR 55). It
  carries folder watches that count only content changes and give a file
  that arrives during a run one follow-up run (PR 54). It also carries PR 53:
  - Automation runs started from the CLI that return at admission, with
    `automations status` and `automations wait`;
  - turn failures named by their cause;
  - `--request-id` with `receipts show`;
  - Automation authoring guidance that follows the validator.

  Both PRs had independent reviews and re-reviews before merging. The
  release check, the signed build, app and DMG notarization, and strict
  verification all passed on their first run. Before tagging, the signed
  candidate's packaged `amplefile` command, launched on its own profile,
  reported 0.2.5 and showed `automations status` and `automations wait`, the
  version-6 authoring guide, and `receipts show`.
  `npm run desktop:verify:feed:mac -- --version 0.2.5` reported that the feed
  offers it; an installed update from `0.2.4` to `0.2.5` is not recorded here.
  `npm audit --audit-level=high` reported two high findings, both in
  `image-size`, reached through `pptxgenjs` (used by the Documents tool);
  neither is new in this release.
- **0.2.6** was published to `Mat-Tom-Son/amplefile` on November 26, 2026,
  from the annotated source tag `v0.2.6` (commit `d1121b5`, PR 61). It
  carries the fixes from the 0.2.5 end-to-end run (PR 58):
  - names that begin or end with a space restored, renamed, moved, and
    deleted exactly;
  - an answer to a Worker's question accepted while the asking turn
    finishes, continuing the Chat once;
  - file and folder names in `amplefile search`, up to 500;
  - `amplefile tools remove-skill`, through Recently Deleted;
  - `--json` for the command's own errors;
  - an owner-only credentials file and backup.

  PR 61 added the command line's end-to-end tests from the Linux preview,
  which run the real Mac command. The version matches the Linux 0.2.6
  preview. The first release check failed on one test,
  `tests/application-appearance-surfaces.test.ts`: headless Chrome printed
  the complete page, then ended with its own teardown error. A second check
  passed. The signed build, app and DMG notarization, and strict
  verification passed on their first run. Before tagging, the signed
  candidate's packaged `amplefile` command reported its own errors as one
  JSON object with `--json`, and as one plain line without it, keeping the
  exit code. `npm run desktop:verify:feed:mac -- --version 0.2.6` reported
  that the feed offers it; an installed update from `0.2.5` to `0.2.6` is
  not recorded here. `npm audit --audit-level=high` reported the same two
  `image-size` findings as 0.2.5.
- **0.2.7** was published to `Mat-Tom-Son/amplefile` on November 28, 2026,
  from the annotated source tag `v0.2.7` (commit `f414d88`, PR 67). It
  carries:
  - search that keeps going to the end, with Stop and Keep Searching, and
    Connected Folder search that finds names past the first 20,000 items;
    notices that say what a cross-disk move or a stopped reply really did;
    Set Up for Me offered once per Connected Folder; delegated questions and
    results delivered once, with `--parent-task` on reads; and Service
    Connection sign-in status (PR 64);
  - a new window that shows, and sends to, its own folder from its first
    frame (PR 65);
  - Connect This Folder in a card under Info outside a Connected Folder
    (PR 66);
  - one runner for the real-CSS tests that reads the result whatever
    Chrome's exit code (PR 63).

  PR 63 had independent reviews on the PR; PRs 64 and 65 were reviewed in
  their authoring session. The release check (2,364 passed, 3 skipped),
  the signed build, app and DMG notarization, and strict verification all
  passed on their first run. Before tagging, the signed candidate reported
  0.2.7, its `app-update.yml` named `Mat-Tom-Son/amplefile`, and its
  packaged `amplefile` command listed `--parent-task` on `chat wait`.
  `npm run desktop:verify:feed:mac -- --version 0.2.7` reported that the
  feed offers it; an installed update from `0.2.6` to `0.2.7` is not
  recorded here. `npm audit --audit-level=high` reported the same two
  `image-size` findings as 0.2.5.
- **0.2.8** was published to `Mat-Tom-Son/amplefile` on November 28, 2026,
  from the annotated source tag `v0.2.8` (commit `650fd11`, PR 71). It
  carries PR 69:
  - an index of each Connected Folder's files and Chats, kept on this
    computer, with **Best Matches** in Search, `amplefile search --ranked`,
    and the index's status and **Related** files in Info;
  - Roles (`.amplefile/role.json`), the `connected-folders role` verbs, the
    Role in Info and the `@` menu, and Roles in turn context;
  - the `recall` tool for Workers, with tree scope over nested Connected
    Folders' files, and `amplefile search --everywhere --ranked`;
  - the `@` menu in the window's Chat composer;
  - a session's model chosen only after Pi has settled which providers are
    connected.

  PR 69 had five independent reviews recorded on the PR, each followed by
  fixes, the last saying merge and release. PR 70 is the release commit.
  The first release check failed on one test,
  `tests/turn-live-presentation.test.ts`, which waited 10 ms and then
  asserted a duration of at least 10 ms; PR 71 lengthened the wait, and the
  check on its merge commit passed. The signed build, app and DMG
  notarization, and strict verification passed on their first run. Before
  tagging, a copy of the signed candidate launched on its own profile at
  0.2.8, and its packaged `amplefile` command registered a folder, set a
  Role, found a note about an unsigned contract from the words "agreement
  awaiting signature" with `search --ranked` (a match by meaning alone), and
  returned the same hit grouped under the folder's Role with
  `search --everywhere --ranked`.
  `npm run desktop:verify:feed:mac -- --version 0.2.8` reported that the
  feed offers it; an installed update from `0.2.7` to `0.2.8` is not
  recorded here. `npm audit --audit-level=high` reported the same two
  `image-size` findings as 0.2.5.
- **0.2.9** was published to `Mat-Tom-Son/amplefile` on November 30, 2026,
  from the annotated source tag `v0.2.9` (commit `802c261`, PR 86). It
  carries PRs 73, 74 and 76 to 85:
  - the AmpleFile Agent's `recall` tool and an index of its own Chats;
  - search by meaning from a model shipped in the app (IBM Granite
    Embedding, run by llama.cpp in an index worker process), in place of
    macOS's own;
  - PDF text read with PDF.js in a reader process of its own, in place of
    the PDFKit helper;
  - **Settings → Search → Search by Meaning and Recall**, which turns the
    index off and deletes the indexes;
  - recall that releases only content eligible at that moment, Role saves
    that send only edited fields, one recorded outcome per input with no
    retries on a clock, Chat indexing that is read-only and bounded, index
    reads that never write, and coverage words that match the index's
    state.

  PR 75, an earlier attempt that also read pictures and scanned pages, was
  closed without merging after seven review rounds; PR 76 replaced its PDF
  part with a smaller design. PRs 77 to 84 answered an independent audit of
  `main`; each was written by one agent, read against its brief by another,
  and merged after that reviewer's own full `npm test` run on the merged
  commit. The release check on `802c261` passed first time (2,544 tests,
  2,541 passed, 3 skipped), as did the signed build, app and DMG
  notarization, and strict verification.

  Before tagging, a copy of the signed candidate launched on its own
  profile at 0.2.9. Through its packaged `amplefile` command it registered a
  folder of twelve notes, a source file and a PDF; found the note about an
  unsigned contract from the words "agreement awaiting signature" with
  `search --ranked` (a match by meaning alone, coverage `hybrid` with the
  Granite model); and found a word that appears only in the PDF, on its
  page. With the index worker running, ending the candidate's main process
  with `kill -9` left no worker half a second later. A first attempt to
  drive the candidate with a scratch `HOME` hung in the command's own
  launch and was not investigated; the run above used the ordinary `HOME`
  with `AMPLEFILE_DESKTOP_STATE_DIR` and `AMPLEFILE_CLI_STATE_DIR` set.

  The day before, the ad hoc Local Smoke build of `main` at `30961b6` ran a
  ten-scenario resource test and ten behaviour checks on a 36 GiB M5 Max;
  its figures are in [the index guide's known
  limits](index-and-recall.md#known-limits). Not verified for this release:
  any Mac with 8 GB of memory, macOS 12 or 13 (where ranking is by words),
  a live model turn using `recall`, and an installed update from `0.2.8`
  to `0.2.9`. An index made by 0.2.8 is of an older schema and is rebuilt
  on first use; that path was exercised on a constructed index, not on an
  installed profile.

  `npm run desktop:verify:feed:mac -- --version 0.2.9` reported that the
  feed offers it. `npm audit --audit-level=high` reported ten findings, two
  of them high, the same two `image-size` findings as 0.2.5.

- **0.3.0** was published for Apple-silicon Macs on November 30, 2026,
  from annotated tag `v0.3.0` (commit `a844de9`, PRs 88 and 89).
  Smart Search reads English text in pictures and scans, searches additional
  document formats, and shows progress and per-folder controls in Info.
  [Download and release notes](https://github.com/Mat-Tom-Son/amplefile/releases/tag/v0.3.0).

  The exact-commit release check passed with 2,552 tests passing and three
  skipped. Its first run stopped during temporary-directory cleanup in an
  Automation test. The focused test file passed three consecutive runs and
  the full check then passed on the same commit. Both the app and DMG passed
  Developer ID, notarization, stapling and Gatekeeper verification. A copy of
  the signed app on a disposable profile found a phrase on scanned PDF page 77,
  a TIFF match on page 3, an email excerpt with the original punctuation and
  a paraphrased query’s top match on line 1.

  All eight published assets matched local sizes and SHA-256 digests.
  The public updater feed offered 0.3.0 from `v0.3.0`. An in-place
  installation over 0.2.9 was not exercised. The dependency audit reported
  the same two high and eight moderate findings recorded for 0.2.9. The
  checked-in [image-size patch](../patches/included-tools/README.md)
  covers the advisories behind the high findings.

- **0.3.1** was published for Apple-silicon Macs on November 30, 2026,
  from annotated tag `v0.3.1` (commit `f21163e`, PRs 91–94).
  The release includes the search reader improvements and the Connected
  Folder Info and Customize redesign.
  [Download and release notes](https://github.com/Mat-Tom-Son/amplefile/releases/tag/v0.3.1).

  The exact-commit release check passed with 2,568 tests passing and three
  skipped. An earlier check found that an Automation test could remove its
  scratch state while a held run was still finishing. PR 94 makes the test
  wait for that run to settle. The app and DMG passed Developer ID,
  notarization, stapling, and Gatekeeper verification.

  On a fresh, isolated profile, the signed app indexed a big-endian UTF-16
  export and a scanned PDF with a selectable footer. Hybrid search found
  the export text and the scanned phrase on page 1. In two windows, the
  Smart Search controls reflected changes across windows, and saved Worker
  instructions appeared when Customize opened in the other window.

  All eight published assets matched their local sizes and SHA-256 digests.
  The public feed and a signed copy of 0.3.0 both offered 0.3.1. The updater
  check ended at the offer. The dependency audit reported the same two high
  and eight moderate findings as 0.3.0. The checked-in
  [image-size patch](../patches/included-tools/README.md) covers the advisories
  behind the high findings.

- **0.3.2** was published for Apple-silicon Macs on December 2, 2026,
  from annotated tag `v0.3.2` (commit `3f33e11`, PRs 96–113).
  Smart Search is opt-in per Connected Folder. This release fixes stale
  searches and missed Automation runs, moves the Worker change card to
  History, and improves folder tabs, windows, previews, Chat, and navigation.
  [Download and release notes](https://github.com/Mat-Tom-Son/amplefile/releases/tag/v0.3.2).

  The exact-commit check passed 2,646 tests running one file at a time;
  three platform- or mount-specific tests were skipped. The app and DMG
  passed Developer ID, notarization, staple, and Gatekeeper checks. In a
  fresh profile the signed app reported Smart Search off for a new Connected
  Folder and found its sample document with ordinary text search.

  The signed app contains the updated minimatch 11.0.10, tar 8.0.5, ws
  8.23.1, and cross-spawn 7.1.0. The dependency audit reported no findings
  for these packages. Two high package findings reflect the image-size
  advisories covered by the [reviewed parser patch](../patches/included-tools/README.md),
  and one moderate finding remains in the development dependency glob.

  All eight public assets matched their local sizes and SHA-256 digests.
  The public feed and a signed 0.3.1 copy on a disposable profile both
  offered 0.3.2. The updater check ended at the offer.

- **0.3.3** shipped for Apple-silicon Macs on December 2, 2026, from
  annotated tag `v0.3.3` at `773fde1` (PR 115). The Dock uses the native
  layered icon. In Info, Smart Search fits on one line and its icon shows
  when it is off. Undo and Restore have equal widths in History. In AI Models,
  Provider Connections appears first for This Worker and the AmpleFile Agent.
  Providers start collapsed and Connect Provider sits in the section header.
  [Download and release notes](https://github.com/Mat-Tom-Son/amplefile/releases/tag/v0.3.3).

  The exact-commit check used Node 24.18.0 and npm 11.16.0. Dependency
  installation took 11 seconds, repository and type checks 10 seconds, tests
  89 seconds, and desktop preparation 45 seconds. The suite passed 2,647
  tests and skipped three. The signed app's disposable-profile check covered
  the single-line Smart Search label and off icon, History button sizing,
  and the provider controls in both settings scopes.

  The app passed Developer ID and hardened-runtime verification. Apple
  notarized the app and DMG, and both passed stapling and Gatekeeper checks.
  All eight public assets matched the local byte counts and SHA-256 digests.
  The public feed in `Mat-Tom-Son/amplefile` offered 0.3.3, and the signed
  0.3.2 app confirmed the offer using a disposable profile.

- **0.3.4** shipped for Apple-silicon Macs on December 3, 2026, from
  annotated tag `v0.3.4` at `270263f` (PR 123). It carries PRs 118 to 122.
  History's restore points read only the files that may have changed, and
  online-only cloud files stay in the cloud. Panels, tabs, and file
  operations no longer reload the folder or open Chats. A long Worker Chat
  opens at its newest 50 messages. Background Chats and the popover check
  less often. An `amplefile` command hands off to a running app without
  loading the whole app.
  [Download and release notes](https://github.com/Mat-Tom-Son/amplefile/releases/tag/v0.3.4).

  The exact-commit check used Node 24.18.0 and npm 11.16.0. Dependency
  installation took 11 seconds, repository and type checks 11 seconds, tests
  87 seconds, and desktop preparation 48 seconds. The suite passed 2,679 of
  2,685 tests. It skipped six: the three real-model tests, because the fresh
  checkout had not prepared the index model, and three platform- or
  mount-specific tests.

  The signed app was checked on a disposable profile with
  `AMPLEFILE_DESKTOP_STATE_DIR` and `AMPLEFILE_CLI_STATE_DIR` set, beside a
  running installed 0.3.3. Run without the app open, the packaged
  `amplefile context --json` answered in 1.9 seconds. Calls right after it
  took 0.16 seconds, because the AmpleFile that the first call started was
  still running and answered them; signed 0.3.3 took 0.5 seconds for the
  same repeat call. With the candidate running, `context`, `requests list`,
  and `connected-folders list` each answered in 0.16 to 0.21 seconds, and the
  candidate quit cleanly. Every call that had to start AmpleFile printed
  `Login shell environment imported` to standard output ahead of the JSON.
  Signed 0.3.3 does the same, and 0.3.5 fixes it.

  The app passed Developer ID and hardened-runtime verification. Apple
  notarized the app and DMG, and both passed stapling and Gatekeeper checks.
  The dependency audit reported the same findings as 0.3.2: two high
  image-size findings covered by the reviewed parser patch, and one moderate
  finding in the development dependency glob. All eight public assets
  matched the local byte counts and SHA-256 digests. The public feed in
  `Mat-Tom-Son/amplefile` offered 0.3.4, and a signed 0.3.3 copy on a
  disposable profile found 0.3.4 in its startup check. The updater check
  ended at the offer.

- **0.3.5** shipped for Apple-silicon Macs on December 3, 2026, from
  annotated tag `v0.3.5` at `8229598` (PR 126). It carries PR 125. An
  `amplefile` command that has to start AmpleFile gives the app none of its
  standard streams, so the command's output is its answer alone and closes
  when the command returns. If AmpleFile can't start for a command, it
  answers with the reason, and the command stops as soon as the AmpleFile it
  started exits with an error.
  [Download and release notes](https://github.com/Mat-Tom-Son/amplefile/releases/tag/v0.3.5).

  The exact-commit check used Node 24.18.0 and npm 11.16.0. Dependency
  installation took 10 seconds, repository and type checks 10 seconds, tests
  87 seconds, and desktop preparation 48 seconds. The suite passed 2,686 of
  2,692 tests and skipped the same six as 0.3.4.

  The signed app was checked on disposable profiles beside a running
  installed 0.3.4. Read through a pipe, a cold `amplefile context --json`
  returned valid JSON with nothing on standard error in 1.8 seconds, and the
  next call took 0.17 seconds. On a profile whose
  `connected-folder-registry.json` was malformed, the command exited 6 in
  0.5 seconds. Its standard error carried the JSON error "AmpleFile could not
  start: Connected Folder registry could not be read safely.", and no request
  files were left behind. With the candidate running, `context`,
  `requests list`, and `connected-folders list` each returned valid JSON in
  0.17 to 0.23 seconds with nothing on standard error, and the candidate quit
  cleanly.

  The app passed Developer ID and hardened-runtime verification. Apple
  notarized the app and DMG, and both passed stapling and Gatekeeper checks.
  The dependency audit reported the same three findings as 0.3.4. All eight
  public assets matched the local SHA-256 digests. The public feed in
  `Mat-Tom-Son/amplefile` offered 0.3.5. A signed 0.3.4 copy on a disposable
  profile first checked about 20 seconds after publication and was told
  0.3.4 was the latest, because GitHub's releases feed did not list 0.3.5
  yet. A minute later it found 0.3.5. The updater check ended at the offer.

## Release procedure

1. Complete review, fixes, versioning, and release notes, then merge and push
   the final release commit to canonical `main` in `Mat-Tom-Son/amplefile`.
   Check both local and remote tags before selecting a version: a checkout can
   hold tags the remote does not have. Never push an existing tag merely
   because creation failed; choose a higher version unused locally and
   remotely.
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
   - `npm run desktop:prepare`.

   Success writes ignored `out/release-checks/local-verification.json` with the
   exact SHA, tree, build-input fingerprint, Node/npm versions, dependency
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
   until publication has finished: the tag is made from the local checkout,
   and the publisher requires `origin/main` to be the tagged commit. The
   first line refuses to tag when `main` has moved:

   ```bash
   git fetch origin main &&
     test "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" &&
     git tag -a v<version> -m "amplefile <version>" &&
     git push origin refs/tags/v<version>:refs/tags/v<version>
   ```

   GitHub Actions is off, so pushing the tag starts no remote workflow.
   Publication verifies the package version, annotated tag, and canonical source
   identity directly. `npm run desktop:release:mac:ci` is an optional
   diagnostic for the dormant workflows.
5. Confirm the build checkpoint and local receipt still match, and that the
   status command names the feed stage, packaged feed, and publication
   targets you expect. Then publish through the resume lane without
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
   manifests, in each repository the stage publishes to. Then read the feed
   as an installed copy does:

   ```bash
   npm run desktop:verify:feed:mac -- --version <version>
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
source tag, a private source repository or Mac feed, an existing release for
the tag in a feed it publishes to, a feed stage the source does not record,
a publication that breaks [feed continuity](#what-the-publisher-checks-about-the-feed),
missing or stale local verification, changed Node/npm or dependency state, an
incompatible signed artifact checkpoint or one begun before local checks passed,
an unsigned manifest, a missing asset, or any remote size/digest mismatch.
It does not inspect or require GitHub Actions status. In the
`separate-repository` stage it creates no GitHub Release in the source
repository. Installer-only artwork is generated under
ignored `out/` build output so the release build cannot dirty its own checkout.
The publisher uploads a draft first and verifies every asset's GitHub SHA-256
against the local file. Immediately before making it public, it rechecks the
local receipt, canonical source identity, and signed artifact evidence. Direct
publisher invocation has the same checks.

## Moving the feed to the source repository

Every copy of 0.1.0 through 0.1.4 carries an `app-update.yml` that names
`Mat-Tom-Son/amplefile-mac-releases`, and that cannot be changed from
outside. Those copies reach the source repository only by updating, through
the separate repository, to a version that names it. The move is therefore
two releases:

1. **The bridge release** is built in the `bridge` stage and published to
   both repositories. Copies on the separate feed update to it as to any
   release, and from then on check the source repository, where the same
   release is already the latest: they report that they are up to date
   rather than failing their check.
2. **Every later release** is built in the `source-repository` stage and
   published to the source repository alone, attached to its annotated
   `v<version>` tag. The separate repository keeps the bridge as its last
   release, permanently, so a copy that was never updated can still step
   through it.

Download links follow the stage. They stay on the separate repository
through the bridge, whose latest release is then the bridge itself, and move
to the source repository in the `source-repository` stage, when it already
serves a Mac release as its latest.

### Changing the stage

A stage change is part of the release commit for the version that ships it:

1. Set `macUpdateFeedStage` in `src/shared/product-identity.json`.
2. Set `CHECKED_IN_STAGE` in `tests/mac-release-feed.test.ts` to the same
   value. The last test in that file then fails until every place below
   follows.
3. Update the places that name a feed or state the stage:
   - `PRIVACY.md`, "Application updates": the feed installed copies check.
   - `SECURITY.md`, "Release integrity": where public Mac releases are
     published.
   - `AGENTS.md`, Releases: the first bullet (where artifacts and automatic
     updates belong), the bullet that states the checked-in stage, and the
     automatic-updates bullet's repositories.
   - `.agents/skills/ship-macos-release/SKILL.md`, step 7 of "Establish the
     release context": the checked-in stage and what it means.
   - This runbook: the opening paragraphs, the paragraph under the stage
     table that states the checked-in stage, and
     [Release ownership](#release-ownership).
   - [The build lanes](macos-build.md), "Public releases": the two
     paragraphs about the feeds and the stage.
   - When download links move, in the `source-repository` stage only: the
     two `releases/latest` links in `README.md`, the sentence in
     [the website guide](website.md) that names the repository, and the
     built site, with `npm run site:build`.
4. Add the release to the [Release record](#release-record).

The two procedures below list the exact edits for 0.1.5 and 0.1.6.

### The bridge release: 0.1.5

0.1.5 is the bridge and 0.1.6 is the first release in the source repository.
Both were published on November 10, 2026, by the two procedures below, which
stay here as the record of the move and as the model for moving a feed.
Every feed check below names its feed, because the feed the plain command
reads changes with the stage.

1. Confirm the starting state. The separate feed offers 0.1.4, the source
   repository has no latest release (the second command is expected to fail
   with "has no latest release"), its other releases are all prereleases,
   and the installed 0.1.4 checks the separate feed:

   ```bash
   npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile-mac-releases --version 0.1.4
   npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile
   gh release list --repo Mat-Tom-Son/amplefile
   npm run desktop:verify:installed:mac -- --version 0.1.4 --feed Mat-Tom-Son/amplefile-mac-releases
   ```

2. Make the 0.1.5 release commit: the version, the `bridge` stage, and what
   [Changing the stage](#changing-the-stage) lists. **Freeze `main` when
   that commit is pushed.** From then until step 7 has finished, nothing
   may be merged or pushed to `main`, by anyone or any session; say so
   before pushing. The check, the signed build, and notarization take a
   long time, the tag is made from the local checkout, and every publisher
   run requires `origin/main` to be the tagged release commit. The bridge
   takes two runs with a manual check between them. A merge anywhere in
   that span cannot be worked around: before the tag it means a new release
   commit, check, and build; after the tag the remaining runs are refused
   for good, a bridge already public in the source repository stays there
   alone, and finishing the move needs a higher bridge version with a new
   tag, build, and notarization. No installed copy is harmed by that, since
   copies stay on the separate feed at their version, but 0.1.5 is spent.

   The commit holds exactly these edits besides the version and the
   release record:

   - `src/shared/product-identity.json`: `"macUpdateFeedStage": "bridge"`.
   - `tests/mac-release-feed.test.ts`: `CHECKED_IN_STAGE = "bridge"`.
   - `PRIVACY.md`: installed Mac builds check the
     `Mat-Tom-Son/amplefile` feed; versions through 0.1.4 check
     `Mat-Tom-Son/amplefile-mac-releases`.
   - `SECURITY.md`: public Mac releases are published to
     `Mat-Tom-Son/amplefile`, and the bridge also to
     `Mat-Tom-Son/amplefile-mac-releases`.
   - `AGENTS.md`: artifacts and automatic updates belong in both
     repositories for the bridge; the stage it states becomes `bridge`,
     with the move under way; the automatic-updates bullet names both
     repositories.
   - `.agents/skills/ship-macos-release/SKILL.md`: the stage it states
     becomes `bridge`, with the feed and the two publication targets.
   - `docs/macos-release.md`: the opening paragraphs, the checked-in stage
     paragraph, and Release ownership.
   - `docs/macos-build.md`: "Public releases".

   The README, the website guide, and the built site do not change:
   download links stay on the separate repository through the bridge.

   Merge and push the commit to `main`, then check and build:

   ```bash
   npm run check
   npm test
   npm run desktop:release:mac:check
   npm run desktop:make:mac:release
   npm run desktop:release:mac:status
   ```

   The status must name the `bridge` stage, `Mat-Tom-Son/amplefile` as the
   feed the packaged app checks, and both repositories as publication
   targets. The strict verifier has already failed the build unless the
   packaged `app-update.yml` names `Mat-Tom-Son/amplefile`.
3. Confirm `main` is still the release commit, then tag. The first line
   refuses to tag when `main` has moved since step 2:

   ```bash
   git fetch origin main &&
     test "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" &&
     git tag -a v0.1.5 -m "amplefile 0.1.5" &&
     git push origin refs/tags/v0.1.5:refs/tags/v0.1.5
   ```

4. Publish, first run. In the `bridge` stage it publishes to the source
   repository only and stops, printing the checks in steps 5 and 6. Nothing
   installed reads that feed yet, so this changes no installed copy:

   ```bash
   npm run desktop:release:mac:resume
   ```

5. Read both feeds as an installed copy does. The source repository offers
   0.1.5; the separate repository still offers 0.1.4:

   ```bash
   npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile --version 0.1.5
   npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile-mac-releases --version 0.1.4
   ```

6. Check the built bridge against the source repository before any
   installed copy is offered it. Quit the installed AmpleFile, open a copy
   of the signed candidate with a disposable profile, and choose
   **AmpleFile > Check for Updates...**:

   ```bash
   ditto out/builder/mac-arm64/AmpleFile.app /tmp/amplefile-bridge-check/AmpleFile.app
   AMPLEFILE_DESKTOP_STATE_DIR=/tmp/amplefile-bridge-check/profile \
     /tmp/amplefile-bridge-check/AmpleFile.app/Contents/MacOS/AmpleFile
   ```

   It must report that 0.1.5 is up to date. "Update check failed." means
   the bridge cannot read the source repository: stop, and see
   [If the bridge is bad](#if-the-bridge-is-bad). The copy keeps the
   checkpointed candidate untouched; the profile override does not isolate
   Keychain.
7. Publish, second run: the same command. It finds 0.1.5 already served by
   the source repository, with identical assets, and publishes to the
   separate repository. This is the step that cannot be taken back: running
   copies check within four hours, and each one that updates checks the
   source repository from then on.

   ```bash
   npm run desktop:release:mac:resume
   npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile-mac-releases --version 0.1.5
   npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile --version 0.1.5
   ```

   The freeze on `main` ends when both feed checks pass.
8. Record the first proof in [Updater evidence](#updater-evidence). The
   installed 0.1.4 is offered 0.1.5 and installs it; then:

   ```bash
   npm run desktop:verify:installed:mac -- --version 0.1.5 --feed Mat-Tom-Son/amplefile
   ```

   and **Check for Updates...** in the installed 0.1.5 reports it is up to
   date.

If a run stops after it has uploaded a draft, the next run refuses that
draft. Confirm it is still a draft, delete it, and run again. In the
separate repository a draft has no tag yet; in the source repository never
add `--cleanup-tag`:

```bash
gh release view v0.1.5 --repo <owner>/<repo> --json isDraft
gh release delete v0.1.5 --repo <owner>/<repo> --yes
```

### The first release in the source repository: 0.1.6

1. Make the 0.1.6 release commit: the version, the `source-repository`
   stage, and what [Changing the stage](#changing-the-stage) lists. It
   holds exactly these edits besides the version and the release record:

   - `src/shared/product-identity.json`:
     `"macUpdateFeedStage": "source-repository"`.
   - `tests/mac-release-feed.test.ts`:
     `CHECKED_IN_STAGE = "source-repository"`.
   - `README.md`: both `releases/latest` links, the "Download for Mac" link
     at the top and "Download the latest release" under Install, point at
     `https://github.com/Mat-Tom-Son/amplefile/releases/latest`.
   - `site/public/`: rebuilt with `npm run site:build`, so its Download and
     Releases links and its GitHub request use `Mat-Tom-Son/amplefile`.
   - `docs/website.md`: download links open the latest release in
     `Mat-Tom-Son/amplefile`.
   - `SECURITY.md`: public Mac releases are published to
     `Mat-Tom-Son/amplefile` alone; the separate repository keeps the
     bridge as its last release.
   - `AGENTS.md`: artifacts and automatic updates belong in the source
     repository's GitHub Releases; the stage it states becomes
     `source-repository`; the automatic-updates bullet names
     `Mat-Tom-Son/amplefile`.
   - `.agents/skills/ship-macos-release/SKILL.md`: the stage it states
     becomes `source-repository`.
   - `docs/macos-release.md`: the opening paragraphs, the checked-in stage
     paragraph, and Release ownership.
   - `docs/macos-build.md`: "Public releases".

   `PRIVACY.md` already names the source repository from the bridge.

   **`main` is frozen from the push of this commit** until step 2 has
   finished. Merge and push it to `main`, then check and build:

   ```bash
   npm run check
   npm test
   npm run desktop:release:mac:check
   npm run desktop:make:mac:release
   npm run desktop:release:mac:status
   ```

   The status must name the `source-repository` stage and
   `Mat-Tom-Son/amplefile` as both the packaged feed and the only
   publication target.
2. Tag and publish. `main` stays frozen from the push in step 1 until this
   step has finished, and the first line refuses to tag when it has moved.
   One run publishes to the source repository, attached to the annotated
   tag. The publisher refuses unless the separate repository's latest
   release is the bridge and the source repository already serves it:

   ```bash
   git fetch origin main &&
     test "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" &&
     git tag -a v0.1.6 -m "amplefile 0.1.6" &&
     git push origin refs/tags/v0.1.6:refs/tags/v0.1.6
   npm run desktop:release:mac:resume
   ```

3. Read both feeds. The source repository offers 0.1.6, and the separate
   repository still offers the bridge:

   ```bash
   npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile --version 0.1.6
   npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile-mac-releases --version 0.1.5
   ```

4. Record the second proof: the installed 0.1.5 is offered 0.1.6 from the
   source repository and installs it.

   ```bash
   npm run desktop:verify:installed:mac -- --version 0.1.5 --feed Mat-Tom-Son/amplefile
   npm run desktop:verify:installed:mac -- --version 0.1.6 --feed Mat-Tom-Son/amplefile
   ```

5. Deploy the website ([Website](website.md#deploy)) so its Download links
   use the source repository. Until then they download the bridge, which
   updates itself.

### What each step makes permanent

| Step | What it fixes |
| --- | --- |
| Committing a stage | Nothing, until the commit is tagged. |
| Pushing `v<version>` | The version and its tag. A failed candidate's tag is never moved, reused, or deleted. |
| Publishing the bridge to the source repository (first run) | A public release there. No installed copy reads that feed yet. `main` must not move until the second run. |
| Publishing the bridge to the separate repository (second run) | The move itself. Copies that take the bridge check the source repository from then on and cannot be sent back. |
| The first `source-repository` release | Nothing further; the separate repository is already closed. |

After the bridge is in the separate repository, three things must stay true
for as long as any copy could still be on an older version:

- `Mat-Tom-Son/amplefile-mac-releases` stays public, under its name, with a
  bridge as its latest release. Archiving it keeps its releases
  downloadable and can be undone; deleting it, renaming it, or making it
  private strands every copy that has not updated yet.
- `Mat-Tom-Son/amplefile` always serves a Mac release as its latest release.
  Any other release there is a prerelease
  ([Release ownership](#release-ownership)).
- A release in the source repository is deleted, if ever, without
  `--cleanup-tag`: that option deletes the source tag.

### If the bridge is bad

- **Before it reaches the separate repository** (a failed build, a failed
  check in step 5 or 6, a failed upload, a merge to `main` during the
  freeze), no installed copy has changed. Fix the cause and publish a
  higher version as the bridge. A bridge already public
  in the source repository stays there; the next bridge supersedes it as
  latest. The stage can go back to `separate-repository` only while no
  bridge is public in either repository: after that the publisher refuses a
  release to the separate repository alone, because a copy installed from
  the source repository's bridge would never see it.
- **An ordinary defect in a published bridge**, one that leaves launching
  and updating intact, is fixed by the next release in the
  `source-repository` stage. Copies on the bridge take it from the source
  repository; older copies take the bridge first and then the fix.
- **A published bridge that cannot update from the source repository**
  strands only the copies that already took it, and only if it cannot
  update at all. Publish a replacement bridge at once: a higher version in
  the `bridge` stage with `AMPLEFILE_MAC_REPLACE_BRIDGE=v<bad bridge
  version>`. It becomes the latest release in both repositories, so copies
  still on an older version skip the bad bridge, and copies on the bad
  bridge take it if their updater works at all. A copy whose updater cannot
  run is repaired by installing the replacement's DMG over it, which keeps
  its profile; no arrangement of feeds can reach it. Steps 5 and 6 of the
  bridge release exist to catch this before step 7.
- The stage never goes back to `separate-repository` once a bridge is
  public. The publisher refuses it, because bridged copies would never see
  the release.

## Updater evidence

Repeat a lower-version-to-current installed update whenever updater code, Electron, Electron Builder, signing identity, bundle id, feed, artifact names, or Squirrel.Mac behavior changes.

The accepted proof must show:

- the lower app is Developer ID-signed, notarized, stapled, and installed under `/Applications`;
- `Contents/Resources/app-update.yml` in the lower app names the feed that version was built to check, `Mat-Tom-Son/amplefile-mac-releases` for every version through 0.1.4;
- the lower app's **AmpleFile > Check for Updates...** command offers the expected higher version and the Settings update surface reports the same state;
- the cached ZIP SHA-256 equals the published GitHub asset digest;
- AmpleFile shuts down, replaces the app, and relaunches at the higher version;
- `npm run desktop:verify:installed:mac` passes;
- a full quit and reopen does not ask for repeated Keychain passwords.

Record each proof here as it passes, with the two versions and the date.

A feed change needs two proofs, because two different feeds each have to
deliver an update:

1. **Separate feed to bridge.** A copy of the last version that checks
   `Mat-Tom-Son/amplefile-mac-releases` is offered the bridge there and
   installs it. Before the update, verify the lower app against the feed it
   was built for; afterwards, the bridge against the source repository:

   ```bash
   npm run desktop:verify:installed:mac -- --version <lower version> --feed Mat-Tom-Son/amplefile-mac-releases
   npm run desktop:verify:installed:mac -- --version <bridge version> --feed Mat-Tom-Son/amplefile
   ```

   Also record that the installed bridge's **Check for Updates...** reports
   it is up to date, which is its first read of the source repository.
2. **Bridge to the first release in the source repository.** The installed
   bridge is offered that release from `Mat-Tom-Son/amplefile` and installs
   it. This is also the first update the bridge's own updater performs.

For each, record what the list above requires, and add the feed the lower
app named, the feed the higher app names, and the output of
`npm run desktop:verify:feed:mac` for the feed that delivered the update.

**0.1.0 → 0.1.1, November 8, 2026**

- The installed `0.1.0` was Developer ID-signed for team `464JD5K8DC`,
  stapled, installed under `/Applications`, and its `app-update.yml` named
  `Mat-Tom-Son/amplefile-mac-releases`.
- The anonymous feed served `latest-mac.yml` at version `0.1.1` from a public,
  non-draft release with all eight assets.
- **AmpleFile > Check for Updates...** in the installed `0.1.0` offered
  `0.1.1`, and the owner accepted it.
- Both the cached `pending/AmpleFile-0.1.1-mac-arm64.zip` and `update.zip`
  hashed to SHA-256 `17b398cd2e621ed4c02257875c738ce8488ab9e8070a366a4c51f3a85c26a253`,
  the published asset digest.
- ShipIt logged `Installation completed successfully` and relaunched
  `/Applications/AmpleFile.app`, which reported `0.1.1`. The existing profile
  and its registered Connected Folder were kept.
- `npm run desktop:verify:installed:mac` passed without requesting Keychain
  secret data.
- Not observed in this proof: the Settings update surface during the update,
  and a later full quit and reopen.

**0.1.4 → 0.1.5, November 10, 2026: separate feed to bridge**

- The installed `0.1.4` passed
  `npm run desktop:verify:installed:mac -- --version 0.1.4 --feed Mat-Tom-Son/amplefile-mac-releases`:
  Developer ID-signed for team `464JD5K8DC`, under `/Applications`, with an
  `app-update.yml` naming `Mat-Tom-Son/amplefile-mac-releases`.
- Before the bridge reached the separate repository, a copy of the signed
  `0.1.5` candidate with its own profile failed its check with "No published
  versions on GitHub" while `Mat-Tom-Son/amplefile` had no latest release,
  and reported "AmpleFile 0.1.5 is up to date." once the bridge was
  published there.
- `npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile-mac-releases --version 0.1.5`
  reported that the feed offers AmpleFile 0.1.5 from `v0.1.5`.
- The installed `0.1.4` reported "AmpleFile 0.1.5 is available." at launch.
  The update was started through the app's own update action, the one the
  Settings button calls, over a local debugging port rather than by a click.
- Both the cached `pending/AmpleFile-0.1.5-mac-arm64.zip` and `update.zip`
  hashed to SHA-256 `3c2020db09c63a0978aa68c4cb5cd6aa899c4021a2c7ed7180c568b4a888acc7`,
  the published asset digest in both repositories.
- ShipIt logged `Installation completed successfully` and relaunched
  `/Applications/AmpleFile.app`, which reported `0.1.5`, about 13 seconds
  after the download began. The existing profile and its registered
  Connected Folder were kept. This was the first update performed by the
  updater that stages with Squirrel.Mac before shutting down, which shipped
  in `0.1.4`.
- `npm run desktop:verify:installed:mac -- --version 0.1.5 --feed Mat-Tom-Son/amplefile`
  passed without requesting Keychain secret data.
- After a full quit and reopen, the installed `0.1.5` checked
  `Mat-Tom-Son/amplefile` and reported "AmpleFile 0.1.5 is up to date."
- Not observed in this proof: the Settings update surface and the menu
  command on screen, and whether a Keychain prompt appeared on reopen.

**0.1.5 → 0.1.6, November 10, 2026: bridge to the source repository**

- The installed `0.1.5` passed
  `npm run desktop:verify:installed:mac -- --version 0.1.5 --feed Mat-Tom-Son/amplefile`,
  and its `app-update.yml` named `Mat-Tom-Son/amplefile`.
- `npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile --version 0.1.6`
  reported that the feed offers AmpleFile 0.1.6 from `v0.1.6`, and the
  separate repository still offered the bridge, `0.1.5`. The annotated tag
  `v0.1.6` was the same object before and after publication.
- A check from the installed `0.1.5` within about a minute of publication
  still reported "AmpleFile 0.1.5 is up to date."; a check a minute later
  reported "AmpleFile 0.1.6 is available." GitHub serves the latest release
  to anonymous readers with a short delay.
- The sidebar's update indicator then showed "Update Available 0.1.6" at the
  foot of the sidebar and announced it. Activating it opened "Restart
  AmpleFile to Update?"; the updater was not called until **Update and
  Restart** was chosen. The indicator showed the download's progress and
  then "Restarting to Update". The indicator and the dialog were driven
  over a local debugging port rather than by a click.
- Both the cached `pending/AmpleFile-0.1.6-mac-arm64.zip` and `update.zip`
  hashed to SHA-256 `571dc453e5c059d6969010faf57a5ac26454d9c915fb6c6cc699ddf409977cc0`,
  the published asset digest.
- ShipIt logged `Installation completed successfully` and relaunched
  `/Applications/AmpleFile.app`, which reported `0.1.6`, about 13 seconds
  after the download began. The existing profile and its registered
  Connected Folder were kept. This was the first update the bridge's own
  updater performed.
- `npm run desktop:verify:installed:mac -- --version 0.1.6 --feed Mat-Tom-Son/amplefile`
  passed without requesting Keychain secret data.
- Not observed in this proof: the indicator and the dialog on screen, the
  confirmation naming running work (nothing was running), a later check
  from the installed `0.1.6`, and whether a Keychain prompt appeared on
  reopen.

## Recovery rules

- Never replace assets in a published release. Correct a bad release with a higher shared version.
- Never move, reuse, or delete a failed candidate's pushed source tag. It is immutable evidence even when no Mac-feed draft or public release exists; a correction to tagged source requires a higher version, release commit, and tag. Before tagging, fix an ordinary local-check failure, commit, and rerun verification without consuming a version. GitHub Actions status does not determine publication eligibility.
- A failed draft may be deleted only after confirming it was never published or consumed by an installed app. In the source repository, delete a draft or release without `--cleanup-tag`, which would delete the source tag.
- A feed move that goes wrong is recovered as [If the bridge is bad](#if-the-bridge-is-bad) describes, never by publishing to the separate repository in the `separate-repository` stage again.
- Inspect `npm run desktop:release:mac:check -- --status` for the exact-commit local receipt and `npm run desktop:release:mac:status` for the build before retrying. If its checkpoint is compatible, use the matching `:resume` build/release command instead of rebuilding the app and repeating notarization.
- If a build fails inside DMG finalization before its checkpoint is written, the resumable lane reruns the finalizer. It detects an already valid signed/stapled DMG and refreshes only updater metadata.
- If notarization fails with `HTTP status code: 403. A required agreement is missing or has expired`, Apple has published an agreement the team has not accepted. The team's Account Holder accepts it at developer.apple.com/account, where it may take a few minutes to appear. Apple can take several more minutes to honor it: `xcrun notarytool history --keychain-profile <profile>` reports "Successfully received submission history." once it does. Then resume with `npm run desktop:make:mac:release:resume`. The local receipt stays valid because nothing in the checkout changed.
- Never rename or install `AmpleFile Local Smoke.app` over the production app. A user-data override does not isolate Keychain; use the signed candidate or a disposable macOS account for interactive testing.
- If repeated Keychain prompts occur after replacing an old ad hoc build, quit AmpleFile and run `npm run desktop:reset:mac-safe-storage -- --yes --reopen`. Do not read the secret with `security ... -g`.
- The current public lane is arm64 only. Do not publish x64 until an Intel Mac passes launch and updater smoke.

## Release ownership

The source repository owns code, exact release tags, issues, and documentation, and its GitHub Releases are the Mac update feed. `amplefile-mac-releases` holds the bridge, 0.1.5, as its last release and stays public for copies that have not updated yet; nothing more is published there. Do not develop or hand-edit release metadata in either repository's releases, and do not add a competing tag publisher.

The source repository's GitHub Releases also hold Linux prereleases, tagged `linux-*` (the earlier ones `linux-test-*`). Its latest release is what every installed Mac copy from 0.1.5 on is offered, so two rules hold for anything else published in it:

- A Linux preview is published as a prerelease and never as the latest release. `gh release create` marks a release latest unless it is given `--prerelease` or `--latest=false`. If one does take latest, every Mac copy's update check fails until it is undone: mark the last Mac release latest again with `gh release edit v<version> --repo Mat-Tom-Son/amplefile --latest`, or make the other release a prerelease with `gh release edit <tag> --repo Mat-Tom-Son/amplefile --prerelease`. Then confirm with `npm run desktop:verify:feed:mac -- --feed Mat-Tom-Son/amplefile`. The Mac publisher refuses to publish while a release that is not a Mac release is latest there, and checks after publishing that its own release is.
- The updater reads only the latest release. If Linux ever gets an updater feed of its own in this repository, both platforms have to ship in the same release for each version, with `latest-mac.yml` and the Linux update metadata as assets of that one release.
