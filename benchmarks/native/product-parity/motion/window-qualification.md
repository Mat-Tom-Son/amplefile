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
