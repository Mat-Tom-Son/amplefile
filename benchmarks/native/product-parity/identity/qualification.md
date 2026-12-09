# Linux identity qualification

The original local qualification used 0.4.2, RPM release 2. All app launches used disposable
homes and private buses and displays. No package manager transaction or
publication took place. The [Linux build runbook](../../../../docs/linux-build.md)
records the profile-file inventory, rollback behavior and owner release steps.
The [qualification receipt](results.json) records the candidate source,
package digests and observed results.

| Finding | Proof | Implementation |
| --- | --- | --- |
| BE-PLAT-035 | All three extracted archives agree on the released entry and icon. The extracted RPM opened a window with the released X11 class. | `1b03150a` |
| BE-PLAT-036, BE-PLAT-094 | A retained folder default, a pin resolved by its released entry ID and the package's shell link all opened their requested folders. | `1b03150a`, `5a8a1759` |
| BE-PLAT-076 | The public 0.4.1 command returned the Rust refusal as structured JSON with exit 6, without starting the Engine. The process test also exercises repeated and malformed requests. | `9007a03b` |
| BE-PLAT-088 | The released folder default displayed On. Turning it Off restored the recorded previous app and removed the old AmpleFile fallback. | `3b6105b5`, `b2c347dc` |
| BE-PLAT-093, BE-PLAT-184 | An added sidebar folder and a recent Connected Folder appeared in the real Rust window using the source-written 0.4.1 data. | `df122888` |
| BE-PLAT-183 | Both saved X11 window positions and sizes were restored, and the inherited folder tab opened. Wayland reserves positions for the compositor. | `df122888`, `1b1d77a7` |
| BE-PLAT-185 | The folder picker requested the directory saved by 0.4.1. | `df122888`, `6d9cf87b`, `1752e447` |
| BE-PLAT-196 | RPM release 2 and the names of the RPM, DEB and AppImage passed extraction and metadata verification. The 0.4.1 source watcher detected the new ASAR and called its shutdown and relaunch callbacks in order. | `1b03150a`, `3e862b1c`, `db3b23e3`, `a5890018` |

The Rust Engine opened the registration, Chat, History and request created by
0.4.1. Show Hidden Files, the restored tab and the saved picker location were
verified in the window. The Engine reported the synthetic image key as
configured and the 0.4.1 encryption record stayed byte-identical. Electron
then decrypted it through the same disposable Secret Service, and the
installed 0.4.1 smoke passed `--phase verify` with its sandboxed renderer,
a synthetic Pi turn, the same Folder identity, Chat, History, request, model
choice and file bytes. The encryption record was written by Electron in the
fixture. Only its checksum and configuration state were compared.

The package guard allowed absent, old and new command links. It preserved
foreign symlinks and files. The extracted-launch test used a private mount
namespace with the candidate `/opt/AmpleFile`. A same-version replacement
of the extracted desktop, Engine and installed marker opened **Restart to
Update**. The replacement executable reopened the saved tab with a new
Engine session. The RPM's live repository
transaction and production signing remain owner release steps. The local
artifacts have a glibc 2.43 floor.

## Commands

The Cargo commands used the lane's inherited `LIBRARY_PATH` and were run in
sequence with the two-job limit. Each display used `GVFS_DISABLE_FUSE=1`.

```sh
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
/usr/bin/python3 benchmarks/native/journey-process.py dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24' cargo test --workspace --locked --offline -j 2 --no-fail-fast
/usr/bin/python3 benchmarks/native/journey-process.py dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24' cargo test -p amplefile-desktop --locked --offline -j 2 --no-fail-fast
AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/identity-walk-final/profile_journey" benchmarks/native/accessibility/run-parity.sh "$PWD/target/identity-walk-final/amplefile-desktop" all
AMPLEFILE_IDENTITY_WORKTREE="$PWD" AMPLEFILE_IDENTITY_WALK_BIN="$PWD/target/identity-walk-final" bash target/identity-window-runner.sh 'window-*'
python3 packaging/native/verify-linux.py "$bundle" target/identity-artifacts/AmpleFile-* --scratch "$PWD/target/identity-package-inspection"
rg 'amplefile-rust-lanes/identity' /proc/mounts
```

