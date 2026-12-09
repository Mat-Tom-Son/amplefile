# Linux identity qualification

The test version is 0.4.2, RPM release 2. All app launches used disposable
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
