# File-window motion qualification

The Rust baseline is `f3ec11c9`, the starting commit on `codex/rust-rebuild`. The baseline was built from a Git archive under `target/`. Both desktop and Engine were copied into separate binary folders before comparison. The released reference was the installed Linux 0.4.1 executable. Every observed window ran in a disposable X11 session with its own profile and D-Bus session.

## Frame capture

`file-window.py` records presented pixels with XDamage. It estimates a presentation delay per trace and compares the samples with the tagged duration and Bézier curve. A curved trace must reject a linear fit within the same tolerance. The probes use tab-strip geometry, folder height, caret angle, file-row color, icon opacity and position, and operation-card pixels. The Reduce Motion runs use the profile's app setting or the private Settings portal's system preference.

The tagged global button rule takes precedence over the transition lists for the tab Close and New Tab controls. The reference Close glyph appears as soon as the tab is hovered. The New Tab control immediately scales to 94% while held. Plain rows and tiles keep their resting paint on pointer-only hover and press. The pointer journey checks the resting paint, cancelled click, and selection in both themes.

The first candidate's ordinary tab-close frames showed the Add control moving past its resting position. Setting the strip's preferred extent from its tab and exit widths removed the intrinsic-size feedback during contraction. The frame record identifies the binary used for each trace.

```sh
export PATH="$PWD/target/motion-tools:$PATH" LP_NUM_THREADS=4
bash benchmarks/native/product-parity/motion/capture.sh /opt/AmpleFile/amplefile-desktop --file-window tabs --release
bash benchmarks/native/product-parity/motion/capture.sh target/motion-window/fixed-bin/amplefile-desktop --file-window sidebar
bash benchmarks/native/product-parity/motion/capture.sh target/motion-window/fixed-bin/amplefile-desktop --file-window sidebar --reduced app
bash benchmarks/native/product-parity/motion/capture.sh target/motion-window/fixed-bin/amplefile-desktop --file-window sidebar --reduced system
```

Use `tabs`, `sidebar`, `files`, `operations` or `brand` to choose a component. The file-window frame record includes sampled times and fitted errors. A failed fit stays explicit in the record.

| Pixel measurement | Duration | Maximum error on the tagged curve | Maximum error on the best linear fit |
| --- | ---: | ---: | ---: |
| Add Tab travel during tab opening | 180 ms | 8.113 px | 37.251 px |
| Add Tab travel during tab closing | 170 ms | 2.589 px | 43.033 px |
| Selected tab frame travel | 180 ms | 3.684 px | 38.237 px |
| Two nested sidebar rows opening | 208 ms including stagger | 1.048 px | 10.830 px |
| Two nested sidebar rows closing | 180 ms | 0.941 px | 10.235 px |
| Sidebar caret turning | 220 ms | 0.111 projected axis | 0.328 projected axis |
| List selection | 110 ms | 2.743 RGB levels | 3.528 RGB levels |
| List to Icons settling | 220 ms | 0.036 normalized contrast | 0.236 normalized contrast |
| Sidebar divider during drag start | 120 ms | 1.226 blue-minus-red levels | 12.464 blue-minus-red levels |
| Indeterminate operation sweep | 1200 ms | 0.0144 track fraction | 0.1207 track fraction |

The table uses tab and operation samples from `459fdd28` and sidebar and file-view samples from `60dbfec1`. The later commit changed file-row pointer paint. Both Reduce Motion runs passed for file selection and view settling. In the ordinary List run, the selection trace distinguished the release curve on a fresh capture. [Frame samples](window-frames.json)

## Inventory status

Five updated rows reached Matched. They cover tab entrance, tab exit, tab selection, nested-folder height and stagger, and sidebar caret rotation. The operation sweep, folder navigation, Smart Search ring and Recently Deleted spinner carried their existing Matched status. The tagged Close affordance appears immediately in the normal-width probe. The released New Tab control held at 93.25% of its resting painted span, and the candidate held at 93.29%.

