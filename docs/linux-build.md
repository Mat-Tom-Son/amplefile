# Linux builds

The Rust Linux distribution upgrades the 0.4.1 Electron package in place. It
owns `amplefile-desktop`, `/opt/AmpleFile`, `/usr/bin/amplefile-desktop`,
and `/usr/bin/amplefile`. The desktop entry, hicolor icon name and X11
class use `amplefile-desktop`. The logical application ID remains
`com.amplefile.desktop`. Existing desktop pins and the `inode/directory`
association continue to resolve the same desktop entry. The packages
declare the folder association and leave the person's default untouched.

A build without `AMPLEFILE_LINUX_RELEASE_TAG` uses **AmpleFile Rust
Development**. The owner’s release tag supplies both the application version
and the RPM release. Pass it inline to the `--release` build commands from a
clean checkout of the tagged commit. An installed
app can open the default profile from `/opt/AmpleFile` or an AppImage mount.
To run a release build from the checkout, set `AMPLEFILE_DESKTOP_STATE_DIR`
to a disposable profile.
See [Linux build
prerequisites](native-linux.md) and [bundle assembly](native-rust.md#build-a-complete-local-fedora-bundle).

| Format | Artifact | Update source |
| --- | --- | --- |
| Fedora RPM | `AmpleFile-VERSION-RELEASE-linux-x86_64.rpm` | Existing signed `amplefile` dnf repository |
| Debian package | `AmpleFile-VERSION-linux-amd64.deb` | Download and install the next DEB |
| AppImage | `AmpleFile-VERSION-linux-x86_64.AppImage` | Replace the AppImage at its stable path |

The `linux-VERSION` tag gives RPM release 1. A later RPM build of the same
version uses `linux-VERSION-N` with N at least 2. The bundle records the
application version and the RPM release. Packaging and verification both
check those values. To upgrade 0.4.1 through APT, choose a higher application
version. Build the DEB/AppImage on the oldest Linux ABI you intend to support.
The DEB records the glibc floor of the payload. Test it on the target
distribution.

## Replacement and restart

The packages use the same name and install root as 0.4.1, so DNF or APT
replaces the old package-owned files in one transaction. The native
package's shell command points to the Rust CLI in the bundle root. The
0.4.1 removal script deletes the CLI link only if it still points at the old
bundle's `bin/amplefile`. On Debian and Ubuntu the script also removes the
desktop launcher alternative after unpacking. The new DEB restores
`/usr/bin/amplefile-desktop` at configuration time if the path is missing,
leaving existing files and links in place. The new bundle also provides the old CLI target for
existing Terminal links. RPM `%pre` and DEB `preinst` abort installation if
`/usr/bin/amplefile` is an unrelated file or symlink. Move it before retrying
the transaction. During a package replacement, the outgoing Rust
package restores a missing command link if the installed CLI is executable.
On downgrade to 0.4.1 this restores `/opt/AmpleFile/bin/amplefile` as the
link target. An old shim launched against the Rust desktop receives
an immediate protocol response directing the person to the new command.
The shim's request is never executed through the old broker.

An enrolled RPM keeps the same repository URL and public key. The repository
file is `%config(noreplace)`, which preserves an existing opt-out. DNF handles
download, signature checking, and installation. The Electron archive updater
feed serves macOS. The Rust app leaves Chromium's cache and any
`amplefile-desktop-updater` cache untouched. DEB and AppImage users should
quit the Electron app before replacing it by hand.

A running 0.4.1 RPM watches `resources/app.asar`. The Rust bundle supplies a
small ASAR metadata record with the installed version at that path so
0.4.1 detects the replacement and offers its usual restart. The executable
at the same path then starts the Rust desktop. The Engine checks the Chromium
profile lock before opening shared records and holds that lock until its work
has settled. Quit one version before opening the other. The Rust desktop uses
`installed-update.json` and the installed desktop and Engine binaries for
subsequent replacement checks. About reports system updates for an RPM with
the AmpleFile repository enabled. A disabled repository, DEB, AppImage or
development run reports that updates are unavailable. An RPM that discovers
an installed replacement offers **Restart to Update** even with an opt-out.

Each RPM version-release has its own payload under `/opt/AmpleFile/releases/`.
The stable launch paths select the current payload. The Engine keeps private
copies of its CLI and tool server for accepted work until the session retires.
Once the package manager switches the launcher, an older Engine refuses new
turns. Its session handshake identifies the build so a window opened after
replacement offers the same restart and a new CLI can explain how to recover.
Release builds use a new version-release
for each published RPM. **Restart to Update** saves windows and
tabs and uses the Engine shutdown path before relaunching. Quit before
downgrading to Electron. Run one desktop/Engine pair against the profile
at a time.

## Profile continuity

Linux packages open `$XDG_CONFIG_HOME/AmpleFile` (normally
`~/.config/AmpleFile`). This inventory groups companion files by their
writer in the `linux-0.4.1` source.

| 0.4.1 records | Rust handling |
| --- | --- |
| `connected-folder-registry.json`, `state-relocation.json`, managed `spaces/`, `management/`, and each folder's portable `.amplefile/` | Reads the registration, managed paths, portable identity, Chats and Role in place. |
| `state/connected-folders/<key>/history/`, `ignore.json`, `conversation-index.json`, folder preferences and `state/amplefile-agent/` | Reads the shared stores in place. Leaves Electron's History `capture-cache.json` in place and builds a separate cache. |
| `requests/` (`requests.jsonl`, `questions.jsonl`, rotations, `settings.json` and request files), `jobs/jobs.jsonl`, `turns/turns.jsonl`, `worktrees/records.jsonl` | Uses the shared journals and data. Accepted work uses the Engine's normal settlement and recovery on startup. |
| `cli/receipts/act.jsonl`, `act-reads.jsonl` and both rotated journals | Reads receipts in place. Leaves Electron's old inbox, claims and `cli/act-token.json` to its broker, and writes a refusal for a live legacy invocation. |
| `recently-deleted/` | Uses the released entries, payloads, and retention settings in place. |
| `automations/automations.json`, receipt journals and associated runtime data | Reads the shared declarations and receipts. Rust records its own engine state separately. |
| `smart-search.json`, `search-index-off`, scope `index/index.sqlite` | Reads opt-ins and the released SQLite schema in place. SQLite journals and live indexing progress are working files. |
| `appearance.json`, `model-preferences.json`, `image-model.json`, `overview-seen.json`, `engine/harness-choices.json` and installed Engine tools | Reads shared settings and installed harness state where the adapter uses them. Provider sign-in remains with the harness. |
| `sidebar-folders.json` and `recent-connected-folders.json` | Reads and writes the 0.4.1 record formats in place. Open Recent resolves current names and paths from the registry. |
| `window-state.json` and the per-window folder tabs in `Local Storage/leveldb` | Imports window placements and supported tabs into `native-window/` on first use and leaves the originals. On Wayland the compositor owns final window positions. |
| `desktop-preferences.json` | Shares the folder picker starting directory and notice flag. Retains other fields, including Electron's `closeToTray`. |
| `file-manager-integration.json`, the FileManager1 user service, and Linux portal configuration | Shares the folder association's previous-handler record. **Show Files from Other Apps** keeps an existing registration at the stable launcher. If it points to another copy, **Turn On** repoints it and preserves the service that AmpleFile originally replaced. The picker keeps the same backend name and retires the 0.4.1 override that points at the superseded Python picker. |
| Application appearance, presets, view/sort, hidden files and tour state in Chromium `Local Storage/leveldb` | Reads supported values from a read-only in-memory snapshot. Native edits use Rust's settings files and keep the original LevelDB intact. |
| `secure-settings/<provider>.bin` and `.bin.bak` | Reads encrypted 0.4.1 image-provider keys in place through Secret Service or KWallet. Image Providers shows when 0.4.1 will keep using its saved key after you change or remove the Rust key. |
| Chromium Cookies, Cache, GPUCache, IndexedDB, Session Storage and Preferences, `browser-history.json`, `browser-site-permissions.json`, and the Electron updater cache | Left in place for Electron and rollback. |
| `generated-images/` and shared `guides/` | Reads and writes generated image staging in place. The Engine uses the shared guide location and ships its own guide content. |
| `image-provider-keys.json`, attachment reference manifests in `attachment-artifacts/` and thumbnails | Leaves Electron's old protected-key metadata and derived records in place. |

## Owner release steps

1. Choose the public version and tag. Build all three artifacts from the same
   clean source revision. Extract and verify each artifact, then qualify the
   update from 0.4.1 on disposable Fedora and Debian-derived installations.
2. Record the verified RPM, DEB and AppImage with
   `packaging/native/record-linux-release.py`. Use the recording output as
   `$RUST_ARTIFACTS`. It contains the packages, source archive, provenance
   and `SHA256SUMS`.
3. Sign the RPM with the key corresponding to
   `packaging/native/RPM-GPG-KEY-amplefile`. Keep both RPM and repository
   signature checks enabled. Run `npm run desktop:linux:repository -- check`
   to confirm the signing tools and key are available. Then run
   `npm run desktop:linux:repository -- sign --tag "$TAG" --build-dir "$RUST_ARTIFACTS"`
   from this checkout. The signer checks the recorded clean source against
   the tag and matches the RPM digest before signing. It verifies the RPM
   against the committed public key and refreshes the provenance and checksums.
   Upload the resulting files to the Linux tag as a GitHub prerelease with
   Latest disabled so the Mac updater keeps its existing feed.
4. Once the release assets are public, generate and sign the dnf repository
   metadata with `npm run desktop:linux:repository -- prepare --tag "$TAG"
   --build-dir "$RUST_ARTIFACTS" --git-dir "$REPOSITORY_CHECKOUT"`. Review and
   publish the prepared `linux-package-repository` branch. Preparation checks
   that the uploaded RPM and checksum match the signed local asset, enforces
   an increasing version-release, and verifies the detached `repomd.xml`
   signature before updating the local branch.

Building and verifying packages requires neither signing nor publication.
