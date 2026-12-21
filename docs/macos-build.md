# macOS build and release lane

The [Rust Mac package](native-macos.md) contains the GPUI desktop, Engine, CLI, document reader, Smart Search worker and Computer helper. The Electron source remains available for reference checks. All Mac installer commands in this checkout package the native application.

The ad hoc structural package uses its own name, `AmpleFile Local Smoke`, its
own bundle id, `com.amplefile.desktop.local-smoke`, and its own build channel
and application-data directory. Its runtime never starts the updater or
contacts the production feed.

## Toolchain

Use Node 24 and npm 11.16.0 or later. The native app requires Apple silicon and macOS 14.0 or later. Launch Services reads that value from the bundle. Existing Electron installations read Darwin 23.0.0 from `latest-mac.yml`. The native updater reads `minimumSystemVersion` in the release manifest as macOS 14.0. All three checks guard the same lower bound.

Use the [native prerequisites](native-macos.md#prepare-the-mac) including full Xcode 26 or later for the Icon Composer asset catalog, the Rust toolchain, CMake and the pinned reader models. A local structural pass uses the following commands.

```sh
npm ci
npm run repo:check
cargo fetch --locked --target aarch64-apple-darwin
python3 scripts/fetch-reader-models.py
npm run check
npm test
npm run desktop:prepare
npm run desktop:check:native:mac
npm run desktop:make:mac
```

Use the smallest lane that proves the behavior under test:

| Lane | Command | Purpose |
| --- | --- | --- |
| Rust development | [Development build](native-rust.md#build-the-apple-silicon-preview) | GPUI, Engine and CLI in a separate profile. |
| Electron reference UI | `npm run local:dev` | Live renderer and local API work without packaging or Apple services. |
| Electron reference integration | `npm run desktop:smoke` | Prepared, unpackaged Electron behavior using development state. |
| Structural package | `npm run desktop:make:mac` | Ad hoc, separately identified DMG/ZIP package and verification; never install it as production. |
| Interactive release candidate | `npm run desktop:rc:mac` | Developer ID-signed and app-notarized production bundle without DMG/ZIP assembly, DMG notarization, updater artifacts, or publication. |
| Distribution candidate | `npm run desktop:make:mac:release` | Requires the exact-commit local-check receipt; produces the complete signed/notarized DMG and ZIP set plus strict verification. |
| Public release | `npm run desktop:release:mac` | Fresh distribution candidate followed by guarded draft-first publication. |

The app-only release-candidate lane is the normal packaged UI/desktop QA loop.
It produces `out/mac-rc/mac-arm64/AmpleFile.app`, verifies the Developer ID
signature, hardened runtime, notarization staple, Gatekeeper acceptance, and
packaged assets, and leaves the full updater/distribution proof to the slower
distribution lane. The app-only candidate omits its updater configuration.

The native package verifier checks every program and framework as described in [Rust on Apple silicon](native-macos.md#what-goes-in-the-bundle). Its installed CLI probe uses temporary profile data and the Engine materializes the Computer helper twice without running it. The archive helper accepts the sealed app and generates disk images, ZIP files, blockmaps and update metadata. It does not sign or publish.

To recheck a built app without repackaging, run `npm run desktop:verify:packaged-assets -- --channel distribution`. Use `--channel candidate` for the signed app-only build or `--channel smoke` for Local Smoke. You can pass `--package-dir` with a bundle or its enclosing directory. Native verification defaults to distribution, recognizes the standard `out/mac-rc` candidate path and accepts `AMPLEFILE_ALLOW_UNSIGNED_MAC_BUILD=1` for smoke. Signed checks use the [signing configuration](#signing-configuration). To inspect an Electron reference bundle, pass its path without a channel.

The search index and Engine sections document the Electron reference built by `desktop:prepare`. Their Node, ASAR, renderer and PDF.js details apply to that reference. The Rust build compiles its own native reader and embedding worker, and verifies its copy of the same Smart Search weights.

## The search index's model and runtime

`npm run desktop:index-model` (the first step after the Computer helper in
`desktop:prepare`) fetches the index's embedding model from its pinned URL
into the ignored `out/index-model/` and checks it against the SHA-256 and
size in `src/shared/index-embedding-model.json`. A cached copy that still
matches is kept, so only the first build downloads it (121 MB); a mismatch or
a failed fetch fails the build. On a machine without a network connection,
`npm run desktop:index-model -- --source <file>` (or
`AMPLEFILE_INDEX_MODEL_SOURCE`) copies a known copy and checks it the same
way. The model is fetched from its converter's Hugging Face repository at
an exact commit (`revision` in the JSON file, recorded with the URL), so a
later upload there cannot change what a fresh build fetches; the checksum
still decides what ships. A mirror of the file is the owner's to set up;
`--source` is the way to build from one today. `desktop:preflight` fails without the verified model,
with any `node-llama-cpp` other than the version pinned in
`src/shared/index-runtime.json` (3.22.4) and its matching prebuilt package,
or when the oldest macOS the prebuilt binaries declare (each Mach-O file's
`LC_BUILD_VERSION`, read by `scripts/index-runtime-files.cjs`) differs from
the one recorded there (14.0). On
supported versions of macOS 13 the index never loads llama.cpp and ranks by words, saying
that ranking by meaning needs macOS 14.0 or later. Other platforms' records
are empty until their lanes add a reader for their binary format. The builder copies the model, with its licence and attribution and the
licences of the code in llama.cpp's binaries (`resources/index-model/licenses/`:
llama.cpp and ggml, nlohmann/json, cpp-httplib, sheredom's subprocess.h, and
node-llama-cpp, taken from the llama.cpp source node-llama-cpp 3.22.4 bundles),
to `Contents/Resources/index-model/`, outside the archive, and leaves node-llama-cpp's source build kit (llama.cpp's sources as
a Git bundle, CMake files, the addon's C++, project templates) out of the
app; `scripts/index-runtime-files.cjs` names those paths for the builder and
the verifiers, along with packages of node-llama-cpp's that the worker's
path never loads (traced, and the worker tests pass without them): the
source-build tools (`cmake-js` and its dependencies, `node-addon-api`,
`node-api-headers`), `validate-npm-package-name`, and the model downloader's
state and copy helpers (`lowdb`, `steno`, the native `@reflink`). `ipull` and
`simple-git` ship because node-llama-cpp's own index imports them whatever it
is asked to do. Packaged-asset verification checks the model's SHA-256, the
licences, the unpacked addon and its recorded minimum macOS, the worker entry
inside the archive, and that neither the build kit nor those packages
shipped.

node-llama-cpp's install script is off (`allowScripts` in `package.json`):
it would try to download or build llama.cpp. The app loads the prebuilt
binary with `build: "never"`, so nothing is compiled or fetched at run time.

Before signing, the packager checks that the Computer Control helper carries
its build record (`Resources/source.json`, written by
`npm run desktop:computer-helper`). After it signs the helper it copies it out
of the built app the way first use does, without starting it or asking macOS
for permission (`scripts/verify-packaged-native-tools.mjs`). The packaged-app
check then confirms the helper was built from this tree's
`native/computer-control/` sources and carries their licence.

## Structural checks

The signed candidate uses the normal AmpleFile name, bundle identity, and
application-data profile even outside `/Applications`. It looks like the
installed app and shares its single-instance lock. Quit it before opening the
Applications copy for updater testing. Only the ad hoc Local Smoke lane has
an isolated identity by default; a signed candidate needs an explicit
`AMPLEFILE_DESKTOP_STATE_DIR` override for separate app data, which still does
not isolate Keychain. Check the running executable path, installed bundle
version, and published feed version independently when reporting release state.

`npm run desktop:make:mac` produces the Rust app with an ad hoc signature. It prepares the model and artwork, assembles the bundle, builds the DMG and ZIP and verifies the extracted copies. The ZIP and DMG metadata are for validation. This app never checks the production feed.

Expected Apple silicon outputs:

- `out/builder/mac-arm64/AmpleFile Local Smoke.app`
- `out/builder/AmpleFile-<version>-mac-arm64.dmg`
- `out/builder/AmpleFile-<version>-mac-arm64.zip`
- matching `.blockmap` files
- `out/builder/latest-mac.yml`
- `out/builder/SHA256SUMS-mac.txt`
- `out/builder/AmpleFile-mac-release-manifest.json`
- `out/builder/AmpleFile-mac-release-manifest.txt`

Only Apple silicon is supported. The native package command rejects x64.

## The AmpleFile Engine

The Electron reference uses the following development build path. The Rust package instead compiles `amplefile-engine` from the Cargo workspace.

`npm run engine:build` (in `desktop:prepare`, after the index model) builds the
[AmpleFile Engine](development.md#amplefile-engine) into the ignored
`out/engine/package/`: the built server and its runtime `node_modules/`, the official Node that runs it and the npm from its verified archive.
Its private `bin/` launches Node, npm and npx. The payload includes the upstream
license (`LICENSE`), Node’s (`LICENSE-node`), npm’s (`LICENSE-npm`), and the licenses of the
server packages (`THIRD_PARTY_LICENSES.md`). The Node archive is
fetched from nodejs.org at the version pinned in `scripts/build-engine.mjs` and
checked against its pinned SHA-256; a mismatch or a failed fetch fails the
build. The build needs a network connection the first time and whenever its
inputs change: it fetches the pinned upstream commit and upstream's pinned
package manager through `npx`. `desktop:preflight` fails without the built
engine, or when the folder is not the one the build recorded in
`out/engine/build.json`. The builder copies the folder to
`Contents/Resources/engine/`, outside the archive: it is a separate program the
app starts, covered by the bundle's code signature and not by ASAR integrity.
The pre-sign check compares all payload bytes with the build record. The app
signs Node, native addons, libraries and helpers. After signing, the packaged-app
check compares the resource bytes and native file paths, checks Node's version,
and runs the entry inside the bundle. Release verification checks the signatures
on the Engine's native code.

## Interactive packaged smoke

Do not interactively launch an ad hoc candidate under a normal macOS account. An ad hoc app using the production identity can invalidate Keychain access control and cause password prompts even when `AMPLEFILE_DESKTOP_STATE_DIR` points at `/tmp`; the profile override does not isolate Keychain. The checked-in smoke lane's distinct name and bundle id prevent it from impersonating production, but routine ad hoc verification remains non-interactive.

Use a Developer ID-signed candidate for interactive checks on the release workstation:

```bash
scratch=$(mktemp -d /private/tmp/af-rc.XXXXXX)
export AMPLEFILE_DESKTOP_STATE_DIR="$scratch/profile"
export AMPLEFILE_CLI_STATE_DIR="$scratch/profile"
export PI_CODING_AGENT_DIR="$scratch/pi"
out/mac-rc/mac-arm64/AmpleFile.app/Contents/MacOS/AmpleFile
```

The app-only command stages the signed app under `out/mac-rc`. The full distribution stages it under `out/builder/mac-arm64/AmpleFile.app`. The structural app is named `AmpleFile Local Smoke.app`. Keep the latter out of Applications.

The packaged CLI can be tested directly:

```bash
out/mac-rc/mac-arm64/AmpleFile.app/Contents/bin/amplefile context --json
```

Use the same disposable state and CLI directories in the shell running the command. The CLI uses a local socket for acts. See [the Rust CLI](amplefile-agent-and-cli.md#rust-preview) for identity, installation and terminal setup. An explicit state path isolates app state. AI agent apps can still access their own accounts and resources, so choose their profiles separately.

## Signing configuration

The ignored `.env.macos.local` file is the normal workstation configuration:

```dotenv
AMPLEFILE_MAC_SIGN_IDENTITY="Developer ID Application: James Thompson (464JD5K8DC)"
APPLE_KEYCHAIN_PROFILE="kai-workspace-notary"
AMPLEFILE_MAC_TEAM_ID="464JD5K8DC"
```

The notary profile name is local and arbitrary; `kai-workspace-notary` is the profile on the release workstation. Never commit Apple passwords, API keys, certificate private keys, or exported identities. `APPLE_KEYCHAIN_PROFILE` may be replaced by a complete App Store Connect API-key or Apple-ID environment set when needed.

Build the fast app-only candidate for interactive QA:

```bash
npm run desktop:rc:mac
```

After the final commit is locally verified, build the complete distribution
candidate without publishing:

```bash
npm run desktop:release:mac:check
npm run desktop:make:mac:release
```

The release lane signs/notarizes the app, signs/notarizes/staples the final DMG, then regenerates the DMG blockmap and `latest-mac.yml` checksum after those byte-changing operations. Strict verification requires the expected Developer ID team, hardened runtime, stapling, Gatekeeper acceptance, feed, manifest, CLI, DMG layout, and exact artifact hashes. The ZIP and DMG entries in `latest-mac.yml` each have to match that download’s own byte size and SHA-512. The top-level update path and SHA-512 identify the ZIP.

## Timings and resumable release work

Every macOS candidate stage reports elapsed time. A complete signed distribution
build writes an ignored checkpoint at
`out/builder/AmpleFile-mac-release-state.json`. The checkpoint binds completed
stages to the package version, architecture, Node version, signing identity,
packaged feed, source/configuration fingerprint, signed app, and exact
artifact hashes. It contains no signing or notarization credentials. The
status command also prints the feed the packaged app checks, which is where a
release is published.

Inspect a checkpoint without changing it:

```bash
npm run desktop:release:mac:status
npm run desktop:release:mac:status -- --json
```

Resume an interrupted local distribution build:

```bash
npm run desktop:make:mac:release:resume
```

Resume the build and continue into guarded publication:

```bash
npm run desktop:release:mac:resume
```

Resume never means “trust whatever is in `out/`.” The command verifies the
saved fingerprint, exact file receipts, app signature, notarization staple, and
Gatekeeper result before skipping work. It fails closed if inputs, environment,
or artifacts changed; run a fresh `desktop:make:mac:release` in that case. Do
not hand-edit the state file. The full verifier still runs before publication.

Finish review, versioning, and release notes, merge to `main`, and run the local
release check on that exact commit before building. Do not change source or run
dependency installs during packaging. The local-check receipt pins the final
SHA and cannot carry across a merge even when its tree matches. A full signed
build requires that receipt before starting, and publication requires the build
to have started after the receipt completed. A fresh local check reinstalls
dependencies, so an older build must be replaced with a subsequent fresh build.
Only a compatible checkpoint from after the current check may reuse completed
Apple work. A shared per-worktree lock serializes checks, all macOS builds,
and publication to prevent dependency installation or preparation from racing
packaging. The app-only RC lane needs no receipt, but holds the same lock for preparation.
Changes only to release tooling or documentation need local verification, not
a new version or an Apple submission.

## Public releases

The public release is the signed, notarized Apple-silicon Mac build. The
source repository, `Mat-Tom-Son/amplefile`, carries the exact source tag
and the release itself: its GitHub Releases are the feed the packaged app
checks, and releases are published there alone. See
[Update feed](macos-release.md#update-feed).

```bash
npm run desktop:release:mac
```

Publication requires a successful local check of the exact release commit on
an Apple-silicon Mac with Node 24, supported npm, and Google Chrome installed
for the real CSS tests:

```bash
npm run desktop:release:mac:check
npm run desktop:release:mac:check -- --status
```

The first command runs a fresh `npm ci`, `npm run check`, the complete
`npm test`, `npm run desktop:prepare` and `npm run desktop:check:native:mac`. Fresh installs
explicitly enable permitted scripts and development dependencies, reject dry-run
behavior, and use `/bin/sh`; the check also clears test-filter environment flags.
Only success writes `out/release-checks/local-verification.json`, binding the
SHA, tree, build-input fingerprint, Node, npm, Rust, Cargo, CMake, Xcode, SDK, dependency lockfile hashes and each
completed stage. Publication requires that same toolchain and dependency state.
A new run removes old evidence before starting; a failure or source change cannot leave a valid
success receipt. The status command is read-only. Run the checks after the
final merge; an identical tree at another commit does not inherit the receipt.

GitHub Actions is off in the source repository. Pushes, PRs, and release tags
start no remote checks; the checked-in workflows are dormant diagnostics. The
local release check is the required verification lane, and the publisher
checks canonical source identity directly. `npm run desktop:release:mac:ci` is
an optional diagnostic for those dormant workflows.

The publisher validates the local receipt, current canonical `main`, annotated
source tag, and source-bound signed artifact checkpoint begun after that
check completed, before upload and immediately before publication. It requires a clean pushed source tree, a public
source repository, no release yet for `v<version>`, and, when the repository
serves a latest release, one that is an AmpleFile Mac release checking the same
repository and a lower version. Direct
publisher invocation has the same requirements. It verifies the local release,
uploads all assets as a draft, checks remote names, sizes, and GitHub digests,
publishes as latest, and confirms the feed then serves that release as its
latest. Never hand-edit the local receipt or build checkpoint.

A failure before tagging is corrected by fixing, committing, and rerunning the
local checks. Once pushed, a candidate tag is immutable: retain a failed tag and
fix forward with a higher unique version, commit, and tag.

See [macOS release runbook](macos-release.md) for the exact repeatable procedure and recovery rules.

## Keychain behavior

Rust uses the selected AI agent app’s sign-in. Image keys use the native Engine’s credential storage. The Computer helper’s Accessibility and Screen Recording grants belong to macOS. A permission check and renewed consent may be needed when switching signing identities.

The following recovery procedure is specific to the Electron reference. Do not use it for Rust credentials or Computer Control permissions.

The first file manager window opens without a Keychain operation. Chromium
acquires the packaged browser's cookie encryption key on a worker thread when
it loads persistent cookies. The file manager uses a session header for its
local API, and AmpleFile opens the browser partition when its first page opens.

Provider credentials use Electron `safeStorage`, backed by Keychain. Stable Developer ID signing gives macOS one durable requester identity. An ad hoc app that used the production name can leave a Safe Storage access-control entry that repeatedly asks for a password. Local smoke builds use `AmpleFile Local Smoke`, a separate bundle id and application-data directory, and never start the production updater; do not rename them to `AmpleFile.app`.

Only when repeated prompts are observed, quit AmpleFile and run:

```bash
npm run desktop:reset:mac-safe-storage -- --yes --reopen
```

The helper deletes only the `AmpleFile Safe Storage` key and encrypted provider credential blobs. Connected Folders, chats, History, preferences, and ordinary app data remain. Users may need to enter provider credentials again.

Do not diagnose this with `security find-generic-password ... -g`: `-g` requests the secret and can itself trigger a password prompt. The installed-app verifier deliberately reads no Keychain secret data.

## Code map

- `scripts/mac-native/config.mjs` defines the build identities, version, feed, compiler environment and signing choices.
- `scripts/mac-native/build.mjs` assembles and signs native apps. `scripts/mac-native/archive.cjs` selects the DMG layout and publication metadata from `electron-builder.desktop.cjs`.
- `scripts/mac-native/verify.mjs` verifies the signed programs, helper seal, CLI, resources and archive contents.
- `crates/amplefile-platform/src/mac_update` reads the feed, validates downloads and bridges to Squirrel.Mac. `crates/amplefile-desktop/src/mac_updates.rs` owns the update UI.
- `scripts/mac-release-feed.cjs`: the repository the packaged app checks for updates and a release is published to, for the builder configuration, every release script, and the website.
- `desktop/src/renderer-protocol.ts`: where the renderer build lives and how the internal scheme serves it.
- `scripts/verify-packaged-app-assets.mjs` selects the native Mac verifier or checks the Electron reference bundle, including its fuses and ASAR integrity.
- `scripts/generate-dmg-background.mjs`: installer-only DMG artwork under ignored build output.
- `scripts/build-mac-release-candidate.mjs`: app-only signed/notarized interactive release candidate.
- `scripts/verify-mac-release-candidate.mjs`: signature, hardened-runtime, staple, Gatekeeper, identity, version, and architecture verification for the app-only candidate.
- `scripts/build-mac-desktop.mjs`: unsigned-smoke and checkpointed signed-distribution orchestrator.
- `scripts/mac-release-state.mjs`: source fingerprints, artifact receipts, atomic checkpoints, and timing summaries.
- `scripts/mac-release-status.mjs`: read-only human/JSON checkpoint inspection.
- `.agents/skills/ship-macos-release/SKILL.md`: standard project Skill that selects and executes these same documented lanes.
- `scripts/finalize-mac-release-artifacts.mjs`: final DMG signing, notarization, stapling, and post-signing metadata refresh.
- `scripts/write-mac-release-manifest.mjs`: release evidence and artifact hashes.
- `scripts/check-local-release.mjs`: full local release check and read-only receipt status.
- `scripts/local-release-verification.mjs`: exact-source receipts, dependency evidence, and shared release-work lock.
- `scripts/release-source.mjs`: canonical main and annotated source-tag identity checks.
- `scripts/verify-release-ci.mjs`: optional diagnostics for the dormant GitHub workflows, and the source-tag workflow's entrypoint.
- `.github/workflows/release-tag.yml`: dependency-free source-tag verification.
- `scripts/publish-mac-release.mjs`: guarded draft-first public publisher.
- `scripts/mac-release-publication.mjs`: the publisher's GitHub sequence and its guards: feed continuity, never replacing a release, draft verification, and attaching to the source tag.
- `scripts/verify-mac-feed.mjs`: reads a public feed as an installed copy does and reports the version it offers.
- `scripts/verify-mac-release.mjs`: bundle, signature, updater, manifest, checksum, and mounted-DMG verification.
- `scripts/verify-installed-mac-app.mjs`: installed version/feed/signature/notarization verification without Keychain reads.
- `scripts/reset-mac-safe-storage.mjs`: narrow ad hoc-to-Developer-ID credential recovery helper.
- `desktop/src/updater.ts` implements the Electron reference updater.
- `desktop/cli/amplefile-cli.jxa.js` supplies the Electron reference CLI helper.
