# Platform5 parity against Linux 0.4.1

The Linux preview remains side by side with the release. Its identity is
defined in `packaging/native/product-identity.json`. Core, Platform, desktop
entry generation, RPM and DEB staging, and package verification use that
identity. The branch leaves the parity register to the coordinator.

## Findings

| ID | Disposition and qualification |
| --- | --- |
| BE-PLAT-097 | Closed. `d1b7ba5f`, `ebf88fb7`. A verified candidate records its commit, manifests and package digests and archives the exact commit under `SHA256SUMS`. |
| BE-PLAT-098 | Closed. `cc02b84b`. One notice in the Linux application folder includes the locked Rust dependency notices for desktop, Engine, CLI, reader, index and Wayland binaries. Model, Node and npm licenses accompany their assets. |
| BE-PLAT-099 | Closed. `bdb6c108`, `3939aaf6`. The DEB owns an executable preview command and declares libsecret. The extracted script ran `amplefile-native --version` under Ubuntu 24.04 and printed `AmpleFile 0.1.0`. |
| BE-PLAT-101 | Blocked on the native installed-update and restart flow. Settings → About shows package-manager instructions. The window needs to read running work, prompt before restarting, and coordinate with Engine Quit. |
| BE-PLAT-135 | Closed. `bdb6c108`, `3939aaf6`. The verifier extracted and checked the DEB, RPM and AppImage from the same Ubuntu-targeted bundle. It checks package files, command, desktop identity, artwork, native dependencies, runtime and package metadata. |
| BE-PLAT-136 | Closed. `feb4d097`. The normal Engine suite runs a private GNOME keyring through save, read, removal and a verified locked collection. The mock D-Bus KWallet runs provider operations with libsecret deliberately unavailable. |
| BE-PLAT-146 | Closed. `2817a316`, `9496cf0e`. The process suite checks the sentence, exit status, help hint and output stream in text and JSON. |
| BE-PLAT-173 | Blocked by the owner's removal of Preview File Reveal in `7f42c758`. The private folder default still names the currently selected and previous handler. |
| BE-PLAT-174 | Closed. `37090534`. A private XDG session tested changing and restoring the default. Private sessions exercise real `gio` and failing or ineffective `xdg-mime`, including restoration of the preview’s Open With entries. A focused 1280 × 800 native window journey set the preview as its folder handler and restored Fixture File Manager. |
| BE-PLAT-180 | Closed. `0548f156`, `7ea8af49`. The private keyring test saves a key, moves the profile and reads the key through both the moved and symlinked paths. The fixture also copies the profile and proves that reading, replacing and removing the copy’s key leave the original alone. Older path-derived entries bind on explicit save at their original path. |
| BE-PLAT-181 | Closed. `4d0755fa`, `2b4b9965`. A synthetic Chromium v11 record of valid length with unreadable bytes is set aside, reports re-entry and is superseded by a new key. A missing or locked Safe Storage password and a successful backup decryption leave the recoverable bytes in place. |
| BE-PLAT-189 | Closed. The built RPM and DEB both recommend GNOME Keyring. Verification queries package metadata. |
| BE-PLAT-192 | Closed. `3939aaf6`, `cc9ffd4e`, `24c391d5`. Core generates the shared backend constants. The compiled generator rejects both release smoke ID fields and the release URL scheme. Package tests inspect the preview-only footprint. |
| BE-PLAT-218 | Closed. `cb649731`. A private portal supplies color scheme, contrast and accent. Real GSettings provides GNOME motion and button order. Open With checks the theme selected in real GSettings and its existing suite checks icon inheritance. `11758274` adds the GSettings icon check. The native device window exercised live high contrast and GNOME button order. |
| BE-PLAT-220 | Closed. `20676e35`, `f08afcb9`. A private Xvfb tests target bytes, punctuation, non-ASCII and newline names, 5,000-file incremental transfer, replacement and guarded clearing. The preview selection worker uses an in-process owner, so there is no helper stdin to close. |
| BE-ENG-006 | Partial. `ff5cc113`, `03bff1c5`, `5f41b6c0`. Offline npm installed Pi 1.8.0 from the local cache using Node 26.13.1. Bubblewrap masked the system Node and npm and a managed Pi used the bundle runtime for a real Engine Chat on a loopback model. Live Copilot installation and authenticated vendor sessions remain unqualified. |
| BE-ENG-024 | Partial. `2ff26702`. The complete harness suite exercises Claude Code and Antigravity completion while the process reports background events. Work that survives loss of its event stream still needs a vendor completion source. |
| BE-ENG-029 | Partial. `825118d8`. The real Engine protocol fixture sees the release guide, appends the preference through the preview CLI and reads it in the next turn. Independent model behavior remains unqualified. |
| BE-ENG-073 | Partial. `0502b948`. The X11 socket tests cover an unresponsive setup, deadline, cancellation and fresh connection. The action timeout warns of uncertain effects. The release's separate verified X11 process and an end-to-end unresponsive desktop journey remain unqualified. |
| BE-ENG-078 | Partial. `ae5ca0fa`. The real Worker MCP sequence rejects zero timeout, honors a fractional timeout, returns early from an anchored output match, and leaves a service running independently. JavaScript regex and the release output-window implementation remain. |
| BE-ENG-113 | Partial. `81234d3a`. Codex names its native picture step `generate_image`. ACP can also identify an existing picture step from the structured result. Live Claude Code and ACP picture rendering remain unqualified. |
| BE-ENG-121 | Partial. `ff0bc9bd`, `65e80c34`, `c5291128`. Text reads and continuation pages use the released prose shape, and root lists show refs and dimensions. The sharing fixture verifies prose plus the structured shared-screen result. Complete action annotations still differ. |

