# Leftovers parity

## PDF Preview

Hayro 0.9.0 renders pages for the virtualized Preview and supplies the first-page image for Info and icon thumbnails. A helper receives an open file and shares Hayro's font, glyph and interpreter caches across nearby renders. Hayro still decodes embedded rasters within a render. The viewer requests visible pages at display resolution, prepares the next and previous pages, and refines visible pages up to a 1,200-pixel long edge. It retains at most 12 bitmaps and releases their atlas entries on eviction or close. Scrolling past active work or closing Preview shuts down the request socket and reaps the helper. Space, Shift-Space, Page Up, Page Down and the arrows scroll without changing the selected file.

The helper handles one page at a time under a 512 MiB address-space cap that includes decoder temporaries, the document and the resource cache. It memory-maps up to 200 MiB of input and recycles the resource cache after 12 renders. The page-size pass and each render have an eight-second deadline for the complete reply. Thumbnails use one deadline for opening and drawing the first page. A failed page keeps its error across bitmap eviction. A failed refinement leaves the first bitmap in the display cache, and the next request starts a fresh helper. Linux tests cover corrupt and encrypted PDFs, an ordinary scanned page under a deliberately tight memory cap, and a sparse document that stays out of the thumbnail helper's anonymous memory. The native notice generator includes Hayro and memmap2.

The original Xvfb samples used a 1280×800 display with lavapipe for the rebuild. The driver generates a 256-page, 22,096,035-byte PDF with alternating page colors and checks the first painted pixels after Space and after the wheel input. The initial native measurements used a debug build. Timing includes presentation and screenshot sampling.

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

The native fixture puts a failing `pdftoppm` shim first on PATH. The worker test verifies colors and dimensions at the thumbnail and Preview sizes. Rendering coverage follows Hayro's supported PDF features.

### Release-build timing after the Engine merge

The same 1280×800 software display ran the 256-page vector PDF and a 32-page,
35,126,724-byte synthetic scan with one 2,800×1,694 JPEG per page. Both native
builds used `cargo build --release --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins`
on the merged tree. The driver timed input to the first changed page pixels,
excluding the bottom edge where a neighbor can already be visible.

| PDF | Desktop | First paint | Immediate next page | Next page after 350 ms |
| --- | --- | ---: | ---: | ---: |
| Vector | Rust release before the follow-up | 172 ms | 81 ms | 56 ms |
| Vector | Rust release with the bounded renderer | 117 ms | 101 ms | 101 ms |
| Vector | Installed linux-0.4.1 Chromium | 1,207 ms | 168 ms | 127 ms |
| Scan | Rust release before the follow-up | 215 ms | 73 ms | 88 ms |
| Scan | Rust release with the bounded renderer | 177 ms | 78 ms | 70 ms |
| Scan | Installed linux-0.4.1 Chromium | 1,662 ms | 227 ms | 80 ms |

First paint is the median of four launches per Rust build and two Chromium
launches. Each next-page figure uses two Rust samples or one Chromium sample
at that dwell. Vector scroll latency increased against the earlier optimized
Rust build in these paired runs. The new renderer painted both documents and
their next pages sooner than Chromium in this sample.

Set `AMPLEFILE_PDF_FIXTURE` to `vector` or `scan` and
`AMPLEFILE_PDF_DWELL_MS` to `0` or `350` when running the window probe. Use
`target/release/amplefile-desktop` with mode `native` for the optimized build.
The paired raw samples are under `target/leftovers-evidence/pdf-paired-*.log`.
The development profile also optimizes Hayro and the CPU raster and decoder
dependencies through explicit package overrides.

### Release-build timing after the reader and eject-loop merges

The 1280×800 probe alternated the optimized Rust desktop at `95e64984`
and installed linux-0.4.1 Chromium. Each first-paint result is the median of
four launches. Each next-page result is the median of two runs at the listed
dwell. The figures include presentation and screenshot sampling.

