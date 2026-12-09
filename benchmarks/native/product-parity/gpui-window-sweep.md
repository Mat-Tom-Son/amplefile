# GPUI supplementary window comparison

## Review run after merging the readers lane

Merge `4be82da6` retains the readers changes from `f35d843a` and the
GPUI changes. The paired candidate contains the product fixes through
`0a398b02`. Both builds use the supplementary runner from `f35d843a`,
with the same SHA-256 as the runner at `22f45fad`.

```
752f6046c511e5a9f9793233adb715a26d076b954bbb6c04849dcfe797dfba97
```

The runners use the same environment shown below, including the private
Openbox launcher and its themes, Fedora xdotool, Tesseract and lavapipe.
Both binaries ran at the same `target/debug` path. The second run
started immediately after the first, and every journey got its own
disposable profile, Xvfb display, and D-Bus session. Run logs, binary
hashes, and fixture evidence are under `target/gpui-review/`.
The reader build used the artifacts pinned in the
[reader model manifest](../../../resources/reader-models/manifest.json).
Both sides used byte-identical Engine executables.

The base ran from 06:44:07 to 07:04:28 UTC on December 9, 2026. It
passed 32 of 35. Rich Links timed out while waiting for the selected
file in the accessibility tree. Dialog Motion and Panel Motion failed
their ordinary-motion pixel checks. Open With, Watch, Full Screen and
the recorder all passed in this baseline.

The first tip run finished at 07:27:38 UTC with 31 of 35 passes. Dialog
Motion and Panel Motion passed. Rich Links failed on both builds.
File Navigation, Open With and Accessible Questions failed in the
tip aggregate and passed in unchanged fresh-session reruns. The first
Open With failure was the initial accessibility tree. Its two focused
tip runs passed both themed PDF lookups. File Navigation passed two
focused tip runs after missing the keyboard selection in the aggregate.

The Accessible Questions fixture peer waits 15 seconds for its
release file. In both spontaneous tip failures the first turn timed
out and the saved answer started one successful continuation.
Delaying the final screenshot by 16 seconds reproduced the same
failure on the base and tip while leaving the runner and assertions
intact. The diagnostic delay was confined to the two focused
reproductions. The recorder’s accessible variant also passed in
both aggregates.

The unchanged runner then passed all 35 supplementary journeys in one
tip run. Every base pass also passed in that run. The recording is
`target/gpui-review/final/window-rerun.log`.

| Supplementary journey | Base `f35d843a` | First tip run | Tip rerun |
| --- | --- | --- | --- |
| `window-smoke` | PASS | PASS | PASS |
| `window-folder-actions` | PASS | PASS | PASS |
| `window-file-navigation` | PASS | FAIL (1) | PASS |
| `window-file-window` | PASS | PASS | PASS |
| `window-transfer-jobs` | PASS | PASS | PASS |
| `window-background-menu` | PASS | PASS | PASS |
| `window-open-with` | PASS | FAIL (1) | PASS |
| `window-engine-crash` | PASS | PASS | PASS |
| `window-trash` | PASS | PASS | PASS |
| `window-child-chats` | PASS | PASS | PASS |
| `window-chat-focus` | PASS | PASS | PASS |
| `window-still-running` | PASS | PASS | PASS |
| `window-tray` | PASS | PASS | PASS |
| `window-archives` | PASS | PASS | PASS |
| `window-watch` | PASS | PASS | PASS |
| `window-rich-links` | FAIL (1) | FAIL (1) | PASS |
| `window-long-chat` | PASS | PASS | PASS |
| `window-tour` | PASS | PASS | PASS |
| `window-setup` | PASS | PASS | PASS |
| `window-pictures` | PASS | PASS | PASS |
| `window-attach` | PASS | PASS | PASS |
| `window-questions` | PASS | PASS | PASS |
| `window-questions-accessible` | PASS | FAIL (1) | PASS |
| `window-reference` | PASS | PASS | PASS |
| `window-recorder` | PASS | PASS | PASS |
| `window-recorder-setup` | PASS | PASS | PASS |
| `window-recorder-questions` | PASS | PASS | PASS |
| `window-recorder-accessible-question` | PASS | PASS | PASS |
| `window-recorder-pictures` | PASS | PASS | PASS |
| `window-dialog-motion` | FAIL (1) | PASS | PASS |
| `window-panel-motion` | FAIL (1) | PASS | PASS |
| `window-pointer-feedback` | PASS | PASS | PASS |
| `window-file-undo` | PASS | PASS | PASS |
| `window-file-undo-burst` | PASS | PASS | PASS |
| `window-appearance` | PASS | PASS | PASS |