## Checks

The lane used Cargo's hard limit of two jobs. It formatted the workspace and
kept formatting changes in touched files. Cargo's existing
`proc-macro-error2` future-incompatibility notice remains. The final
workspace formatting check shows inherited formatting drift in desktop
examples and layout files, including
`crates/amplefile-desktop/examples/accessibility_smoke.rs:10` and
`crates/amplefile-desktop/examples/window-smoke/setup.rs:94`.
The formatter reports no drift in files changed by this lane.

The release Settings window and the preview device window passed in separate
Xvfb sessions. The broad native Settings journey stopped before Settings
when its ordinary-folder shortcut did not open the fixture
(`benchmarks/native/product-parity/settings/window.py:293`). The focused
File Manager window and the isolated portal and clipboard tests passed.

## Package evidence

The [release record](packages.json) identifies all three installers, the source
archive and their SHA-256 digests. The bundle was assembled at `2b4b9965`.
The desktop and document reader were relinked with the cached Ubuntu 24.04
toolchain. The Engine and CLI came from the workspace build. The index and
Wayland helpers came from the local build cache. Every executable in the
candidate uses a glibc ABI of 2.39 or older. The Ubuntu DEB's library scan
used Ubuntu's package database. Build and verification made no network
requests and installed no system packages.

`local_rpm`, `local_linux_package deb` and `local_linux_package appimage`
produced the three formats. `record-linux-release.py` extracted and verified all
three before it wrote the source tarball, `linux-build.json`,
`release-source.json`, and `SHA256SUMS`. `sha256sum -c SHA256SUMS` verified
all six files. The Ubuntu release folder is under
`target/platform5-state/all-formats/release` in the lane worktree.

## Check commands

Use a disposable home, profile and temporary directory. Retain the lane's
`LIBRARY_PATH` setting and run Cargo sequentially.

```sh
cargo fmt --all
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --locked --offline -j 2 --all-targets -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -p amplefile-platform -p amplefile-clipboard -p amplefile-computer -- -D warnings
cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -p amplefile-platform -p amplefile-clipboard -p amplefile-computer -p amplefile-desktop
cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-engine -p amplefile-cli -p amplefile-computer
cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-engine -p amplefile-host -p amplefile-platform -p amplefile-desktop
cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-platform
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example local_candidate --example local_rpm --example local_linux_package --example window-smoke
TMPDIR=/tmp bash benchmarks/native/engine/qualify-image-keyring.sh --v11-fixture "$engine_test"
python3 benchmarks/native/engine/engine4-tool-contract.py target/debug "$new_fixture"
```

The first grouped suite exposed the CLI fixture's choice of command and the
sharing fixture's assumption that root prose was JSON. Both fixture paths
were corrected. The complete reruns cover the latest Engine, Computer,
CLI, Host, Platform and desktop tests, including `harness_protocols`.
The Core and clipboard suites passed in the grouped run.

To repeat the focused [File Manager window journey](file-manager-window.py),
run it from the repository root with a fresh XDG fixture.

