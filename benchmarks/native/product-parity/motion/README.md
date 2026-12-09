# Motion parity

The [inventory](inventory.md) records the tagged Linux 0.4.1 CSS and scripted motion. The Rust starting point is the GPUI merge `1be0b782`. The status counts describe the implemented effects. The window probes record which of those effects qualified in the isolated display.

GPUI records only scene operations for an outgoing element. Dismissal removes the element from layout, focus and accessibility before the next paint. The window can replay the saved operations while fading or scaling them. The capture belongs to its originating window, display scale and sprite atlas revision. Blade uses the normal render target on frames that have no backdrop blur. [GPUI patches](../../../../vendor/gpui/PATCHES.md)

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

## Recorded results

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
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke --example accessibility_smoke
python3 scripts/check-gpui-vendor.py
python3 scripts/check-accesskit-vendor.py
git diff --check
```

The accessibility sweep uses `benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all`. The window sweep uses `benchmarks/native/run-all-journeys.sh 'window-*'`. For the isolated X11 runs, the fixture executables were on `PATH`, `AMPLEFILE_PILOT_OPENBOX` pointed to the local Openbox wrapper, and `AMPLEFILE_WINDOW_CPU_SAMPLER` pointed to `target/debug/profile_journey`.

The desktop suite ran 129 passing tests with one ignored. All three benchmark binaries built. The benchmark crate has no registered unit tests and is exercised through the real window journeys. Both vendor drift checks passed.

The standalone GPUI test command was `cargo test --manifest-path vendor/gpui/Cargo.toml --target-dir target/motion-gpui-test-artifacts --locked --offline -j 2 --no-fail-fast`. Its pinned `backtrace` dependency was absent from the offline cache.

## Remaining parity

The inventory records 20 matched, 40 partial, 57 missing and 14 not applicable effects. The exclusions are the deferred Browser pane and the reference's unused glide helper. Each effect lists its current Rust behavior and gap.

- List and tab removal drops the layout slot immediately. Collapsing the gap requires a shrinking slot in addition to the outgoing paint.
- Chat swaps, transcript entry and Tour step changes still replace their contents directly. Work Steps enter individually, while disclosure geometry and the text shimmer remain immediate or absent.
- Common dialogs and menus use replay. Tour and specialty popovers still have independent rendering paths, including differently anchored and flipped popovers.
- Shared controls cover foreground, fill, border, opacity and press scale. The interpolator lacks shadow and filter tracks, and several controls set their own icon colors. Specialty progress and activity marks still need their release keyframes.