### Review final checks

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | Pass |
| `cargo check --workspace --all-targets --locked --offline -j 2` | Pass |
| `cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings` | Pass |
| `cargo test --workspace --locked --offline -j 2 --no-fail-fast` | Pass in private Xvfb and D-Bus. 584 libtest passes and 34 `harness_protocols` checks. |
| `cargo clippy --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --all-targets --locked --offline -j 2 -- -D warnings` | Pass |
| `cargo test --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 2` | Pass |
| `python3 scripts/check-gpui-vendor.py` | Pass |
| `python3 scripts/check-accesskit-vendor.py` | Pass |
| `benchmarks/native/run-all-journeys.sh 'native-vendor-*'` | 2 passed |
| `benchmarks/native/run-all-journeys.sh accessibility-smoke` | Pass |
| `benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all` | All 27 walks passed together, with both caret-idle walks enabled. |
| GPUI window journeys in the serial runner | 9 passed together, including Mutter, Niri and the foot terminal |
| `grep -F '/amplefile-rust-lanes/gpui' /proc/mounts` | No matches after the last performance probe |

The first AT-SPI aggregate passed 26 walks. The Engine missed its
startup deadline for Trash during a filesystem stall. The rerun used
the same command and the runner’s existing initial-tree retries.
`AMPLEFILE_WINDOW_CPU_SAMPLER` pointed to `target/debug/profile_journey`.

```sh
benchmarks/native/run-all-journeys.sh '@(window-drag-*|window-wayland-*|window-content-zoom|window-agent-popover)'
```

## Original pairing

The base is `654f44ae`. The candidate contains the GPUI patches and
`d0793535`. Both builds used the same supplementary journey runner from
`654f44ae`, with all 35 assertions and fixture retries intact. The runner,
window drivers, and AT-SPI utilities are identical at `22f45fad` and
`654f44ae`. The window pilot and recorder binaries also had matching
SHA-256 checksums across the two builds.
[Original window qualification](window-journeys.md)

