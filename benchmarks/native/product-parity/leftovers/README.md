# Leftovers parity

## PDF Preview

Hayro 0.9.0 renders pages for the virtualized Preview and supplies the first-page image for Info and icon thumbnails. The Preview retains at most 12 rendered pages, each with a 1,200-pixel long edge, and releases their atlas entries on eviction or close. The document input limit is 200 MiB. The lockfile already included Hayro and its dependencies for the optional document reader. The native packaging notice generator includes them.

Xvfb, 1280×800, lavapipe. The driver generates a 256-page, 22,096,035-byte PDF with alternating page colors and checks the first painted pixels after Space and after the wheel input. These are wall-clock samples from a debug rebuild and the installed release. Timing includes presentation and screenshot sampling.

| Desktop | Space to first page | Wheel to next page | Next Page button |
| --- | ---: | ---: | ---: |
| Before the change | 381.3 ms | No page change in 2 s | 482.9 ms |
| Installed linux-0.4.1 | 891.0 ms | 109.1 ms | — |
| Hayro Preview, two runs | 660.9–904.0 ms | 379.2–393.0 ms | — |

```sh
bash benchmarks/native/product-parity/leftovers/run-window.sh target/leftovers-evidence/baseline/amplefile-desktop baseline
bash benchmarks/native/product-parity/leftovers/run-window.sh /opt/AmpleFile/amplefile-desktop release
bash benchmarks/native/product-parity/leftovers/run-window.sh target/debug/amplefile-desktop native
```

The native fixture puts a failing `pdftoppm` shim first on PATH. The renderer unit test verifies both pages, page dimensions, and the first-page thumbnail pixels. Rendering coverage is limited to Hayro's supported PDF features. The input and bitmap caps apply to retained data. Temporary memory during interpretation depends on the document's resources.

## Search

Settings reads committed progress and queries the running Engine for battery, scheduled, queue, reservation, and watcher state. An unavailable document-reader launch leaves a pending file reason in SQLite. When the pass is idle, Settings uses that reason for the release's reopen message. The JSON shape exposed by the CLI retains its existing fields.

The Settings index journey drives a real profile and Engine with fixture readers, observes **Reading Files** and **Getting Ready for Smart Search** progress bars in AT-SPI, and waits for **Search Is Up to Date**. The progress snapshot tests check count and estimate output and the panel phase test checks the release labels. The palette fixture generator reads the tagged `file-manager-index.css` and the Rust contract compares the visible status mark's token in every light and dark palette.

## Tool prose

Search results use the tagged headline, recognition sentence, paths and newline shape. The observation note uses the tagged default pairing and breadth-first order for unvisited regions. The exact-string fixture checks a matched node with a structural path, the fallback for missing pairing metadata, and empty results after recognition. Platform-supplied node roles, image capabilities, and action annotations remain platform-specific.

## Motion

| Finding | App-side implementation | Missing GPUI capability |
| --- | --- | --- |
| FE-SET-104 | The card rises during the 260 ms entrance. The 180 ms backdrop entrance and 150 ms exit use CSS ease-out. | Affine scaling of a whole element subtree about its center. Card exit needs either a replayable painted-subtree snapshot or an inert subtree scope that suppresses input, focus and accessibility. Backdrop blur needs a compositor backdrop filter. |
| FE-SET-105 | Common popup menus rise 4 px and fade in over 150 ms. Toolkit popovers such as the model picker still open immediately. | Affine scaling of an element subtree about the trigger-side origin. The 110 ms exit needs the same inert painting or snapshot facility as the dialog. |
| FE-SET-106 | Existing immediate control feedback. | A subtree scale attached to press and release without reflow, with a stable hitbox. GPUI applies pseudo-state refinements immediately. Explicit pointer handlers can interpolate app-owned fills. A shared transition would need access to the resolved hover and press styles. |
| FE-SET-108 | The message check scales as an SVG. The sidebar dot pops in, then animates a one-shot ring when a running Worker becomes an unread reply. | The additions use existing APIs. The running dot retains its pre-existing timer-driven pulse. |
| FE-SET-109 | The contents enter at ±14 px for Back/Forward and parent/child travel. Unrelated folders enter from 3 px below. The effect starts when the new listing arrives and settles over 220 ms. | The contents can move through relative positioning inside a clip. |

These animations respect Reduce Motion. The app samples frames only during the new transitions. GPUI 0.2.2 exposes `Svg::with_transformation`, alongside layout offsets and opacity on styled elements.

The navigation probe measures the marker filename in the real window. The
first matching filename appeared 14 pixels to the right before settling in
ordinary motion. Every matching frame was at the settled position with Reduce
Motion. Run `bash benchmarks/native/product-parity/leftovers/run-window.sh target/debug/amplefile-desktop slide`
and repeat with `reduced-slide`.

## Watch registry

The regression test poisons the registry before Add and again before Remove.
It runs both commands through the real watch worker and checks that the first
subscription is registered and then removed.

## Verification

Run the workspace checks from the repository root. Run the tests with a
disposable HOME and XDG directories in a private Xvfb and D-Bus session.

```sh
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
cargo test --workspace --locked --offline -j 2 --no-fail-fast
```

The workspace suite passed, including `amplefile-engine`'s `harness_protocols`
executable. Tests marked `#[ignore]` by the repository retain that selection.
The Linux notice generator completed and included Hayro.

```sh
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all
benchmarks/native/run-all-journeys.sh 'settings-*'
bash benchmarks/native/product-parity/settings/run.sh native
bash benchmarks/native/product-parity/settings/run.sh native-failures
benchmarks/native/run-all-journeys.sh computer-control-x11
benchmarks/native/run-all-journeys.sh 'window-*'
```

All Settings modes passed across the sweep and targeted retries. The native
Settings retry checks the selected Automation and the destination of each
keyboard action. The Computer Control journey passed in a private GTK/X11
session.

The window runs used cached xdotool, xwininfo and Tesseract. Full Screen used
a disposable build of the fixture window manager with EWMH Full Screen
support, since Openbox was unavailable on this machine.

The final aggregate accessibility run passed all 27 walks in one invocation,
including both caret-idle walks. Set `AMPLEFILE_WINDOW_CPU_SAMPLER` to
`target/debug/profile_journey` for the caret probes.

The window sweep ran all 35 journeys. It passed 28 on the first run and the
remaining seven on targeted reruns. The File Navigation, File Window, Transfer
Jobs and Rich Links drivers now wait for the specific frame or control they act
on. The recorder passed after a private X11 surface loss in its first run. Its
fixture also handles a version probe made through the resolved executable path.
The dialog and panel pixel probes passed on retry after earlier runs missed
intermediate frames. A separate Settings capture observed changing backdrop
pixels on ordinary-motion close and one change with Reduce Motion.

```sh
benchmarks/native/run-all-journeys.sh window-file-navigation
benchmarks/native/run-all-journeys.sh window-transfer-jobs
benchmarks/native/run-all-journeys.sh '@(window-file-window|window-rich-links|window-recorder)'
benchmarks/native/run-all-journeys.sh '@(window-dialog-motion|window-panel-motion)'
benchmarks/native/run-all-journeys.sh window-rich-links
benchmarks/native/run-all-journeys.sh window-dialog-motion
```

The final `/proc/mounts` check found no mount under the lane worktree.
