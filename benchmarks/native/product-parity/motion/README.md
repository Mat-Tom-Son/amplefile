# Motion parity

The [inventory](inventory.md) records the tagged Linux 0.4.1 CSS and scripted motion. The Rust starting point is the GPUI merge `1be0b782`. The status counts describe the implemented effects. The window probes record which of those effects qualified in the isolated display.

The [dialog, menu and control lane](dialogs.md) adds grouped Settings and Tour
captures, system Reduce Motion via the private Settings portal, and resolved
shadow and brightness samples.

GPUI tracks a subtree's range in the scene and copies its last drawn operations when an exit starts. Dismissal removes the element from layout, focus and accessibility before the next paint. The window replay observes the destination clip and the snapshot belongs to its originating window, display scale and sprite atlas revision. Blade limits Gaussian sampling to the blurred rectangle and kernel margin. The first frame without blur draws directly and retires the temporary textures after the preceding GPU work finishes. [GPUI patches](../../../../vendor/gpui/PATCHES.md)

## Reproduce

Run the Settings capture at 1280×800 in a dedicated Xvfb and D-Bus session. The runner makes a new profile for each launch. It records changing X11 pixels from the backdrop and rows crossing the card. The deterministic Rust motion tests check intermediate release-scale, position, and opacity values. The pixel capture and Rust timing tests cover different parts of the effect.

```sh
LP_NUM_THREADS=2 bash benchmarks/native/product-parity/motion/capture.sh /opt/AmpleFile/amplefile-desktop --release
LP_NUM_THREADS=2 bash benchmarks/native/product-parity/motion/capture.sh /opt/AmpleFile/amplefile-desktop --release --reduced
LP_NUM_THREADS=2 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --warm
LP_NUM_THREADS=2 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --reduced
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --menu
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --menu --warm
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --menu --reduced
LP_NUM_THREADS=2 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --press
LP_NUM_THREADS=2 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --performance
```

The performance mode prepopulates 100,000 ordinary files and samples idle desktop CPU and wheel-to-first-pixel latency. Use identical Cargo profiles for the baseline and candidate and keep the two binaries and their Engine binaries in separate folders. Build the baseline from `1be0b782` into its own artifact location or copy its programs before rebuilding the candidate.

### Merged release qualification

Merge `72e7f66a` retains `424e4256` and the motion branch. The vendor checker applies the incoming Wayland patches before motion patches 13–16. The comparison builds use the same Cargo release profile. Freeze the desktop, Engine and CLI for each revision before running the comparator. Use separate Cargo targets if building both revisions from the same machine. This run reused the target for cached dependencies and forced GPUI to rebuild with `cargo clean --release -p gpui --locked --offline` after freezing the baseline.

```sh
cargo build --release --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
/usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-qualify/base-bin/amplefile-desktop \
  target/motion-qualify/tip-bin/amplefile-desktop target/motion-qualify/five-pairs
```

The driver alternates the binary order in each pair and uses a shared 100,000-file fixture with fresh profiles. Each trial gets its own Xvfb, session bus, and system bus. The List and Icons measurements use eight wheel detents and first changed filename pixels. The stationary List and waiting Worker measurements each count desktop and Engine CPU ticks over 30 seconds. The Worker trial verifies a real Engine turn against the local Pi protocol fixture before and after the sample and lets it settle at the end.

Five interleaved pairs compared the optimized `1be0b782` and `c1ea7bdc` binaries. Host load ranged from 3.57 to 10.21 during the trials. CPU is expressed as a percentage of one logical CPU. The change column is the median of the five paired differences.

| Workload | Baseline median | Merged median | Median paired change |
| --- | ---: | ---: | ---: |
| Wheel to first filename pixels, List | 25.300 ms | 25.265 ms | −0.098 ms |
| Wheel to first filename pixels, Icons | 25.180 ms | 25.140 ms | +0.096 ms |
| Stationary desktop CPU | 0.433% | 0.533% | +0.067 pp |
| Stationary Engine CPU | 0.000% | 0.033% | 0.000 pp |
| Desktop CPU during a waiting Worker turn | 19.100% | 17.966% | −0.967 pp |
| Engine CPU during a waiting Worker turn | 0.333% | 0.300% | −0.033 pp |