The window sweep used a scratch copy of `benchmarks/native/run-all-journeys.sh`
pointing at a frozen build directory so packaging and Cargo could replace
`target/debug/amplefile-desktop` while the suite was running.

Formatting, the offline workspace check, strict Clippy and the complete
workspace tests passed. The tests ran the custom `harness_protocols` binary.
The installed-update monitor tests also passed for a stable cross-version
replacement and a same-version installation marker change.

All 27 AT-SPI walks passed across the full run and one targeted retry.
The full run passed 26. The `app-updates` fixture passed on retry after the
initial accessibility tree repeatedly failed to appear in the full run.

The full window sweep passed 32 of 35 journeys. The file window passed its
targeted retry for a total of 33 passing journeys across both runs. File
navigation and rich links remain open. The extracted launcher, restart and
profile probes passed. The final `/proc/mounts` check found no lane mounts.

| Journey | Observation |
| --- | --- |
| `window-file-navigation` | Tesseract read the scope label as `All Connected Folders,`. The [driver](../../../../crates/amplefile-desktop/examples/window-smoke/file_navigation.rs#L340) expected `All Connected Folders`. |
| `window-file-window` | The [driver](../../../../crates/amplefile-desktop/examples/window-smoke/file_window.rs#L311) could not recognize the Close Tab menu item in the sweep. The targeted retry passed. |
| `window-rich-links` | The [driver](../../../../crates/amplefile-desktop/examples/window-smoke/rich_links.rs#L114) could not identify the `Plan Notes.md` file as selected in its containing folder after a link click. |

The targeted runs used `benchmarks/native/accessibility/run-parity.sh
"$PWD/target/identity-walk-final/amplefile-desktop" app-updates` and the
same window command above with `window-file-window` in place of `window-*`.
Raw logs are `target/identity-final-atspi.log`,
`target/identity-final-app-updates-retry.log`, `target/identity-final-window-sweep.log`,
`target/identity-final-file-window-retry.log` and the per-journey files in
`target/j.2QAcf4/`.

## Merge follow-up

Merge `1a58adcb` takes `codex/rust-rebuild` at `654f44ae`, including live-agents.
The paired sweep compares that merge base with `9942c2b1`. It uses builds from
both trees and the byte-identical `benchmarks/native/run-all-journeys.sh`.
The merge base source was unpacked from `git archive` into a disposable
folder. The valid pair ran on the physical source paths. A preliminary run
through an aliased path was stopped when the Go to Folder driver compared the
alias with the canonical absolute path returned by the app.

Both sweeps used the cached X11 tools, Openbox, lavapipe,
`MESA_VK_WSI_PRESENT_MODE=immediate`, `ATSPI_DBUS_IMPLEMENTATION=dbus-daemon`,
`GVFS_DISABLE_FUSE=1` and `GIO_USE_VFS=local`. The command in each physical
source folder was `bash benchmarks/native/run-all-journeys.sh 'window-*'`.
The baseline and merged logs are `target/identity-merge-base-window.log` and
`target/identity-merged-tip-window.log`. Support binaries were frozen during
the sweeps.

File Navigation produced the same OCR words on both revisions, including
`Folders,` where the driver expects `Folders`. The two Rich Links receipts
match byte for byte, including the narrow-pane selected-file assertion.

`9942c2b1` derives the version and RPM release from
`AMPLEFILE_LINUX_RELEASE_TAG`. The build-script probe checked the unset
setting, a plain Linux tag, a release-suffix tag and rejection of malformed
tags. Packaging reads the generated values and records them in the bundle.
The 0.4.1 updater probe now reads the version in that bundle.

The merge base passed 33 of 35. Its other failure was a Delete Chat entrance
sample in Dialog Motion. The merged tip passed 34 of 35, including Dialog
Motion. File Navigation was the only merged-tip failure and reproduced with
the same recognized OCR coordinates and punctuation on the merge base. No
journey assertion needed a change.

```sh
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
/usr/bin/python3 benchmarks/native/journey-process.py dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24' cargo test --workspace --locked --offline -j 2 --no-fail-fast
cargo clippy --manifest-path benchmarks/native/window/Cargo.toml --all-targets --locked --offline -j 2 -- -D warnings
cargo test --manifest-path benchmarks/native/window/Cargo.toml --locked --offline -j 2
AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/identity-merged-atspi-bin/profile_journey" benchmarks/native/accessibility/run-parity.sh "$PWD/target/identity-merged-atspi-bin/amplefile-desktop" all
AMPLEFILE_IDENTITY_WORKTREE="$PWD" AMPLEFILE_IDENTITY_WALK_BIN="$PWD/target/identity-merged-atspi-bin" bash target/identity-window-runner.sh accessibility-smoke
rg -F 'amplefile-rust-lanes/identity' /proc/mounts
```

The accessibility smoke used a copy of the runner with the path redirected
to the frozen development build, as in the original qualification. Cargo
tests used a disposable HOME and XDG paths with `LIBRARY_PATH` kept in scope.

Formatting, workspace check, strict workspace Clippy, the full workspace
suite including `harness_protocols`, and the Window Pilot crate’s strict
Clippy and tests passed. The AT-SPI sweep passed 25 of 27. Window and Dialogs
hit the initial tree timeout and both passed in fresh sessions with the
default Vulkan presentation mode. Window also passed its automatic retry.
The accessibility smoke passed.

The package replay used the already published `linux-0.4.1` tag as a
fixture. The clean bundle records version `0.4.1` and RPM release `1`. The
RPM, DEB and AppImage passed extraction and verification. A manifest with
an altered RPM release failed verification, and `local_rpm` rejected the
former positional release override. The released watcher also passed on
the same-version replacement. The final mount audit found no lane mounts.

```sh
TAG="$(git tag --list linux-0.4.1)"
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --locked --offline -j 2 -p amplefile-cli -p amplefile-engine -p amplefile-desktop --bins
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --locked --offline -j 2 -p amplefile-core --features document-reader,llama-cpp-2 --bin amplefile-document-reader --bin amplefile-index-worker
cargo build --manifest-path native/linux-wayland/Cargo.toml --target-dir target --locked --offline -j 2 --bin amplefile-wayland
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --locked --offline -j 2 -p amplefile-host --example local_candidate --example local_rpm --example local_linux_package
target/debug/examples/local_rpm "$bundle" "$artifacts"
target/debug/examples/local_linux_package deb "$bundle" "$artifacts"
target/debug/examples/local_linux_package appimage "$bundle" "$artifacts" "$input/runtime-x86_64"
python3 packaging/native/verify-linux.py "$bundle" "$artifacts"/AmpleFile-* --scratch "$scratch/inspect"
```

## Safety review follow-up

Merge `967bed86` includes `f35d843a` (readers). The release commands pass the
owner's tag inline. The replay uses `linux-0.4.1`, the published fixture.
The model cache was populated with `scripts/fetch-reader-models.py`.
The pinned download sources, versions, digests and licensing are in the
[reader model manifest](../../../../resources/reader-models/manifest.json).

| Review finding | Regression check | Change |
| --- | --- | --- |
| Loose release launch | `check-safety.py` denies the CLI and desktop under `target/` and a fake AppImage layout. Both explicit profile overrides remain usable. | `04d26f59` |
| Exclusive use with Electron | The Electron 43.9.1 executable used by 0.4.1 owns the profile first. The Rust Engine refuses it. With the Engine first, Electron exits. Electron can reopen after the Rust Engine removes all three singleton links. | `04d26f59` |
| Repeated KWallet prompts | The private D-Bus fixture checks KDE 4, 5 and 6. Settings calls neither `isOpen` nor `open`. A closed wallet never receives `open`. A refused open is attempted once. | `ef410bf9` |
| Stale Electron lock | The profile lock test starts an unrelated executable named `amplefile-desktop`, verifies that the process inode is unrelated to the released executable and checks that the stale symlink is removed. | `04d26f59` |
| Downgrade after changing a key | The Settings walk checks the 0.4.1 notice before saving or removing a synthetic Google key. The next 0.4.1 launch uses the original key. | `ef410bf9` |
| Preview names and package replacement | The Skills and Mac plist tests exercise build identity and operation names. The Settings walk checks the Secret Service item label. The KWallet fixture reads the earlier provider folder. The extracted RPM and DEB verifier checks replacement metadata. | `ef410bf9`, `d9d2095e` |
| Missing legacy CLI broker | The desktop launch test starts without `cli/` and reads the versioned refusal with exit 6. Neither the legacy inbox nor the Rust Engine starts. | `ce1f77d3` |

The real Settings replay used synthetic state written by 0.4.1 and a private
GNOME Keyring. Rust saved and removed a replacement Google key. The original
encrypted record stayed byte-identical, Electron decrypted it, and the
installed 0.4.1 verifier reopened the same Connected Folder, Chat, History and
request. The screen reader test locates the notice by its full label. The
outside-agent contract still verifies both additional commands in help and in
the Skill, including each documented argument and purpose. See `73b71654` and
`a13dec1d`.

### Window and accessibility comparison

The same `run-all-journeys.sh` ran back to back from the physical source paths
of `f35d843a` and `73b71654`. Both used cached X11 tools, Openbox, lavapipe,
`MESA_VK_WSI_PRESENT_MODE=immediate`, `ATSPI_DBUS_IMPLEMENTATION=dbus-daemon`,
`GVFS_DISABLE_FUSE=1` and `GIO_USE_VFS=local`. A preliminary run mixed a
development desktop and a tagged Engine. It was stopped. Both valid runs
used a desktop, CLI, Engine and document reader built together for their
revision. The binary hashes are in `target/identity-safety-matched-bins.sha256`.

| Journey | Baseline | Tip | Replay |
| --- | --- | --- | --- |
| File Navigation | Saved tab order timeout | OCR read `Folders,` at (360, 185) | The matched baseline read the same OCR word at the same coordinates. |
| Rich Links | Selected file missing | Passed, including the narrow-pane selected-file assertion | Tip receipt SHA-256 `ab57250a3416bb2255835d8d814652f6b98079b8171336a8b262c6f6e0602257`. |
| Long Chat | `FirstMessageAlpha` could not be selected | Passed | — |
| Accessible Questions | `Choose Amber` was absent from the AT-SPI tree | Passed | — |
| Child Chats | Passed | AT-SPI reported an object had disappeared | Both revisions passed fresh runs. |
| Dialog Motion | Passed | Reduced-motion entrance sampled an extra frame | Both revisions missed entrance frames during an ordinary-motion replay. |

The baseline passed 31 of 35. The tip passed 32 of 35 in the sweep and 33
across the sweep and retries. File Navigation and Dialog Motion still exhibit
failures on both revisions. The comparison left the window assertions intact.
The raw sweep and replay logs use the `target/identity-safety-*` prefix.

The AT-SPI sweep passed 26 of 27 with default Vulkan presentation. Listing
Details missed the selected-row assertion, then passed a targeted run. Its
targeted runner retried once because the initial accessibility tree did not
arrive. The standalone accessibility smoke also passed.

```sh
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
/usr/bin/python3 benchmarks/native/journey-process.py dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24' cargo test --workspace --locked --offline -j 2 --no-fail-fast
cargo clippy --manifest-path benchmarks/native/window/Cargo.toml --all-targets --locked --offline -j 2 -- -D warnings
dbus-run-session -- cargo test --manifest-path benchmarks/native/window/Cargo.toml --locked --offline -j 2
dbus-run-session -- cargo test -p amplefile-host --example local_macos --locked --offline -j 2
AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/identity-safety-atspi-bin/profile_journey" benchmarks/native/accessibility/run-parity.sh "$PWD/target/identity-safety-atspi-bin/amplefile-desktop" all
AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/identity-safety-atspi-bin/profile_journey" benchmarks/native/accessibility/run-parity.sh "$PWD/target/identity-safety-atspi-bin/amplefile-desktop" listing-details
bash benchmarks/native/run-all-journeys.sh 'window-*'
rg -F 'amplefile-rust-lanes/identity' /proc/mounts
```

Formatting, the workspace check, strict workspace Clippy and the complete
workspace suite passed on `a13dec1d`. The suite ran `harness_protocols` and the
stale singleton-inode and missing broker cases. The Window Pilot checks and
the Mac plist rendering test passed. The Mac test runs the renderer on Linux.

The verifier extracted all three packages. The RPM metadata reported
`amplefile-desktop 0.4.1-1` and `Obsoletes: amplefile-native-local`. The DEB
reported `amplefile-desktop 0.4.1` with `Conflicts` and `Replaces` for
`amplefile-native-local`. RPM warns about the unversioned Obsoletes entry at
[the spec](../../../../packaging/native/amplefile-desktop.spec#L14). The
entry covers every version of the previous preview package. The verifier
rejected an altered RPM release, and the 0.4.1 source watcher passed its
same-version replacement test.

The released binaries passed the loose-launch and Chromium singleton
replay. The replay selects X11 for Electron inside its private Xvfb session.
The extracted RPM used the released launcher, default folder handler and
profile inside its private mount namespace. Both extraction probes expose
`/tmp` inside that namespace so the new Engine can create its private
Chromium socket. The actual mounted AppImage opened a disposable default
profile. **Restart to Update** retired the Engine, relaunched the replacement
executable and reopened the saved folder. The mount and socket audits found
no lane entries after the probes exited.

```sh
TAG="$(git tag --list linux-0.4.1)"
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --locked --offline -j 2 -p amplefile-cli -p amplefile-host -p amplefile-desktop --bins
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --locked --offline -j 2 -p amplefile-core --features document-reader,llama-cpp-2 --bin amplefile-document-reader --bin amplefile-index-worker
cargo build --manifest-path native/linux-wayland/Cargo.toml --target-dir target --locked --offline -j 2 --bin amplefile-wayland
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --locked --offline -j 2 -p amplefile-host --example local_candidate --example local_rpm --example local_linux_package
target/debug/examples/local_rpm "$bundle" "$artifacts"
target/debug/examples/local_linux_package deb "$bundle" "$artifacts"
target/debug/examples/local_linux_package appimage "$bundle" "$artifacts" "$input/runtime-x86_64"
python3 packaging/native/verify-linux.py "$bundle" "$artifacts"/AmpleFile-* --scratch "$scratch/inspect"
```

## Readers, eject-loop and leftovers merge

Merge `27decd7c` includes `c4183038`. The DEB still uses the same split
packager, released names, compatibility links and version from the owner's
Linux tag. Both native package managers now carry the recommendations from
the merged base. RPM recommends `tesseract-libs` and `tesseract-langpack-eng`.
DEB recommends `libtesseract5` and `tesseract-ocr-eng`. PDF previews use the
bundled Hayro renderer. The package verifier rejects Poppler declarations.

The verifier extracts all package entries and matches their bytes to the
bundle manifest. It also checks the document reader executable for the exact
size and SHA-256 of each of the four embedded ONNX models, confirms the
Granite model against its source pin and checks the reader attribution,
model manifest and three license texts. The model headers locate the
embedded weights without requiring the build cache. The verifier rejected
a changed byte in each of the four models and a removed OCRS license.
The previous RPM and DEB failed the Poppler metadata check.

The four source model files were reused from the lane's verified cache.
`python3 -O scripts/test-reader-models.py` passed, as did
`python3 -O vendor/rav1d/check.py PATH_TO_RAV1D_1.1.0_CRATE` against the
cached pinned source archive.

The same window runner executed `bash benchmarks/native/run-all-journeys.sh 'window-*'`
back to back from the physical paths of the archived baseline and merged
tree. Both used the lane's X11 tools, Openbox, lavapipe, immediate Vulkan
presentation, `ATSPI_DBUS_IMPLEMENTATION=dbus-daemon`,
`GVFS_DISABLE_FUSE=1` and `GIO_USE_VFS=local`. The raw logs are
`target/identity-c418-window-base.log` and `target/identity-c418-window-tip.log`.
The baseline passed 22 of 37 during heavy host load. The merged tip passed
36 of 37. File Navigation failed under both revisions. The tip and a
focused baseline replay both recognized `Folders,` at (360, 185).
Rich Links and Dialog Motion passed on the tip.

The native eject fixture passed on both revisions and confirmed that
both filesystems unmounted and the backing loop detached. The merged
tip's Electron reference case also passed. The archived baseline's
reference case needed a shorter temporary directory for Chromium's
singleton socket. The replay kept the synthetic profile and image
under the lane and used a short private `TMPDIR` for the socket.

All 27 AT-SPI walks passed across the full sweep and one targeted replay.
Listing Details missed its selection assertion in the full sweep and
passed on replay. The standalone accessibility smoke passed.

```sh
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
/usr/bin/python3 benchmarks/native/journey-process.py dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24' cargo test --workspace --locked --offline -j 2 --no-fail-fast
cargo clippy --manifest-path benchmarks/native/window/Cargo.toml --all-targets --locked --offline -j 2 -- -D warnings
dbus-run-session -- cargo test --manifest-path benchmarks/native/window/Cargo.toml --locked --offline -j 2
dbus-run-session -- cargo test -p amplefile-host --example local_macos --locked --offline -j 2
AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/identity-c418-atspi-bin/profile_journey" benchmarks/native/accessibility/run-parity.sh "$PWD/target/identity-c418-atspi-bin/amplefile-desktop" all
AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/identity-c418-atspi-bin/profile_journey" benchmarks/native/accessibility/run-parity.sh "$PWD/target/identity-c418-atspi-bin/amplefile-desktop" listing-details
```

The short-path Electron eject replay passed on both revisions, and both
fixtures detached their loops. The unchanged File Navigation OCR assertion
is in [the window driver](../../../../crates/amplefile-desktop/examples/window-smoke/file_navigation.rs#L341).
No window case failed only on the merged tip.

Formatting, workspace check, strict workspace Clippy and the complete
workspace tests passed, including `harness_protocols`. The Window Pilot
checks and Mac plist rendering test also passed.

The packages were rebuilt with the existing `linux-0.4.1` tag as the local
fixture. The RPM, DEB and AppImage passed the same extraction verifier.
The old CLI and preview package replacement metadata stayed in place. The
negative package checks rejected a positional RPM release and an altered
bundle release. The packaged binaries passed the private profile-lock
test, the extracted RPM launcher and the mounted AppImage probe.
**Restart to Update** passed in a fresh session after the initial
accessibility tree did not arrive. The 0.4.1 source watcher passed.
The final mount and loop audits found no entries for this lane.

```sh
TAG="$(git tag --list linux-0.4.1)"
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --locked --offline -j 2 -p amplefile-cli -p amplefile-host -p amplefile-desktop --bins
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --locked --offline -j 2 -p amplefile-core --features document-reader,llama-cpp-2 --bin amplefile-document-reader --bin amplefile-index-worker
cargo build --manifest-path native/linux-wayland/Cargo.toml --target-dir target --locked --offline -j 2 --bin amplefile-wayland
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --locked --offline -j 2 -p amplefile-host --example local_candidate --example local_rpm --example local_linux_package
target/debug/examples/local_rpm "$bundle" "$artifacts"
target/debug/examples/local_linux_package deb "$bundle" "$artifacts"
target/debug/examples/local_linux_package appimage "$bundle" "$artifacts" "$input/runtime-x86_64"
python3 packaging/native/verify-linux.py "$bundle" "$artifacts"/AmpleFile-* --scratch "$scratch/inspect"
rg -F 'amplefile-rust-lanes/identity' /proc/mounts
```
