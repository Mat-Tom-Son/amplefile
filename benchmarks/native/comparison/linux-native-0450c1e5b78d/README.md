# GPU time while scrolling 10,000 files on Linux

The optimized Rust file window used **574.9 ms** of graphics-engine time per ten-second scroll on the Radeon 740M, down **33.0%** from **858.4 ms** for the original Rust window. The installed release averaged **589.0 ms** alongside the optimized build. The two products used about **0.965 ms per observed filename update** in that comparison. Three runs on one machine establish the improvement over the original Rust build. The small difference between the optimized build and the release falls within the variation across release sessions.

| Build | Sessions | GPU ms per 10 s | GPU ms per visible update | Updates | Median interval | p95 interval | Intervals above 25 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Installed release alongside original | 3 | 588.6 | 0.951 | 1,856 | 16.31 ms | 19.57 ms | 0.59% |
| Original Rust | 3 | 858.4 | 1.445 | 1,782 | 16.69 ms | 19.54 ms | 0.62% |
| Installed release alongside optimized | 3 | 589.0 | 0.965 | 1,831 | 16.47 ms | 20.51 ms | 0.55% |
| Optimized Rust | 3 | 574.9 | 0.965 | 1,788 | 16.63 ms | 19.27 ms | 0.34% |
| Installed release alongside separators-only build | 2 | 587.7 | 0.960 | 1,225 | 16.34 ms | 19.80 ms | 0.65% |
| Rust with only separator changes | 2 | 722.5 | 1.215 | 1,189 | 16.65 ms | 19.45 ms | 0.59% |

The earlier comparison measured 895.5 ms for Rust and 542.5 ms for the release, a 65.1% difference. Repeating it with the same two binaries gave a 45.8% difference before changing the code. The installed release was measured again alongside each Rust variant. [Original comparison](../linux-native-d9fc6814aae5/README.md) · [Per-session statistics](summary.json)

## What changed

GPUI 0.2.2 paints a bordered element with copies of its rectangle clipped to each edge. Its Linux Blade quad vertex shader submits the original rectangle and clips in the fragment shader. A one-pixel pane edge can therefore invoke the shader across the pane. The file window now reserves the same layout space and paints a solid, one-pixel element at that edge. The separators-only build retained the original background painting and averaged **722.5 ms**. [File window implementation](../../../../crates/amplefile-desktop/src/views.rs) · [Separators-only trials](separators-only.json)

The file manager already supplies an opaque background. The optimized build also lets that surface show through the file area and ordinary unstriped rows. Selected rows and alternate stripes still paint their own colors. Wheel handling, virtualization, row metrics and the input schedule are identical across the three native versions. The other 16 package files matched the original. [Measured binaries and verification hashes](inputs.json)

## Verification

The unchanged window pilot used the original glyph masks on a private Radeon-backed 1440 × 900 output at 60 Hz, with a 1280 × 800 file window and disposable profiles. Each session injected 600 wheel events over ten seconds. A separate X connection polled the filename strokes every two milliseconds and recorded visible changes. GPU durations are differences in the app family's unique DRM-client graphics-engine counters around the same scroll routine. Observer counts can differ from physical display refresh counts. [Pilot and reproduction command](../../window/frames/README.md) · [Original masks](../linux-native-d9fc6814aae5/masks.json) · [Before trials](before.json) · [After trials](after.json)

All three optimized sessions passed the selected-row and Info checks, returned to the first three filenames with Home, and restored both folder contents and selected Info on all 60 tab switches. Scrolled OCR reached Item-2770 or Item-2775. Comparing the original and optimized screenshots at the same scroll position gave zero differing pixels in the checked names, icons, sizes, kinds, sidebar, title bar and separator regions. The second optimized session showed Item-2775 where the original showed Item-2770. A release session also ended at Item-2775. All three second-tab captures matched in the checked regions. The generated timestamps, scratch paths and free-space values vary between launches. [Pixel counts by region](pixels.json) · [Before capture](before.png) · [After capture](after.png)

A separate icon-view check opened the same folder, document and PNG thumbnail and selected the document in both builds. The file area, sidebar and selected Info pane matched pixel for pixel. The measured candidate’s Rust workspace passed 131 tests, with 9 ignored. [Icon view](icons.png)