| Remaining coverage | Status and reason |
| --- | --- |
| Tabs | Partial. The inactive Close affordance still needs the narrow-width cutoff. Separate color traces for Close and round tools remain open. |
| Sidebar and Places | Partial. The translated nested item, caret color, update Hide reveal, and running Worker pulse need direct curves. Whole Chats and update-card departures still need animated collapse. The Chats list, rows, marker, count, status and badge need qualified paint traces. |
| List, Icons and content | Partial. Tile caption and child ink coverage, drop outline precedence and color, divider opacity, and changed-file dot still need comparisons. Recents and search view settling need their own frame traces. |
| Toolbar and search | Partial. Specialty control paint and focus rings need captures. Search scope appears on opening in Rust and on nonempty input in the release. Trash search still uses the toolkit field. |
| File operations | Partial. The indeterminate sweep qualified. Determinate width and interrupted reversal have deterministic test coverage. The pixel test still needs a determinate reversal, and the card entrance trace needs enough intermediate frames to distinguish its curve. |
| Brand | Partial. The Rust trigger covers initial file-window loading. The startup probe recorded the nearly settled Rust lockup and the immediate settled paint for both Reduce Motion settings. Both builds need intermediate ordinary startup frames to qualify the curve. |
| Shared rows | Partial or Missing in the inventory. The Automations entries at `file-manager.css:1441–1489`, segmented panel button at `:3611`, panel Chat header at `:3646`, and generic fields at `:3714` remain Missing. Shared Inspector, panel, specialty popover, and Agent departures retain their individual status. |

The register already closed `FE-SET-108` for small confirmation and activity motion and `FE-SET-109` for folder navigation. The lane records new evidence in the motion inventory.

## Release performance

Each report alternates base and candidate order across five pairs. Each side uses a fresh private X11 session with the same 100,000-file fixture. Wheel latency is the median of eight measurements from wheel input to changed file-view pixels. Desktop and Engine CPU are sampled separately for 30 seconds after the List view settles. The figures below compare `60dbfec1` against `f3ec11c9`. They give the median for each build and the median of paired candidate minus baseline values.

| Workload | Baseline | Candidate | Median paired change |
| --- | ---: | ---: | ---: |
| Idle desktop CPU | 0.433% | 0.367% | −0.100 percentage points |
| Idle Engine CPU | 0.033% | 0.033% | 0.000 percentage points |
| List wheel | 61.222 ms | 42.115 ms | −14.649 ms |
| Icons wheel | 54.977 ms | 51.498 ms | +7.446 ms |
| Icons wheel, quieter repeat | 25.278 ms | 27.132 ms | +0.650 ms |

The host also ran other lanes’ builds and qualification sessions. List latency and desktop idle CPU improved in the final comparison. Icons had a faster candidate median and a slower median paired result. Its paired changes ranged from −35.984 ms to +10.096 ms. The quieter repeat narrowed the slowdown to +0.650 ms, so Icons still falls short of the non-regression requirement. The two earlier comparisons on `459fdd28` recorded median paired Icons deltas of +5.195 ms and +2.245 ms. [Performance samples and binary hashes](window-performance.json)

```sh
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-window/base-bin/amplefile-desktop target/motion-window/fixed-bin/amplefile-desktop \
  target/motion-window/performance-pairs --mode list --mode icons --pairs 5 --seconds 30
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-window/base-bin/amplefile-desktop target/motion-window/fixed-bin/amplefile-desktop \
  target/motion-window/performance-icons-repeat --mode icons --pairs 5
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-window/base-bin/amplefile-desktop target/motion-window/rows-bin/amplefile-desktop \
  target/motion-window/performance-final --mode list --mode icons --pairs 5 --seconds 30
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-window/base-bin/amplefile-desktop target/motion-window/rows-bin/amplefile-desktop \
  target/motion-window/performance-final-icons-repeat --mode icons --pairs 5
```

## Build and verification

The desktop suite uses a disposable cache with a link to the host's cached reader models. The workspace check builds the application against the recorded GPUI patch. The GPUI and AccessKit drift checks pass. The standalone GPUI suite stops at offline resolution of the pinned `backtrace` dependency.