All paired List changes except one favored the merged build. The Icons paired differences spanned −0.50 to +1.54 ms against roughly 8 ms pixel polling. Stationary desktop CPU moved in both directions, from −0.567 to +0.267 percentage points. Its +0.067 pp paired median represents two CPU ticks over 30 seconds. The pairs show no repeatable performance regression on these workloads.

A separate 60-second stationary run per build sampled native stacks with the wheel driver's `--idle-seconds 60 --idle-profile` option. Desktop CPU was 0.600% in the baseline and 0.517% in the merged build. The 29 baseline and 11 merged stack samples included X11 refresh dispatch and ordinary GPUI drawing. The merged sample captured zero transform, inert replay, or backdrop filter stacks. The stack counts are small. The source also bypasses identity paint transforms and draws directly when the scene has no backdrop blur. The profile runs are outside the five unprofiled pairs.

For cold Settings, omit `--warm`. An XDamage recorder arms before the first invocation and reads the backdrop, right edge and top edge from one X11 image per observed damage. The geometry check uses the measured shade opacity to infer elapsed time through the 180 ms reference fade and compares the card edges with the 260 ms release scale and rise. Stable endpoints and Reduce Motion remain part of the probe.

```sh
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/motion-qualify/tip-bin/amplefile-desktop
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/motion-qualify/tip-bin/amplefile-desktop --reduced
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh /opt/AmpleFile/amplefile-desktop --release
```

Two fresh merged release launches passed the cold Settings geometry check. At backdrop progress 0.936 and 0.892 the measured card edges were within half a pixel of the reference calculation. A third launch showed its first moving card at progress 0.958, past the probe's 0.95 cutoff. The initial run during heavy host load jumped to the settled backdrop. Cold Reduce Motion showed only the endpoints. The shipped 0.4.1 reference passed the same recorder. [Paired release readings and cold frames](release-qualification.json)

### Review qualification

The GPUI fixture verifies actual X11 pixels on both sides of a fixed ancestor clip, a clip introduced within a transformed subtree, and the current exit slot. It changes paint indices before capturing from a cached child. It also checks neighboring blur regions at two opacities, untouched pixels outside them, and selection dropping transition state before deselection. The application probe opens New Folder from a context menu and measures menu text contrast and the dialog shade in the same frame.

The pre-review menu disappeared before the shade changed. The fixed release presented both in one frame. Under Reduce Motion, the recorded dialog frames had no outgoing menu paint. The 104 px file-manager button settled to 100 px in the pre-review build and 98 px in the fixed build. The 69 px standard dialog button settled to 67 px. Both fixed buttons still accepted a release inside the original hitbox.

An isolated GDB run of the GPUI fixture broke on `<blade_graphics::hal::Context>::destroy_texture`. After the fixture removed both blur rectangles, three calls came from `BladeRenderer::release_backdrop_textures` within `draw`, before the fixture quit. Sampling the unblurred pixels identified the retiring frame.

The pre-review and fixed release builds each passed one of three alternating cold Settings captures under the same thread settings within each pair. The first pair used four lavapipe threads and the next two used eight. The fixed capture at shade progress 0.914 measured the card edge at (1079, 82) against (1078.60, 81.87) from the tagged curves. The other four initial fixed-only cold attempts reached both endpoints and skipped the probe's qualifying range. The fixed Reduce Motion capture passed. [Review frames and CPU readings](review-qualification.json)

```sh
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/debug/examples/motion-paint --paint-primitives
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --menu-dialog --warm
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --menu-dialog --reduced
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --press
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh target/debug/amplefile-desktop --file-manager-press
```

The additional release CPU workload compares frozen pre-review and fixed builds. It opens Go to Folder and verifies the input's focus and changing caret pixels before and after a 30-second sample. It uses the same private system and session buses as the 100,000-file and waiting Worker trials.

The release at `1e04560b` completed five interleaved pairs against `1be0b782` under the original performance brief. This measurement preceded the pointer-cancellation follow-up. CPU percentages use one logical CPU as the denominator. The last column is the median of the paired differences.