```sh
work=$(mktemp -d "$PWD/target/file-manager.XXXXXX")
mkdir -p "$work"/{home,config,data/applications,cache,runtime,state,folder}
chmod 700 "$work/runtime"
env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u AT_SPI_BUS_ADDRESS -u DBUS_SESSION_BUS_ADDRESS \
  HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
  XDG_CACHE_HOME="$work/cache" XDG_RUNTIME_DIR="$work/runtime" \
  AMPLEFILE_DESKTOP_STATE_DIR="$work/state" AMPLEFILE_CLI_STATE_DIR="$work/state" \
  AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory \
  TMPDIR=/tmp PYTHONDONTWRITEBYTECODE=1 VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1280x800x24' \
  /usr/bin/python3 benchmarks/native/product-parity/platform5/file-manager-window.py "$work" native "$PWD"
```

## Independent review after merging `47add7dd`

The fixes are in `6f48543d`, `384cd4b3`, `b578b5d9`, `f63863a7`,
`9fdbaff3` and `7b16986d`. The normal Engine suite launches the private
GNOME keyring driver. It checks the missing-password case before seeding
the released record, locks the collection for the locked-keyring case,
and uses two whole-profile copies to verify independence through Engine.
The driver checks that a read of a path-derived credential leaves the
marker and revision unchanged. The fake KWallet exercises credential
operations and decryption failure with libsecret unavailable. A separate
run against the real KWallet 6 daemon passed after the fallback preserved
the result of an attempted decryption.

The identity check ran Core's compiled generator against temporary copies
of the identity files. It rejected both names for the release smoke app ID
and a case variant of the release URL scheme. The private MIME tests used
real `gio` and a fixture `xdg-mime` that modifies Open With before exiting
with failure or leaving the active default unchanged. Both restored the
preview's associations and preserved unrelated entries. The isolated
1280 × 800 preview window turned the integration on and back off, restoring
Fixture File Manager. The installed 0.4.1 Settings window was observed at
the same size in a separate disposable session.

The eight complete crate suites passed. After the KWallet follow-up,
the complete Engine suite and all 34 `harness_protocols` scenarios passed
again, along with workspace checking and strict backend Clippy. The workspace
formatter reports inherited differences in seven desktop files. The
reviewed files match the formatter. Cargo reports the existing
`proc-macro-error2` future-incompatibility notice.

The [reviewed package record](review-packages.json) covers a clean source
build after the review. The desktop and document reader were linked
using cached Ubuntu 24.04 tooling. The index and Wayland helpers came
from the offline build cache. Verification extracted each artifact and
checked the payload against the bundle manifest. The RPM metadata includes
Artistic-2.0 and the other bundled runtime terms. The dependency notice
contains MIT grants and attributions for crates without license files.
The source archive, build record, source record and all three installers
passed `sha256sum -c SHA256SUMS`. The extracted DEB command ran under
Ubuntu and printed `AmpleFile 0.1.0`.

### Additional review commands

The formatting, workspace check, strict Clippy, eight-crate test and build
commands above were rerun for this review.

```sh
cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-engine
TMPDIR=/tmp bash benchmarks/native/engine/qualify-image-keyring.sh --kwallet6-fixture "$engine_test"
python3 benchmarks/native/product-parity/platform5/check-identity.py "$identity_build_script"
TMPDIR=/tmp bash benchmarks/native/product-parity/settings/run.sh release
cargo rustc --locked --offline -j 2 -p amplefile-desktop --bin amplefile-desktop -- -C linker="$review/ubuntu-linker"
cargo rustc --locked --offline -j 2 -p amplefile-core --features document-reader --bin amplefile-document-reader -- -C linker="$review/ubuntu-linker"
target/debug/examples/local_candidate "$review/bin" /opt/AmpleFile/resources/index-model "$review/bundles" /opt/AmpleFile/resources/engine
"$review/ubuntu-run" "$PWD/target/debug/examples/local_linux_package" deb "$bundle" "$out"
target/debug/examples/local_rpm "$bundle" "$out"
target/debug/examples/local_linux_package appimage "$bundle" "$out" "$runtime/runtimes/runtime-x64"
python3 packaging/native/record-linux-release.py "$bundle" "$review/release" "$out"/*.rpm "$out"/*.deb "$out"/*.AppImage
(cd "$review/release" && sha256sum -c SHA256SUMS)
```