| PDF | Desktop | First paint | Immediate next page | Next page after 350 ms |
| --- | --- | ---: | ---: | ---: |
| Vector, 256 pages | Rust release | 197 ms | 187 ms | 96 ms |
| Vector, 256 pages | 0.4.1 Chromium | 1,184 ms | 156 ms | 121 ms |
| Scan, 32 pages | Rust release | 309 ms | 238 ms | 119 ms |
| Scan, 32 pages | 0.4.1 Chromium | 1,930 ms | 201 ms | 132 ms |

Both native first paints and prefetched pages arrived sooner. Chromium
advanced sooner when scrolling began immediately after the first paint. The
raw samples are under `target/leftovers-review/timing-*.log`.

The same window probe exercised Space, Shift-Space, Page Up, Page Down and
the arrows. With `AMPLEFILE_PDF_NAVIGATION=cancel`, it paused a child renderer
with SIGSTOP, verified that scrolling past its page reaped it, then paused
the replacement renderer and verified that Escape reaped it. Both probes use
the regular PDF fixture and the app's production helper.

## Search

Settings, the Info tile and Customize read committed progress and query the running Engine for battery, scheduled, queue, reservation, and watcher state. The running ring makes one linear turn every 900 ms. Under Reduce Motion it stops and draws solid. Unknown totals use a moving indeterminate segment. An unavailable document-reader launch leaves a pending file reason in SQLite. When the pass is idle, Settings uses that reason for the release's reopen message. The JSON shape exposed by the CLI retains its existing fields.

The Settings index journey drives a real profile and Engine with fixture readers, observes **Reading Files** and **Getting Ready for Smart Search** progress bars in AT-SPI, and waits for **Search Is Up to Date**. The progress snapshot tests check count and estimate output and the panel phase test checks the release labels. The palette fixture generator reads the tagged `file-manager-index.css` and the Rust contract compares the visible status mark's token in every light and dark palette.

## Tool prose

Search results use the tagged headline, recognition sentence, paths and newline shape. The observation note uses the tagged default pairing and breadth-first order for unvisited regions. The exact-string fixture checks a matched node with a structural path, the fallback for missing pairing metadata, and empty results after recognition. Platform-supplied node roles, image capabilities, and action annotations remain platform-specific.

## Motion before the GPUI paint patches

This table records the leftovers baseline. See the motion lane for current status. [Inventory](../motion/inventory.md)

| Finding | App-side implementation | Missing GPUI capability |
| --- | --- | --- |
| FE-SET-104 | The card rises during the 260 ms entrance. The 180 ms backdrop entrance and 150 ms exit use CSS ease-out. | Affine scaling of a whole element subtree about its center. Card exit needs either a replayable painted-subtree snapshot or an inert subtree scope that suppresses input, focus and accessibility. Backdrop blur needs a compositor backdrop filter. |
| FE-SET-105 | Common popup menus enter from −4 px over 150 ms. Upward composer Model and Context popovers enter from +4 px over the same interval. | Affine scaling of an element subtree about the trigger-side origin. The 110 ms exit needs the same inert painting or snapshot facility as the dialog. |
| FE-SET-106 | Existing immediate control feedback. | A subtree scale attached to press and release without reflow, with a stable hitbox. GPUI applies pseudo-state refinements immediately. Explicit pointer handlers can interpolate app-owned fills. A shared transition would need access to the resolved hover and press styles. |
| FE-SET-108 | The message check scales as an SVG. New activity dots pop in, including dots that first appear as unread replies. When a running Worker becomes an unread reply, the one-shot ring scales its 1.5 px border with its diameter. | The additions use existing APIs. The running dot retains its pre-existing timer-driven pulse. |
| FE-SET-109 | The contents enter at ±14 px for Back/Forward and parent/child travel within a place. A push into a different place, a sibling folder, or a return from Recents or Trash enters from 3 px below. The effect starts when the new listing arrives and settles over 220 ms. | The contents can move through relative positioning inside a clip. |

These animations respect Reduce Motion. The app samples frames only during the new transitions. GPUI 0.2.2 exposes `Svg::with_transformation`, alongside layout offsets and opacity on styled elements.

