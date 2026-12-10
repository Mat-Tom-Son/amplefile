# Released glyphs and vertical rhythm

[New folder artwork, hover and composer captures](../follow-up/README.md)

Both apps opened the same seeded Research Atlas workspace in a 1440 × 900
window. The paired images preserve captured pixels. Each icon crop is
enlarged by 2× with nearest-neighbor sampling.
The Dark 1.2 hover image uses the prior candidate at the recorded hash.
The final candidate captured the resting state and timed out waiting for
the hover glyph. [Executable hashes](binaries.json)

| Theme and text scale | Sidebar | Chat hover | Toolbar | Info | Live glyphs at 2× |
| --- | --- | --- | --- | --- | --- |
| Light, 1.0 | [Pair](light-1.png) | [Pair](light-1-hover.png) | [Pair](light-1-toolbar.png) | [Pair](light-1-info.png) | [Pair](light-1-glyphs.png) |
| Light, 1.2 | [Pair](light-1.2.png) | [Pair](light-1.2-hover.png) | [Pair](light-1.2-toolbar.png) | [Pair](light-1.2-info.png) | [Pair](light-1.2-glyphs.png) |
| Dark, 1.0 | [Pair](dark-1.png) | [Pair](dark-1-hover.png) | [Pair](dark-1-toolbar.png) | [Pair](dark-1-info.png) | [Pair](dark-1-glyphs.png) |
| Dark, 1.2 | [Pair](dark-1.2.png) | [Pair](dark-1.2-hover.png) | [Pair](dark-1.2-toolbar.png) | [Pair](dark-1.2-info.png) | [Pair](dark-1.2-glyphs.png) |

## Geometry

The table gives maximum absolute differences across all four runs.
Coordinates start at each sidebar's upper-left surface edge. The release
edge is at screen y=40 and Rust's is at y=39. Heading vertical positions
use the lowest painted text pixel as a baseline proxy.
[Measured geometry](geometry.tsv), [Executable hashes](binaries.json)

| Controls | Pairs at each scale and theme | Δx (px) | Δy (px) | Δwidth (px) |
| --- | ---: | ---: | ---: | ---: |
| Sidebar, including the Update and Settings footer | 91 | 1.000 | 1.891 | 0.875 |
| Toolbar | 8 | 44.000 | 0.156 | 0.109 |
| Info, above the composer | 8 | 0.750 | 1.969 | 0.766 |
| Info composer | 6 | 0.000 | 10.000 | 21.000 |

All four runs passed 104 of 113 comparisons. The toolbar's Icons, List and
Action controls sit 44 px farther right in Rust. The 0.4.1 Browser capsule
occupies those 44 px. The three controls align exactly when the release
slot is projected out. The raw measurements still fail. Browser is
deferred in the preview. [FE-WIN-026](../../../parity-register/FE-WIN.json)

Including the screen y origin, 93 of 113 comparisons meet the tolerance
in each run. Six styled folder and Chat marks and five Info controls
exceed 2 px vertically, with maxima of 2.891 px and 2.969 px respectively.

The three suggestion chips, input, Send button and model control sit 5 px
high at Standard and 10 px high at Large. The model control is 15 px wider
at Standard and 21 px wider at Large. The round keeps layout changes in
the sidebar, main toolbar and Info content above the Chat-owned composer.

All sidebar headings use weight 600. Their resolved color matches the
release in Light (`#66666c`) and Dark (`#a2a2a9`). The lowest painted text
pixel differs by at most 1 px across the section headings.

## Glyphs

The 87-ID catalog pairs the released source drawing with the bundled SVG.
The atlas renders both at 2× and checks identical rasterized alpha with
librsvg. The live crops also show Chrome and GPUI rasterization at the
actual on-screen size. [Light atlas](light-atlas.png),
[Dark atlas](dark-atlas.png), [Mapping](../README.md#released-glyphs),
[Release import inventory](release-fluent-inventory.tsv)

At Standard in Dark, the painted bounds of Recents, Downloads, Pictures,
File System and Search match at 14×14, 14×14, 14×12, 14×10 and 13×13 px,
respectively. Their normalized ink coverage is at least as high in the
Rust capture. Coverage is summed pixel contrast divided by peak contrast.
The SVGs retain the source stroke widths. The center of the Update Pi
dot matches the release's `#0a64d6` across all four pairs.
[Pixel samples](ink.tsv)

Live crops cover the sidebar, toolbar and Info fixture. Connected Folder
and file-kind drawings use separate renderers, and the folder art differs
in the sidebar crops. The 0.4.1 provider-key field uses `Eye20Regular` and
`EyeOff20Regular`. The corresponding Rust visibility command uses a text
label. [Rust key visibility control](../../../../../crates/amplefile-desktop/src/settings_images.rs)

## Reproduce

Use a debug build so the sidebar instrumentation emits GPUI paint
measurements. The reference uses sandboxed Chromium. If the release's
preparation exits on a timeout, inspect the resulting runtime scale and
interaction receipts before using its capture.

```sh
cargo build --locked --offline -j 1 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
benchmarks/native/visual/run.sh --state sidebar --text-size standard
benchmarks/native/visual/run.sh --state sidebar --text-size large
out=benchmarks/native/product-parity/design-system/glyphs
/usr/bin/python3 -B benchmarks/native/visual/check_sidebar.py "$STANDARD_RUN" "$LARGE_RUN" "$out"
/usr/bin/python3 -B benchmarks/native/visual/glyph_crops.py "$STANDARD_RUN" "$LARGE_RUN" "$out"
/usr/bin/python3 -B benchmarks/native/visual/glyph_atlas.py "$FLUENT_ARCHIVE" "$out"
/usr/bin/python3 -B scripts/generate-desktop-ui-icons.py --check "$FLUENT_ARCHIVE"
```

## Verification

The workspace suite passed on the candidate used for the runtime evidence.
The AT-SPI sweep passed 18 of 25 walks. The main window, nested folders,
Chat filtering, app updates and Worker Search passed. The failed walks
were Dialogs, Settings Controls, Ordinary Notice, Folder Tabs, Listing
Details, New Window Position and Request Work.

The window sweep passed 27 of 46 journeys. Both eject fixtures failed to
expose a test drive. Most other failures came from accessibility lookups,
including the Settings smoke test and the file-undo and setup recorders.
The backend-only merge at `a0012dfc` landed during the runtime sweep.
The captures and sweeps used the frozen pre-merge candidate. Formatting,
the all-targets workspace check and strict workspace Clippy passed again
after the merge.

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked --offline -j 1
cargo clippy --workspace --all-targets --locked --offline -j 1 -- -D warnings
RUST_TEST_THREADS=1 cargo test --workspace --locked --offline -j 1 --no-fail-fast
benchmarks/native/accessibility/run-parity.sh "$PWD/target/debug/amplefile-desktop" all
benchmarks/native/run-all-journeys.sh 'window-*'
python3 scripts/check-ui-geometry.py
/usr/bin/python3 -B benchmarks/native/visual/test_compare.py
git diff --check
node scripts/check-repository.mjs
```

The geometry lint passed with 1,122 legacy calls across 87 files.
The repository check reported thirteen broken links outside this evidence,
including six paths moved in the backend merge.
The [100,000-file scroll and idle CPU measurements](../README.md) predate
this round.