| Workload | Baseline median | Fixed median | Median paired change |
| --- | ---: | ---: | ---: |
| Wheel to first filename pixels, List | 25.065 ms | 25.428 ms | +0.501 ms |
| Wheel to first filename pixels, Icons | 25.190 ms | 24.970 ms | −0.300 ms |
| Stationary desktop CPU | 0.267% | 0.333% | +0.033 pp |
| Desktop CPU during a waiting Worker turn | 19.633% | 18.366% | −0.300 pp |

In five additional pairs against the pre-review release, median desktop CPU with the dialog caret blinking was 15.900% before the changes and 15.667% after. The median paired change was −0.233 percentage points, with four pairs lower and one higher. Paint now records the subtree range on every frame and copies its commands when the exit begins.

```sh
/usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-qualify/tip-bin/amplefile-desktop \
  target/motion-review/fixed-bin/amplefile-desktop target/motion-review/dialog-pairs --mode dialog
```

### Pointer-cancellation follow-up

The window sweep detected a row that stayed pressed after a cancelled click. The rapid-pointer probe queues mouse-down, movement outside, and mouse-up together. On the pre-review release and the first review release, two of three attempts left the white resting row gray at (212, 212, 213). At `08d79930`, all three returned to white. GPUI clears the active style using the existing mouse-up handler even when no paint ran after mouse-down.

The optimized follow-up passed the clipped paint, kernel margin, cached replay, both press scales, and menu-to-dialog probes. Reduce Motion passed. Cold Settings passed on the second fresh launch. The recorder measured (1079, 82) at shade progress 0.914, within half a pixel of the tagged curves. The first launch skipped the qualifying range.

```sh
LP_NUM_THREADS=4 bash benchmarks/native/product-parity/motion/capture.sh \
  target/motion-final/final-bin/amplefile-desktop --rapid-pointer
```

Five fresh interleaved pairs compared the pointer-cancellation release with
`1be0b782`. The wheel differences were below the probe's 8 ms polling interval.
The stationary desktop CPU median paired difference was one CPU tick in 30
seconds. Stationary and Worker CPU moved in both directions across trials.

| Workload | Baseline median | Final median | Median paired change |
| --- | ---: | ---: | ---: |
| Wheel to first filename pixels, List | 25.123 ms | 25.202 ms | +0.024 ms |
| Wheel to first filename pixels, Icons | 25.029 ms | 25.140 ms | +0.046 ms |
| Stationary desktop CPU | 0.367% | 0.467% | +0.033 pp |
| Desktop CPU during a waiting Worker turn | 18.733% | 18.766% | −0.133 pp |

In the five final dialog pairs, pre-review desktop CPU had a median of 14.700%
and the final release had a median of 14.933%. The median paired difference was
−0.033 percentage points. The five paired differences ranged from −1.200 to
+1.500 percentage points. [Final readings and frame captures](final-review-qualification.json)

```sh
/usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-qualify/base-bin/amplefile-desktop \
  target/motion-final/final-bin/amplefile-desktop target/motion-final/performance-pairs
/usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/motion-qualify/tip-bin/amplefile-desktop \
  target/motion-final/final-bin/amplefile-desktop target/motion-final/dialog-pairs --mode dialog
```

## Local verification tools

Xvfb, X11, AT-SPI, the cached OCR models, and Mesa came from the existing test machine. The fixture window manager was compiled from the repository. These downloads were built or extracted under the lane's `target/` folder.