The navigation probe measures the marker filename in the real window. The
first matching filename appeared 14 pixels to the right before settling in
ordinary motion. Every matching frame was at the settled position with Reduce
Motion. Run `bash benchmarks/native/product-parity/leftovers/run-window.sh target/debug/amplefile-desktop slide`
and repeat with `reduced-slide` and `place-slide`. The optimized window showed
14 px of horizontal entry within one place, 3 px of vertical entry from Home
to Documents, and settled coordinates throughout with Reduce Motion.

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

### Verification after the Engine merge and PDF follow-up

Merge `4c6cd89c` includes `codex/rust-rebuild` at `654f44ae`. The workspace
format, check, strict Clippy and test commands above passed on the merged tree.
The tests include renderer cancellation, allocation failure and page recovery,
and the complete Engine `harness_protocols` executable with the native and
detached background-wait cases. The window binaries and examples were rebuilt
with `cargo build --workspace --bins --example window-smoke --example private_display --locked --offline -j 2`.

All Settings modes and the Computer Control X11 journey passed. Native Settings
passed after the driver waited for the new tab and exact path text, and restored
file-list focus before opening New Connected Folder.

The complete AT-SPI aggregate passed all 27 walks against the optimized merged
desktop. The window sweep passed 32 of 35 on its first run. Smoke passed after
its initial file-row timeout. Dialog motion passed after its probe waited for
settled baseline pixels. Burst Undo/Redo passed with a small tmpfs profile after
a broken X11 connection and a filesystem transaction stall. The final mount
check was empty for both the worktree and the tmpfs fixtures.

```sh
benchmarks/native/accessibility/run-parity.sh target/release/amplefile-desktop all
benchmarks/native/run-all-journeys.sh window-smoke
benchmarks/native/run-all-journeys.sh window-dialog-motion
cargo test --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 2
export TMPDIR=$(mktemp -d /dev/shm/amplefile-leftovers.XXXXXX)
export AMPLEFILE_WINDOW_PILOT="$PWD/target/debug/amplefile-window-pilot"
benchmarks/native/window/run-with-window-manager.sh --file-undo-burst \
  /opt/AmpleFile/amplefile-desktop "$PWD/target/debug/amplefile-desktop" "$TMPDIR/undo" 1
```

### Verification after the independent review

Merge `a7e343de` includes the reader and eject-loop changes at `e55c15f0`.
Merge `c2b70f93` also includes the following upstream register update at
`7d83b884`.

The workspace format, check, strict Clippy and complete test commands above
passed. The test build used `AMPLEFILE_READER_MODEL_CACHE` to read the
existing pinned OCR models while the test processes ran under disposable
HOME and XDG directories. The suite included Engine `harness_protocols`,
the PDF helpers and cache, the Smart Search palette contract, and the
poisoned watch-registry test. The generated package notices included
Hayro 0.9.0 and memmap2 0.9.12.

All 27 AT-SPI walks passed in one aggregate against the rebuilt debug
desktop, including both caret-idle walks. All six Settings journeys and
the separate `native-failures` mode passed. The Search journey read 12 files,
reported an embedding estimate and cleared live progress on completion.

The full window sweep passed 35 of 37 journeys on its first run. Both loop
fixtures were detached at the end of their eject journeys. The accessible
question journey hit an open-file limit during watcher setup. The dialog
probe missed the intermediate Delete Chat entrance frames. Both passed on
targeted reruns in fresh sessions.

```sh
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all
benchmarks/native/run-all-journeys.sh 'settings-*'
bash benchmarks/native/product-parity/settings/run.sh native-failures
benchmarks/native/run-all-journeys.sh 'window-*'
benchmarks/native/run-all-journeys.sh window-questions-accessible
benchmarks/native/run-all-journeys.sh window-dialog-motion
```

The final mount and loop-device checks found no fixtures under the lane
worktree. The raw verification logs are in `target/leftovers-review/`.