```sh
cargo fmt --all
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo test --locked --offline -j 2 -p amplefile-desktop --no-fail-fast
cargo test --manifest-path vendor/gpui/Cargo.toml --target-dir target/motion-window/gpui-test-artifacts --locked --offline -j 2 --no-fail-fast
cargo test --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 2 --no-fail-fast
cargo build --release --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
cargo build --locked --offline -j 2 -p amplefile-desktop --example window-smoke --example accessibility_smoke
cargo build --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 2 --bins
rustfmt --edition 2024 --check benchmarks/native/window/src/pointer.rs
python3 scripts/check-gpui-vendor.py
python3 scripts/check-accesskit-vendor.py
git diff --check
```

The lane memory limit uses two Cargo jobs. The fixture tools were built or extracted under `target/motion-tools`. Their exact sources, versions, licenses, and checksums match the tools in the foundation evidence. [Local verification tools](README.md#local-verification-tools)

The final workspace and release builds passed. The desktop suite passed 134 tests with one ignored. The window benchmark crate built its three test binaries. The pointer journey recovered from its initial startup timeout in a short disposable path. In dark and light themes, it verified the same RGB at rest, on hover and while held, then a distinct fill after selection. Three rapidly cancelled row presses also returned the resting color. [Pointer samples](window-frames.json)

```sh
export PATH="$PWD/target/motion-tools:$PATH" LP_NUM_THREADS=4 GVFS_DISABLE_FUSE=1
export AMPLEFILE_PILOT_OPENBOX="$PWD/target/motion-tools/openbox"
export AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/debug/profile_journey"
dbus-run-session -- bash -c 'export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"; exec "$@"' \
  bash bash benchmarks/native/accessibility/run-parity.sh target/motion-window/rows-bin/amplefile-desktop all
bash benchmarks/native/run-all-journeys.sh 'window-*'
```

All 27 AT-SPI walks passed on `60dbfec1`. The 46-case window sweep began on `459fdd28` while the row follow-up was in progress. Its initial run passed 40 cases. Fresh File Window, Questions Accessible, Recorder, Recorder Accessible Question, and Panel Motion runs recovered five cases. Pointer Feedback also passed on `60dbfec1`. Dialog Motion still needs a pass. The Go to Folder check observed only the resting and settled paints in the paired baseline and candidate sessions.

## Merge follow-up

The first merge check found `f3ec11c9` was already an ancestor. Merge `3497c52f` later brought in `b801c6eb` and Dialogs patches 21–22. The next integration head, `962298a4`, included Chat patches 23–26. The window patch is now `window-27-inset-outline.patch`. The drift checker applies it after both sets and reproduces the combined vendor tree. [GPUI patch record](../../../../vendor/gpui/PATCHES.md)

The 100-detent Icons CPU profiles on `f3ec11c9` and `60dbfec1` used gperftools at 500 Hz. They recorded 826 and 870 samples. The stacks included 283 and 233 Taffy samples, four and one resolved transition samples, and zero and one deferred caption samples. The profile did not show dedicated drop-paint work during the scroll. Source inspection found an extra clipping layout container in the settled view and drag-style setup that ran even before a drag. The follow-up removes that extra layout in settled frames and enables the resolved drop feedback only during a drag and its short departure. GPUI allocates the outline only when an element has one.

```sh
/usr/bin/python3 benchmarks/native/journey-process.py dbus-run-session -- \
  xvfb-run -a -s '-noreset -screen 0 1440x900x24' /usr/bin/python3 \
  benchmarks/native/window/selection-rectangle.py BUILD/amplefile-desktop icons --profile OUTPUT.prof
```

One pre-merge series compared `6d937c2c` with `f3ec11c9` across nine interleaved optimized pairs on private session and system buses. The baseline and candidate medians were 43.279 and 49.805 ms. The median paired change was −0.679 ms, with paired changes ranging from −17.368 to +15.117 ms. One-minute host load ranged from 11.46 to 16.00 across 12 logical CPUs. This series occurred under contention and did not meet the quiet-host condition. [Paired wheel data](window-followup.json)

The first merged comparison used `3497c52f` and its integration parent `b801c6eb`. The 12-CPU host was 85.45% idle with a one-minute load of 3.88 just before the run. The nine pairs had baseline and candidate medians of 25.041 and 25.158 ms. The median paired change was +0.196 ms, above the requested threshold. The drop outline still owned an element ID above every visible tile. Commit `b8578788` moves it to an absolute sibling that exists only while drop feedback is present. This keeps the outline ID out of the virtual list's element state, including while it animates. [Paired wheel data](window-followup.json)

The resumed 100,000-file comparison used the optimized `613febb2` candidate and `962298a4` baseline. The integration head `f811e71a` adds a terminal test fixture change under `#[cfg(test)]`, so the frozen baseline has the same release code. The host was 85.96% idle immediately before the run. One-minute load ranged from 3.34 to 3.98 across 12 logical CPUs during the trials. All nine interleaved pairs used private session and system buses. The baseline median was 25.079 ms, the candidate median was 25.098 ms, and the median paired change was −0.001 ms. The paired changes ranged from −0.798 to +0.576 ms. [Paired wheel data](window-followup.json)

The follow-up shares the released brand raster directly with GPUI. The native picker uses the same raster at its existing size. With a private X11 window manager, the first file window presented the 460 ms lockup entrance. The tagged opacity curve missed by 0.007 of full opacity and the linear alternative missed by 0.150. The measured vertical travel was within 0.059 px of the predicted rise. Both Reduce Motion settings showed the same settled color and vertical position on the first visible brand frame. [Follow-up frames](window-followup.json)

The compact-tab probe resized one window without another pointer event. Inactive widths of 71–72 px removed Close, widths of 74–75 px restored it, and the 132 px active tab kept Close throughout. Ordinary motion, app Reduce Motion and system Reduce Motion passed the same resize probe. Close and New Tab both passed the 110 ms Ease Out fill and glyph-color comparisons against linear and snapped under both Reduce Motion settings. [Follow-up frames](window-followup.json)

A real compression operation was captured while its width moved from 21 to 58 px. The best 120 ms linear fit missed by 2.292 px, versus 7.951 px for Smooth. A smaller progress step also separated the two curves. Both Reduce Motion settings jumped between reported widths. The desktop suite exercises interrupted width changes. [Follow-up frames](window-followup.json)

Archiving a Chat produced an opacity trace with a 0.138 maximum deviation from 180 ms Ease Out. The linear fit missed by 0.204, outside the probe's 0.15 tolerance. Both Reduce Motion settings showed a single change from the resting paint to the final paint. Show All grew the visible list by 42 px and mounted the next row. The button travel fit 180 ms Smooth within 0.438 px, compared with 12.713 px for linear. Aligned to the list's onset, the arriving row's title opacity fit Ease Out within 0.010 and missed linear by 0.125. Both Reduce Motion settings snapped. The ordinary badge, count, and whole Chats departure curves still need coverage. The missing generic `.fm-field` rule at `file-manager.css:3714` belongs to the composer in `FileManagerPanel.tsx`. The shared Automations and Inspector entries are on the panel. [Motion inventory](inventory.md) [Follow-up frames](window-followup.json)

The Hide Update opacity fit 120 ms Ease Out with a maximum error of 3.612 gray levels on hover and 2.214 on neighboring focus. A linear fit missed by 21.323 and 20.335 levels. The update card leaves the accessibility tree immediately. Its clipped paint fit the combined 180 ms Smooth height and Ease Out fade within 1.54 gray levels. Making only opacity linear missed by 24.289 levels, and making only height linear missed by 44.720. Both reduced captures skipped the departure. The folder drop tint fit 110 ms Ease Out, and the content ring's appearance and departure fit 140 ms Ease Out and rejected linear. [Follow-up frames](window-followup.json)

Closing the Chats disclosure fit the combined 180 ms collapse and fade within 0.008 of normalized title opacity. The best fit with linear opacity missed by 0.074, and the best fit with linear height missed by 0.202. The earlier opening capture also rejected linear opacity, and both app and system Reduce Motion snapped in both directions. [Follow-up frames](window-followup.json)

```sh
capture=benchmarks/native/product-parity/motion/capture.sh
build=target/motion-window/followup/resumed/bin/amplefile-desktop
LP_NUM_THREADS=2 bash "$capture" "$build" --file-window tabs
LP_NUM_THREADS=2 bash "$capture" "$build" --file-window tabs --compact-only --reduced app
LP_NUM_THREADS=2 bash "$capture" "$build" --file-window operations --determinate
LP_NUM_THREADS=3 bash "$capture" "$build" --file-window chats --chat-list
for component in chats updates drops brand; do
  LP_NUM_THREADS=2 bash "$capture" "$build" --file-window "$component"
done
```

At `489ac6bb`, the complete workspace suite passed with 640 passing tests and 21 ignored tests. The workspace check, strict workspace Clippy, formatting and both vendor drift checks also passed. The workspace tests used a short real fixture path after setup attempts hit the Unix-socket path length and then resolved a symlink in canonical-path assertions. All 27 AT-SPI walks passed in one aggregate on that release binary. The aggregate retried six initial-tree timeouts in fresh sessions.

The aggregate window sweep passed 39 of 46 cases on `6b8e80b6`. The other seven passed at `489ac6bb` in fresh isolated runs. The reruns covered smoke, folder actions, file navigation, recorder, recorder setup, the recorder's accessible question, and dialog motion. File Window and Pointer Feedback passed again on `c834f860`, as did all 27 AT-SPI walks in one aggregate. The workspace source check required moving the new tab color literals into the palette, which `6d937c2c` does.

The resumed checks use the order build, accessibility, window sweep, then paired List and idle measurements. The final workspace run at `613febb2` passed 644 tests with 21 ignored. There were zero OOM kills during the serial build and test phase. All 27 AT-SPI walks passed together on the corresponding release binary with one initial-tree retry. Merge `ea096985` carries `7749d207`, a documentation-only update to the integration parent.

The restarted sweep finished all 46 journeys with 44 passes. The installed desktop lost its accessibility connection during the busy-volume check in `window-eject-loop-reference`. The installed executable had switched to 0.5.0 by the time this check ran. In `window-recorder`, the final two-window restore check reported the `concepts` breadcrumb after searching both restored windows for `appearance`. Both outcomes repeated in fresh sessions. The baseline smoke diagnostic stopped earlier waiting for Connect This Folder. The native eject journey, File Window, Dialog Motion, Panel Motion, Pointer Feedback, Mutter, and Niri passed.

Five additional 100,000-file release pairs ran serially after the sweep. CPU figures are percentages of one logical core. The desktop idle median difference represents four CPU ticks in 30 seconds. Individual paired differences ranged from −0.133 to +0.733 percentage points. [Paired measurements](window-followup.json)

| Workload | Baseline median | Candidate median | Median paired change |
| --- | ---: | ---: | ---: |
| List wheel | 25.303 ms | 24.981 ms | −0.194 ms |
| Idle desktop CPU | 0.267% | 0.400% | +0.133 percentage points |
| Idle Engine CPU | 0.033% | 0.033% | −0.033 percentage points |

A separate 45-second idle profile measured 19 desktop ticks on the baseline and 20 on the candidate. Both Engine runs used two ticks. The profiler recorded eight baseline and 14 candidate samples. Neither capture included a resolved transition, drop outline, or deferred caption stack. The sample count is too small to attribute the paired idle difference to a specific call path. [Idle samples](window-followup.json)

```sh
cargo fmt --all
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 1
cargo test --workspace --locked --offline -j 1 --no-fail-fast
cargo clippy --workspace --all-targets --locked --offline -j 1 -- -D warnings
cargo test --manifest-path vendor/gpui/Cargo.toml --target-dir target/motion-window/gpui-test-artifacts --locked --offline -j 1 --no-fail-fast
cargo test --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 1 --no-fail-fast
python3 scripts/check-gpui-vendor.py
python3 scripts/check-accesskit-vendor.py
export AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/debug/profile_journey"
bash benchmarks/native/accessibility/run-parity.sh target/motion-window/followup/resumed/bin/amplefile-desktop all
bash benchmarks/native/run-all-journeys.sh 'window-*'
```

The standalone vendored GPUI suite still stops at offline resolution of `backtrace`. The workspace suites and both drift checks passed. The final fixture audit found no lane-owned mounts and the cgroup recorded zero OOM kills.

## Focused merge recheck

The recheck ran `7749d207` and `d5840b1d` back to back in three base-then-tip pairs for each named journey. Both used the same recorder and smoke-example binaries. Each run used a fresh Xvfb display, profile and session bus. The scratch runner only selected the frozen build directory and the pinned reference executable. It preserved the journey assertions.

`window-eject-loop-reference` passed all six runs using the same private extraction of the Linux 0.4.1-1 RPM. The RPM has SHA-256 `8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c` and carries the MIT license and bundled notices. The extracted desktop has SHA-256 `575c503ea13451a6c7f583edba9fe75fee7002c49eda3e40951a7608cdf86c20`. [Official reference RPM](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/AmpleFile-0.4.1-1-linux-x86_64.rpm)

| Recorder pair | Base `7749d207` | Tip `d5840b1d` |
| --- | --- | --- |
| 1 | Settings did not select and focus AI Providers | AT-SPI returned UnknownInterface for Send Answer |
| 2 | Settings did not select and focus AI Models | Settings did not select and focus AI Models |
| 3 | All nine Recorder scenarios passed, including restoring two windows | Settings did not select and focus AI Models |

The three tip Recorder runs stopped before the final restore checkpoint. A focused scratch driver then ran the original forwarding, Quit, restore and close sequence three times per build with an already connected synthetic folder. It looked for `appearance` and `concepts` in the same OCR regions, verified the two restored windows, and checked that closing the first of the duplicated `concepts` tabs left the other visible. Both builds passed three of three. The full Recorder remains intermittent before restore.

The idle recheck used five interleaved optimized pairs. Each sample began after the first row was present and the window had settled for two seconds. The pointer stayed still for 60 seconds in a 100,000-file List view. All samples used private X11, session and system buses, and ran one build at a time. One-minute host load sampled after each trial ranged from 1.56 to 6.87 across 12 logical CPUs.

| Pair | Run order | Base desktop ticks | Tip desktop ticks |
| --- | --- | ---: | ---: |
| 1 | Base, tip | 22 | 46 |
| 2 | Tip, base | 25 | 29 |
| 3 | Base, tip | 17 | 15 |
| 4 | Tip, base | 16 | 17 |
| 5 | Base, tip | 27 | 31 |

The desktop used a median of 0.367% of one logical core on the base and 0.483% on the tip. The median of the paired changes was +0.067 percentage points, or four ticks in 60 seconds. The paired changes ranged from −0.033 to +0.400 percentage points. Both Engine medians were 0.033% with a 0.000 percentage-point median paired change.

```sh
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-recheck/br/amplefile-desktop target/motion-recheck/tr/amplefile-desktop \
  target/motion-recheck/idle-pairs --mode list --seconds 60 --pairs 5
```

Separate 30-second debugger traces used the same List fixture and traced the settled window in both release builds. They counted calls at the entry to GPUI's animation-request, refresh, draw and X11 presentation functions.

| Idle call | Base | Tip |
| --- | ---: | ---: |
| X11 refresh timer | 1875 | 1876 |
| Harness update poll | 15 | 15 |
| Appearance poll | 10 | 10 |
| GPUI animation frame request | 0 | 0 |
| Explicit window refresh | 0 | 0 |
| Window draws and presentations | 1 each | 1 each |

Both draws followed a notification from the existing harness-update observer. The traces found the same idle wake sources on both builds and zero animation frame requests. The paired CPU increase remains unattributed.

The frozen binary checksums, `git diff --check`, `cargo fmt --all --check`, and both vendor drift checks passed. The recheck left no lane-owned mounts or loop devices and recorded zero OOM kills.