The base was built from a Git archive in `target/`. The two executable
bundles ran at the same `target/debug` path, base first and then tip. The
runner made fresh profiles, Xvfb displays, and D-Bus sessions. It used
lavapipe with `MESA_VK_WSI_PRESENT_MODE=immediate`, the dbus-daemon AT-SPI
launcher, local GIO, and `GVFS_DISABLE_FUSE=1`. `PATH` supplied the
private Fedora `xdotool` and Tesseract executables. `AMPLEFILE_PILOT_OPENBOX`
pointed at the extracted Openbox launcher. Its theme directory and
configuration both came from the same RPM bundle.
[Tool provenance](gpui-linux.md#private-sweep-tooling)

```sh
PATH="$PWD/target/gpui-paired/tools/bin:$PATH" \
AMPLEFILE_PILOT_OPENBOX="$PWD/target/gpui-paired/tools/bin/openbox" \
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local ATSPI_DBUS_IMPLEMENTATION=dbus-daemon \
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
MESA_VK_WSI_PRESENT_MODE=immediate benchmarks/native/run-all-journeys.sh 'window-*'
```

The paired runner used the archived copy of that command for both sides,
so the GPUI-specific journeys ran separately. Raw results and executable
hashes are in `target/gpui-paired/`.

The base ran from 05:10:11 to 05:28:01 UTC on December 9, 2026. The
tip started at 05:28:01. The first setup attempt exposed an Openbox theme
lookup error. The recorded pair used the launcher with the extracted theme
directory and verified `_NET_WM_STATE_FULLSCREEN` before starting.

The base passed 32 of 35 journeys. Rich Links missed the selected
`Plan Notes.md` file in the accessibility tree. The full recorder's Watch
segment missed the initial desktop tree. File Undo lost its private X
connection during an `xdotool` command. The Full Screen and themed PDF
application-cache checks passed on the base with the private tools.

The tip finished at 05:46:51 UTC with **35 passed, 0 failed, and 0
blocked**. All 32 base passes also passed on the tip. Rich Links, the
full recorder and File Undo passed on the tip after failing on the base.
The matched setup passed the Full Screen and themed PDF cache checks on
both builds. Neither sweep logged inotify exhaustion.

## Results by journey

| Supplementary journey | Base `654f44ae` | GPUI tip |
| --- | --- | --- |
| `window-smoke` | PASS | PASS |
| `window-folder-actions` | PASS | PASS |
| `window-file-navigation` | PASS | PASS |
| `window-file-window` | PASS | PASS |
| `window-transfer-jobs` | PASS | PASS |
| `window-background-menu` | PASS | PASS |
| `window-open-with` | PASS | PASS |
| `window-engine-crash` | PASS | PASS |
| `window-trash` | PASS | PASS |
| `window-child-chats` | PASS | PASS |
| `window-chat-focus` | PASS | PASS |
| `window-still-running` | PASS | PASS |
| `window-tray` | PASS | PASS |
| `window-archives` | PASS | PASS |
| `window-watch` | PASS | PASS |
| `window-rich-links` | FAIL (1) | PASS |
| `window-long-chat` | PASS | PASS |
| `window-tour` | PASS | PASS |
| `window-setup` | PASS | PASS |
| `window-pictures` | PASS | PASS |
| `window-attach` | PASS | PASS |
| `window-questions` | PASS | PASS |
| `window-questions-accessible` | PASS | PASS |
| `window-reference` | PASS | PASS |
| `window-recorder` | FAIL (1) | PASS |
| `window-recorder-setup` | PASS | PASS |
| `window-recorder-questions` | PASS | PASS |
| `window-recorder-accessible-question` | PASS | PASS |
| `window-recorder-pictures` | PASS | PASS |
| `window-dialog-motion` | PASS | PASS |
| `window-panel-motion` | PASS | PASS |
| `window-pointer-feedback` | PASS | PASS |
| `window-file-undo` | FAIL (1) | PASS |
| `window-file-undo-burst` | PASS | PASS |
| `window-appearance` | PASS | PASS |

## Final checks

The workspace and pilot checks and both drift checks passed. The
workspace test run used a disposable Xvfb and D-Bus session and included
the custom `harness_protocols` suite.

```sh
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2 --no-fail-fast
cargo clippy --manifest-path benchmarks/native/window/Cargo.toml --target-dir "$PWD/target" --all-targets --locked --offline -j 2 -- -D warnings
cargo test --manifest-path benchmarks/native/window/Cargo.toml --target-dir "$PWD/target" --locked --offline -j 2
python3 scripts/check-gpui-vendor.py
python3 scripts/check-accesskit-vendor.py
```

The AT-SPI aggregate ran all 27 walks with `AMPLEFILE_WINDOW_CPU_SAMPLER`
pointing to `target/debug/profile_journey`. It passed 25. Folder Activity
failed to publish its initial window in three private sessions. Chat
Status Order advanced past startup and observed `New Reply`, `Working`,
and `Working` at the assertion. The separate `accessibility-smoke`
journey passed.

The focused Folder Activity recheck passed. Chat Status Order reproduced
its ordering failure in the first focused recheck, then passed on both
base and tip in a back-to-back run with the same runner and tools.

```sh
AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/debug/profile_journey" \
  benchmarks/native/accessibility/run-parity.sh "$PWD/target/debug/amplefile-desktop" all
benchmarks/native/run-all-journeys.sh accessibility-smoke
benchmarks/native/run-all-journeys.sh 'window-wayland-*'
benchmarks/native/run-all-journeys.sh 'window-drag-*'
benchmarks/native/run-all-journeys.sh window-content-zoom
benchmarks/native/run-all-journeys.sh window-agent-popover
```

All five drag journeys, zoom, and the X11 Agent journey passed. Mutter
passed its first run. In the first Niri run a delayed pointer event made
the fixture press the Agent surface before the source drag. The fixture
now verifies a second movement reaches the actual source. Both Wayland
journeys passed the repeat, with the same drop assertions.

`codex/rust-rebuild` advanced to the readers merge `062243d7` after the
paired run started. The comparison covers the requested `654f44ae` base
and this GPUI branch.