| Artifact | License | SHA-256 |
| --- | --- | --- |
| [xdotool 3.20211022.1 source](https://codeload.github.com/jordansissel/xdotool/tar.gz/refs/tags/v3.20211022.1) | BSD 3-Clause | `82b15a944a5e82fee15e0f6116bd9f642bc3d0bb6989fc0ca5ad9dfe35de0847` |
| [libXinerama 1.1.5 source](https://www.x.org/releases/individual/lib/libXinerama-1.1.5.tar.xz) | X11 notices in COPYING | `5094d1f0fcc1828cb1696d0d39d9e866ae32520c54d01f618f1a3c1e30c2085c` |
| [Fedora Tesseract 5.5.4-1](https://download-ib01.fedoraproject.org/pub/fedora/linux/updates/44/Everything/x86_64/Packages/t/tesseract-5.5.4-1.fc44.x86_64.rpm) | Apache-2.0 | `8b23290fbe9683dd87ec0239bfa5c4322081da4c52c64a6a4b31102db0b2e0c7` |
| [Fedora Openbox 3.6.1-30](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `a929bae04b9aae5ee262f64329c12afda9a7629cddcb868d483b82d7907f72f8` |
| [Fedora Openbox libraries 3.6.1-30](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-libs-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `4036e57e71b2e5ea2424f4c26d6ae3e5809d46a50f18050f945727680e768e32` |
| [Fedora imlib2 1.12.5-2](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/i/imlib2-1.12.5-2.fc44.x86_64.rpm) | Imlib2 | `a014abd7682ffa7d49d047b10537eff151ce1bb82db00662259845c84fecb42a` |
| [Fedora foot 1.26.1-1](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/f/foot-1.26.1-1.fc44.x86_64.rpm) | MIT and CC-BY-SA-4.0 | `9ad86a78e3b8bdeee4227f18c2d4c249366abfbb6810c9507f671bfce0eeebcd` |

## Pre-merge results

The release Settings capture observed intermediate changes on open and close. Reduce Motion reached the settled backdrop and card geometry directly in both builds. The cold Rust Settings capture saw an early shade change and then a settled frame. A warm capture recorded six opening and four closing samples, including intermediate shade and card geometry. The Rust timing tests passed at the release curve's sampled fractions. The Cancel button measured 69 px before pressing and 67 px while held. Release inside its original hitbox dismissed the dialog. The file-list probe saw the 14 px horizontal and 3 px vertical starting offsets, and the Reduce Motion listing stayed at its settled coordinates. [Raw samples](samples.json)

The file context menu passed the position, scale and intermediate paint checks on entrance and exit in both the cold and warm runs. The Reduce Motion run showed two endpoint frames in each direction. The probe estimates opacity from change along the settled pixel colors and compares observed size and anchor with the reference keyframes. The deterministic Rust timing tests check the curves independently of X11 presentation latency.

The file-list guard improved the candidate median from 91.69 ms to 83.16 ms in the first settled pairs. Their baselines measured 72.47 ms and 77.06 ms. A later pair measured 146.88 ms for the baseline and 100.24 ms for the candidate. Across the two post-guard pairs idle CPU ranged from 0.67–1.33% for the baseline and 1.00–1.67% for the candidate. One CPU tick is 0.33 percentage points over a three-second sample. The pairs do not establish unchanged CPU or scrolling latency.

All 27 AT-SPI walks passed across the sweeps and targeted reruns. The original File Window retry followed the tab context-menu fix. In the later sweep, the Settings Controls driver attempted Send Message before the button was ready. The updated walk waited for the enabled button and passed the live and settled Work Steps checks. The X11 pointer journey returned to the starting color after releasing outside the row in both themes. [Raw samples](samples.json)

All 46 window journeys passed across the sweep and targeted reruns. The initial sweep had 37 passes. The reruns recovered the confirmation-card OCR checks, Full Screen, Child Chats, the recorder and its accessible-question case, pointer feedback, Chrome drag, and the ordinary and reduced-motion Dialog Motion pilot. The OCR probes now read the confirmation card bounds while the backdrop is blurred. Full Screen uses Openbox. The Chrome peer uses a short socket path that points into its disposable journey fixture.

## Final check commands

Run Cargo checks serially. GUI tests use a disposable profile and session with `GVFS_DISABLE_FUSE=1`.

```sh
cargo fmt --all
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --locked --offline -j 2 -p amplefile-desktop --no-fail-fast
cargo test --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 2 --no-fail-fast
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example motion-paint --example window-smoke --example accessibility_smoke
cargo build --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 2 --bins
python3 scripts/check-gpui-vendor.py
python3 scripts/check-accesskit-vendor.py
git diff --check
```

The accessibility sweep uses `benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all`. The window sweep uses `benchmarks/native/run-all-journeys.sh 'window-*'`. For the isolated X11 runs, the fixture executables were on `PATH`, `AMPLEFILE_PILOT_OPENBOX` pointed to the local Openbox wrapper, and `AMPLEFILE_WINDOW_CPU_SAMPLER` pointed to `target/debug/profile_journey`.

The pre-merge desktop suite ran 129 passing tests with one ignored. On the merged tree, formatting and the workspace check passed, and the desktop suite ran 133 passing tests with one ignored. All three benchmark binaries built. The benchmark crate has no registered unit tests and is exercised through the real window journeys. Both vendor drift checks passed on the merged tree.

All 27 AT-SPI walks passed on the frozen merged release build using `benchmarks/native/accessibility/run-parity.sh target/motion-qualify/tip-bin/amplefile-desktop all`. The driver retried four walks in fresh sessions when the initial tree did not arrive.

The merged `benchmarks/native/run-all-journeys.sh 'window-*'` sweep passed 45 of 46 journeys. The recorder timed out waiting for keyboard focus on AI Models. A fresh `benchmarks/native/run-all-journeys.sh window-recorder` run passed all nine recorder scenarios, bringing the merged total to 46 of 46 across both runs. The merged sweep passed Dialog Motion, Panel Motion, Pointer Feedback, Mutter, and Niri. The lane had no mounts left after the sessions ended.

The standalone GPUI test command was `cargo test --manifest-path vendor/gpui/Cargo.toml --target-dir target/motion-gpui-test-artifacts --locked --offline -j 2 --no-fail-fast`. Its pinned `backtrace` dependency was absent from the offline cache.

Review verification repeated the workspace, desktop, benchmark and vendor checks. The desktop suite again passed 133 tests with one ignored, and the benchmark crate built all three test binaries. Standalone GPUI was still blocked at offline resolution of `backtrace`. All 27 AT-SPI walks passed on the fixed release. Drive Menu retried once in a fresh session after its initial tree did not arrive.

After the pointer-cancellation fix, the workspace check, 133 desktop tests and both vendor checks passed again. All 27 AT-SPI walks passed across the sweep and a fresh Chooser rerun after its original AT-SPI session disappeared. The full review sweep passed 44 window journeys on its first run. Window Smoke passed its fresh session after a Settings focus timeout, and Pointer Feedback passed after the cancellation fix. Targeted rechecks on the final code also passed Dialog Motion, Panel Motion, Mutter and Niri. File Navigation missed its keyboard selection checkpoint in two debug runs and passed the same journey on both frozen release builds.

## Motion parity register

The context menu opened on a real file both in the center of the file list and
at a clamped window edge. The presented menu grew from its anchor and faded
back to a clean file list with Escape. App and system Reduce Motion both showed
the endpoints. The Cancel button painted 84 of its 88 resting pixels while
held. Pointer release in its original hitbox still closed the dialog. The
New Folder hover captured six intermediate fills and fit 110 ms Ease Out.
[Frame readings](lane-frames.json)

At 900 × 540, the composer's Model and Context popovers opened above their triggers.
Both popovers' moving edges matched the entrance and exit transforms. Context
shared its right edge with the trigger, and its pill fill fit 110 ms CSS Ease.
App and system Reduce Motion both presented the endpoints for Model and
Context. [Composer frames](lane-frames.json)

The Info captures used a disposable Connected Folder and enabled its first
Automation through the real switch. The track and the 14 px knob slide fit
200 ms CSS Ease. Collapsing Automations removed its switches from AT-SPI
and replayed the narrowing layout and its fade. The panel captures also
qualified the heading hover, caret, inactive History tab hover and
Customize tile press. [Info and sidebar readings](lane-frames.json)
The segmented thumb qualified at 240 px and 237 px and returned from an
interrupted slide without jumping to the far end. Panel Motion presented
zero idle frames during each 1.6-second settled sample. Its probe reads
the thumb and trough colors from the app's current appearance.

```sh
bash benchmarks/native/product-parity/motion/capture.sh "$candidate" --menu --warm
bash benchmarks/native/product-parity/motion/capture.sh "$candidate" --menu --clamped-menu --warm
bash benchmarks/native/product-parity/motion/capture.sh "$candidate" --press --dialog-size 900 600
bash benchmarks/native/product-parity/motion/capture.sh "$candidate" --dialog-components --dialog-group panels
bash benchmarks/native/product-parity/motion/capture.sh "$candidate" --dialog-components --dialog-group composer --dialog-size 900 540
```

Repeat the menu and panel captures with `--reduced` and `--system-reduced`
for the two independent preferences.

### Release performance

Five interleaved pairs compared optimized builds of `4e037b61` and
`e98d857c` against the same 100,000 files. Xvfb used lavapipe with four
threads. The idle samples lasted 30 seconds after the pointer settled.
The Engine binary was identical in both builds. [Pair records](lane-performance.json)

| Workload | Baseline | Candidate | Median paired change |
| --- | ---: | ---: | ---: |
| List wheel to changed filename pixels | 24.952 ms | 25.373 ms | +0.069 ms |
| Icons wheel to changed filename pixels | 24.832 ms | 24.876 ms | +0.045 ms |
| Stationary desktop CPU | 0.367% | 0.400% | 0.000 percentage points |
| Stationary Engine CPU | 0.033% | 0.033% | 0.000 percentage points |

The wheel shifts were below the probe's 8 ms polling interval. The pooled
95th-percentile readings were 33.365 → 33.148 ms for List and
33.143 → 33.193 ms for Icons. The stationary CPU measurements fluctuated
by individual process ticks between pairs.

```sh
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  "$baseline" "$candidate" target/motion-release-pairs \
  --mode list --mode icons --pairs 5 --seconds 30
```

Three confirmation pairs on `af4a64a3` used the same baseline and 15-second
idle samples. List measured 24.842 → 24.877 ms (−0.032 ms median paired change)
and Icons measured 24.873 → 25.605 ms (+0.731 ms). Stationary desktop CPU was
0.400% in both builds. The median paired CPU change rounded to zero for both
Desktop and Engine. [Confirmation pairs](lane-performance.json)

A final 30-second pair on `9033a7ad` measured 24.941 → 24.857 ms for List
and 24.879 → 24.983 ms for Icons. The Desktop used 12 CPU ticks in both
builds and the Engine used two. [Final pair](lane-performance.json)

### Lane checks

Formatting, geometry, vendor drift, repository checks, workspace type checking,
Clippy and the full workspace test suite passed. The geometry check reported
zero legacy calls across zero files. Workspace tests ran with a disposable
profile, `GVFS_DISABLE_FUSE=1`, and the cached reader models via
`AMPLEFILE_READER_MODEL_CACHE`. The standard harnesses reported 663 passed and
21 ignored. The 95,311,744-byte `harness_protocols` executable passed all its
checks.

```sh
cargo fmt --all --check
python3 -I scripts/check-ui-geometry.py
python3 -I scripts/check-gpui-vendor.py
node scripts/check-repository.mjs
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --locked --offline -j 2 --all-targets --workspace -- -D warnings
unset CARGO_PROFILE_TEST_DEBUG
dbus-run-session -- cargo test --locked --offline -j 2 --no-fail-fast --workspace
```

Dialog Motion, Panel Motion and Pointer Feedback passed. The File Window,
Dialogs, Settings Controls, Drive Menu, Nested Folders, Chats Filter and
Domain Controls AT-SPI journeys passed against the optimized release.

```sh
for journey in window-dialog-motion window-panel-motion window-pointer-feedback; do
  GVFS_DISABLE_FUSE=1 bash benchmarks/native/run-all-journeys.sh "$journey"
done
for journey in window dialogs settings-controls drive-menu nested-folders chats-filter domain-controls; do
  GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local bash benchmarks/native/accessibility/run-parity.sh "$candidate" "$journey"
done
```

## Remaining parity

The inventory records 69 matched, 46 partial, 2 missing and 14 not applicable effects. The exclusions are the deferred Browser pane and the reference's unused glide helper. Each effect lists its current Rust behavior and gap.

- Folder tabs and nested sidebar folders now shrink their layout slots while their captured paint leaves. Several other row and card departures still remove their layout slots immediately. [File-window qualification](window-qualification.md)
- Chat swaps and transcript entry still replace their contents directly. Work Steps enter individually, while disclosure geometry and the text shimmer remain immediate or absent on those surfaces.
- Common dialogs, menus, model catalogs and Tour steps use inert replay. The dialog lane notes list the specialty popover and flipped placement captures that still need qualification.
- Shared controls cover foreground, fill, border, opacity, press scale, shadow, vector brightness and inset outlines. Several custom controls and specialty progress and activity marks still need qualification against the release.
