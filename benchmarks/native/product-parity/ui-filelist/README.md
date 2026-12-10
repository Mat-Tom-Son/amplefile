# File window design-system parity

The file window uses the shared List and Icons geometry, file artwork,
column headers, path footer, Search and Best Matches, Trash, Recents,
Preview, Info rows, and folder tabs. Folder tabs sit under the file toolbar.
The release renderer measurements cover dark and light at Standard and Large
Text Size. [Measured geometry](../design-system/linux-0.4.1-geometry.json) ·
[Component mappings and gallery](../design-system/README.md#file-window)

The baseline is the design-system foundation at `18d156ed`. The comparison
uses the extracted Linux 0.4.1 executable and optimized Rust binaries. Each
pair shows 0.4.1 on the left and Rust on the right. The score includes all
named on-screen AT-SPI elements. The gate uses the existing tolerance of
±2 px for position and size and 0 pt for font size when both trees report it.
[Visual harness](../../visual/README.md) · [Tolerance](../../visual/tolerances.json)

In List view the first table row holds the sortable column headers, and each
file row exposes its displayed cells. The nested-folder journey selects
Field Studies and verifies the Kind cell reads **Connected Folder** in both
apps.

## Reproduce

Build the desktop, Engine and CLI with Cargo. Set `VISUAL_RELEASE` to the
extracted Linux 0.4.1 executable and `VISUAL_RUST` to the optimized Rust
executable. When Openbox or xdotool are installed privately, set
`VISUAL_OPENBOX` and `VISUAL_XDOTOOL` to their executable paths.

```sh
cargo build --release --locked --offline -j 4 \
  -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins \
  --example gallery --example window-smoke --example accessibility_smoke

for scale in 1.0 1.2; do
  benchmarks/native/visual/run.sh --text-scale "$scale" \
    --state list-selection --state icons-selection \
    --state info-file --state info-folder --state info-standard \
    --state search --state best-matches --state trash --state recents \
    --state folder-tabs --state preview --state connected-folder-kind \
    --evidence-dir "benchmarks/native/product-parity/ui-filelist/$scale"
done
```

## Before and after

Ten states have before and after captures. Best Matches and nested Connected Folder
Kind have dedicated candidate captures. Each linked pair shows Linux 0.4.1
on the left and Rust on the right.

| Text scale | Theme | Before | After | Outside tolerance or only in one app after |
| --- | --- | ---: | ---: | ---: |
| 1.0 | dark | 123 / 1554 (7.92%) | 552 / 1553 (35.54%) | 1001 |
| 1.0 | light | 123 / 1554 (7.92%) | 554 / 1553 (35.67%) | 999 |
| 1.2 | dark | 44 / 1547 (2.84%) | 558 / 1553 (35.93%) | 995 |
| 1.2 | light | 44 / 1554 (2.83%) | 560 / 1553 (36.06%) | 993 |

### Text scale 1.0

| State | Dark before → after | Light before → after |
| --- | ---: | ---: |
| List selection | 7.4% → [34.7%](1.0/dark/list-selection-pair.png) | 7.4% → [34.7%](1.0/light/list-selection-pair.png) |
| Icons selection | 11.5% → [33.8%](1.0/dark/icons-selection-pair.png) | 11.5% → [33.8%](1.0/light/icons-selection-pair.png) |
| File Info | 7.4% → [34.7%](1.0/dark/info-file-pair.png) | 7.4% → [34.7%](1.0/light/info-file-pair.png) |
| Folder Info | 7.3% → [33.7%](1.0/dark/info-folder-pair.png) | 7.3% → [34.7%](1.0/light/info-folder-pair.png) |
| Standard Folder Info | 13.7% → [40.4%](1.0/dark/info-standard-pair.png) | 13.7% → [40.4%](1.0/light/info-standard-pair.png) |
| Search | 11.9% → [33.0%](1.0/dark/search-pair.png) | 11.9% → [33.0%](1.0/light/search-pair.png) |
| Best Matches | — → [25.3%](1.0/dark/best-matches-pair.png) | — → [25.3%](1.0/light/best-matches-pair.png) |
| Trash | 12.5% → [35.8%](1.0/dark/trash-pair.png) | 12.5% → [35.8%](1.0/light/trash-pair.png) |
| Recents | 11.6% → [33.9%](1.0/dark/recents-pair.png) | 11.6% → [33.9%](1.0/light/recents-pair.png) |
| Folder tabs | 1.9% → [40.8%](1.0/dark/folder-tabs-pair.png) | 1.9% → [40.8%](1.0/light/folder-tabs-pair.png) |
| Preview | 0.6% → [35.8%](1.0/dark/preview-pair.png) | 0.6% → [35.8%](1.0/light/preview-pair.png) |
| Nested Connected Folder Kind | — → [34.3%](1.0/dark/connected-folder-kind-pair.png) | — → [34.3%](1.0/light/connected-folder-kind-pair.png) |

### Text scale 1.2

| State | Dark before → after | Light before → after |
| --- | ---: | ---: |
| List selection | 2.5% → [35.2%](1.2/dark/list-selection-pair.png) | 2.5% → [35.2%](1.2/light/list-selection-pair.png) |
| Icons selection | 4.3% → [34.6%](1.2/dark/icons-selection-pair.png) | 4.3% → [34.6%](1.2/light/icons-selection-pair.png) |
| File Info | 2.5% → [35.2%](1.2/dark/info-file-pair.png) | 2.5% → [35.2%](1.2/light/info-file-pair.png) |
| Folder Info | 2.4% → [34.2%](1.2/dark/info-folder-pair.png) | 2.4% → [35.1%](1.2/light/info-folder-pair.png) |
| Standard Folder Info | 5.2% → [41.2%](1.2/dark/info-standard-pair.png) | 5.1% → [41.2%](1.2/light/info-standard-pair.png) |
| Search | 4.3% → [33.0%](1.2/dark/search-pair.png) | 4.2% → [33.0%](1.2/light/search-pair.png) |
| Best Matches | — → [25.3%](1.2/dark/best-matches-pair.png) | — → [25.3%](1.2/light/best-matches-pair.png) |
| Trash | 4.5% → [35.8%](1.2/dark/trash-pair.png) | 4.5% → [35.8%](1.2/light/trash-pair.png) |
| Recents | 4.2% → [33.9%](1.2/dark/recents-pair.png) | 4.1% → [33.9%](1.2/light/recents-pair.png) |
| Folder tabs | 0.6% → [40.8%](1.2/dark/folder-tabs-pair.png) | 0.6% → [40.8%](1.2/light/folder-tabs-pair.png) |
| Preview | 0.6% → [36.3%](1.2/dark/preview-pair.png) | 0.6% → [36.3%](1.2/light/preview-pair.png) |
| Nested Connected Folder Kind | — → [35.5%](1.2/dark/connected-folder-kind-pair.png) | — → [35.5%](1.2/light/connected-folder-kind-pair.png) |

### Local run reports

- **Text scale 1.0** — [baseline](../../../../target/visual/run-hecdonjz/report.md), [merged candidate](../../../../target/visual/run-dqaxewuk/report.md).
- **Text scale 1.2** — [baseline](../../../../target/visual/run-wd0v0agl/report.md), [merged candidate](../../../../target/visual/run-69ckgiha/report.md).

## Visual review

All 48 pairs from the merged candidate were visually reviewed. The selected
PDF row sits 1 px higher in Rust and has the same height in both apps,
26 px at Standard Text Size and 31 px at Large Text Size. Search highlights
the matched phrase inside the clipped Match excerpt. The Ask the Worker row
spans the results, and the Trash note sits above the headers. The Info details
card uses the measured 20 px section gap and rounded thumbnail corners.

The Path landmark covers the breadcrumb trail. Its bounds and the Preview
dialog bounds match exactly in the Standard dark Preview capture. Preview
retains the blue file selection and keeps the window available to AT-SPI.
The first line's painted bounds are within 1 px in all four appearances
with the system monospace fallback.

The 2 px gate remains open. Several breadcrumb segments, tab controls and
toolbar controls exceed the tolerance. The Info connection card has different
spacing, and Recents can order two files differently when their displayed times
are equal. The warmed Best Matches capture shows five ranked entries in 0.4.1
and two in Rust. The comparison also counts named elements present on one side.

Portable images mask the account details, Trash locations, and mounted
volume labels. The harness measures the original captures.

The fixed row size was recaptured in all four Icons appearances. Compared
with the Rust images above, both light file grids are pixel-identical. Each
dark grid has one antialiased edge pixel with a one-level RGB difference in
an 891 × 164 px crop spanning the artwork and captions. All artwork pixels
are identical.
[Standard Icons recapture](../../../../target/visual/run-n09s2yt7/report.md) ·
[Large Icons recapture](../../../../target/visual/run-swgiz0ht/report.md)

The clipped renderer in `a907908a` preserves the artwork. The entire
891 × 768 px Icons viewport is pixel-identical in three appearances. Large
dark differs at one caption edge by one RGB level when compared with the
fixed-size recapture. That capture already differed from the original at
the same pixel. The 1.2 reference recapture collapsed the nested Connected
Folder in the sidebar, shifting its drive and Chat rows by 33–34 px.

| Text scale | Dark | Light |
| --- | --- | --- |
| 1.0 | [32.4%, 44 of 136](icons-scroll/1.0-dark-pair.png) | [32.4%, 44 of 136](icons-scroll/1.0-light-pair.png) |
| 1.2 | [24.8%, 34 of 137](icons-scroll/1.2-dark-pair.png) | [24.8%, 34 of 137](icons-scroll/1.2-light-pair.png) |

[Clipped-renderer Standard report](../../../../target/visual/run-zypcxrny/report.md) ·
[Clipped-renderer Large report](../../../../target/visual/run-cyq4ts9b/report.md)

## Release performance

Three alternating baseline and candidate pairs used a shared 100,000-file
fixture, eight X11 wheel detents per mode, and a 30-second stationary List
sample per build. Each trial used a fresh profile and private display and
buses. The optimized baseline was `18d156ed`. The merged candidate was
`c973f27f`, with system load 5.59 to 7.08 at the wheel trials.

| Workload | Baseline median | Candidate median | Median paired change |
| --- | ---: | ---: | ---: |
| List wheel to first changed pixels | 24.98 ms | 25.65 ms | +0.03 ms |
| Icons wheel to first changed pixels | 24.96 ms | 33.90 ms | +8.92 ms |
| Desktop CPU while stationary | 0.467% | 0.333% | −0.033 pp |
| Engine CPU while stationary | 0.033% | 0.067% | +0.033 pp |

The List median paired change is below the driver's roughly 8 ms polling
interval. The second List pair was 17.08 ms slower. Icons changed by +16.76 ms,
−0.05 ms and +8.92 ms across the three pairs. Both stationary CPU changes
are one tick over 30 seconds. CPU is a percentage of one logical CPU.
[Merged release pairs and binary hashes](performance-integrated.json)

Five focused Icons pairs at load 7.91 to 9.00 reproduced the slowdown on
that build. The baseline and candidate medians were 31.49 ms and 47.65 ms,
with a +14.23 ms median paired change. All five pairs were slower.
[Focused Icons pairs before the fix](performance-icons-recheck.json)

Icons now supplies its known row dimensions to GPUI. Layout and prepaint
skip constructing a sample row, and the visible rows use the original
artwork and captions. Five new interleaved Icons pairs at load 6.56 to 8.66
had medians of 24.95 ms and 25.50 ms and a +0.49 ms median paired change.
Four paired changes were smaller than 1 ms. One pair was 8.06 ms slower.
[Fixed-size Icons pairs](performance-icons-fixed.json)

A second five-pair run with the same binaries measured 25.13 ms and 38.19 ms
and a +13.27 ms median paired change. The fixed-size hint reduced layout work
but did not consistently remove the latency gap. On the same fixture, five
pairs comparing the native artwork with the experimental cached raster were
11.11 ms faster with the raster. The raster experiment also changed artwork
and caption pixels at both text scales.
[Fixed-size repeat](performance-icons-fixed-repeat.json) ·
[Renderer experiment](performance-icons-render-ab.json)

The native renderer batches the five document rules and limits masked quads
to their visible raster area. The existing paint still shades the same
shapes and clips. Five focused release pairs had a +0.06 ms median paired
change against an 8 ms pixel polling interval. Load readings were between
5.25 and 7.02. [Clipped-renderer release pairs](performance-icons-native.json)

The confirmation interleaved five pairs on the same 100,000-file fixture,
with eight detents in each mode and 30 seconds of stationary List per
build. It used the same optimized baseline and clipped-renderer binary as
the focused run. All five Icons changes fell between −0.821 ms and +0.820 ms.
Wheel-trial load ranged from 2.25 to 5.63, and stationary CPU is a percentage
of one logical CPU. [Confirmation readings and binary hashes](performance-native-confirm.json)

| Workload | Baseline median | Candidate median | Median paired change |
| --- | ---: | ---: | ---: |
| Icons before the renderer fix | 31.489 ms | 47.653 ms | +14.230 ms |
| Icons with the final renderer | 24.932 ms | 24.965 ms | −0.030 ms |
| List with the final renderer | 25.184 ms | 25.260 ms | +0.076 ms |
| Stationary desktop CPU | 0.300% | 0.300% | 0.000 pp |
| Stationary Engine CPU | 0.033% | 0.033% | −0.033 pp |

The earlier `99b237ce` run at load 2.51 to 4.92 had median paired changes
of +0.72 ms for List and +0.09 ms for Icons. The first List pair was
16.56 ms slower. Desktop idle increased by one tick and Engine idle stayed
unchanged. [Pre-merge release pairs](performance-final.json)

At `ac002ffb`, the median paired changes were −0.10 ms for List and −0.58 ms
for Icons at load 4.24 to 6.37. Desktop idle increased by one tick and Engine
idle stayed unchanged. [Overlay integration pairs](performance-overlay.json)

The earlier `d2966fe5` candidate had a +16.11 ms paired List change at
wheel-trial load of 8.68 to 25.00. A separate 100-detent profile from that
build measured medians of 43.17 ms and 52.91 ms for the baseline and candidate.
The GPUI draw stack appeared in 526 of 736 baseline CPU samples and 744
of 1,048 candidate samples. The final pairs were run under lighter load.
[Earlier paired samples](performance.json) ·
[Local profile summary](../../../../target/ui-filelist-checks/scroll-profile-summary.log)

```sh
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/design-verified-window/amplefile-desktop target/release/amplefile-desktop \
  "target/ui-filelist-native-confirm-$(date +%s)" --pairs 5 --seconds 30 --mode list --mode icons
```

## Verification

The full window sweep used the optimized `d2966fe5` build. The later
captures and AT-SPI sweep used `99b237ce`, after merging the overlays
and `codex/rust-rebuild` at `0562a0f2`. The pairs in this README were
captured at `c973f27f`, with the typed backend and Preview font fix. GUI
journeys pointed `AMPLEFILE_JOURNEY_BUILD` at `target/release` and
`AMPLEFILE_JOURNEY_RELEASE_DESKTOP` at the extracted 0.4.1 executable.
They used private display sessions and disposable profiles.

```sh
export GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local
export AMPLEFILE_ATSPI_STARTUP_ATTEMPTS=3
export AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/release/profile_journey"
export AMPLEFILE_JOURNEY_BUILD="$PWD/target/release"

cargo fmt --all
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 3
python3 scripts/check-ui-geometry.py
/usr/bin/python3 -B benchmarks/native/visual/test_compare.py
git diff --check

benchmarks/native/accessibility/run-parity.sh "$PWD/target/release/amplefile-desktop" all
benchmarks/native/run-all-journeys.sh 'window-*'
benchmarks/native/run-all-journeys.sh accessibility-smoke
benchmarks/native/accessibility/run-parity.sh "$PWD/target/release/amplefile-desktop" request-work
for journey in window-file-window window-file-navigation window-transfer-jobs window-folder-actions; do
  benchmarks/native/run-all-journeys.sh "$journey"
done

AMPLEFILE_JOURNEY_TIMEOUT_SECONDS=3600 bash target/ui-filelist-cargo.sh \
  cargo test --workspace --locked --offline -j 4 --no-fail-fast
AMPLEFILE_JOURNEY_TIMEOUT_SECONDS=3600 bash target/ui-filelist-cargo.sh \
  cargo test --locked --offline -j 4 -p amplefile-desktop --no-fail-fast
```

The local Cargo wrapper uses a disposable home, private D-Bus session and a
real temporary path on disk. It preserves the offline toolchain and reader
model caches and runs tests with one Rust test thread.

All 27 AT-SPI walks passed across the sweep and the Request Work retry.
The retry finds the running Chat’s action beside its row button in the Chats
panel. The listing walk verified the table header and rows under the same
table and checked the displayed cells, selection and caption clipping.
[AT-SPI sweep](../../../../target/ui-filelist-checks/merged-accessibility-all.log) ·
[Request Work retry](../../../../target/ui-filelist-checks/merged-accessibility-request-work.log)

The final sweep also passed all 27 walks. The first five passed before the
runner exited during Settings Controls. The remaining 22 passed when resumed
in fresh sessions. The dialogs walk verified that Preview leaves the file row
and Path landmark accessible while the dialog is open.
[Final AT-SPI start](../../../../target/ui-filelist-checks/final-accessibility-all.log) ·
[Resumed AT-SPI walks](../../../../target/ui-filelist-checks/final-accessibility-resume.log)

After the typed backend merge, the Window, Dialogs, Listing Details and
Folder Tabs walks passed again.
[Window](../../../../target/ui-filelist-checks/integrated-accessibility-window.log) ·
[Dialogs](../../../../target/ui-filelist-checks/integrated-accessibility-dialogs.log) ·
[Listing Details](../../../../target/ui-filelist-checks/integrated-accessibility-listing-details.log) ·
[Folder Tabs](../../../../target/ui-filelist-checks/integrated-accessibility-folder-tabs.log)

All 46 window journeys passed across the sweep and four focused retries.
File Window exercised the relocated tab menu. File Navigation used the
listing’s Try Again control when Info offered a control with the same name.
Transfer Jobs measured opacity using the accessible row bounds. Folder
Actions verified the warning and the folder’s preserved contents after
confirming in the named dialog. The separate accessibility smoke journey passed.
[Window sweep](../../../../target/ui-filelist-checks/merged-windows-all.log) ·
[File Window](../../../../target/ui-filelist-checks/merged-window-file-window-retry.log) ·
[File Navigation](../../../../target/ui-filelist-checks/merged-window-file-navigation-table-retry.log) ·
[Transfer Jobs](../../../../target/ui-filelist-checks/merged-window-transfer-jobs-final.log) ·
[Folder Actions](../../../../target/ui-filelist-checks/merged-window-folder-actions-final.log) ·
[Accessibility smoke](../../../../target/ui-filelist-checks/merged-accessibility-smoke.log)

After the typed backend merge, the scoped window reruns passed. File
Navigation found the grouping command by its accessible name and checked the
result count and selected count in the active file window.
[Merged Window Smoke](../../../../target/ui-filelist-checks/integrated-window-smoke.log) ·
[Final File Navigation retry](../../../../target/ui-filelist-checks/navigation-final-window-file-navigation.log) ·
[Merged File Window](../../../../target/ui-filelist-checks/integrated-window-file-window.log) ·
[Merged Background Menu](../../../../target/ui-filelist-checks/integrated-window-background-menu.log) ·
[Merged Folder Actions](../../../../target/ui-filelist-checks/integrated-window-folder-actions.log) ·
[Merged Pointer Feedback](../../../../target/ui-filelist-checks/integrated-window-pointer-feedback.log)

The workspace run completed all targets and reported two desktop failures.
The appearance check found literal artwork colors outside a palette. The
geometry check treated each tab’s occupied width as its maximum width.
The fix keeps the same colors in one shared palette and checks the maximum
across the measured tabs. The rest of the workspace run passed, including the
200,000-entry archive round trip and 34 Engine harness-protocol scenarios.
The complete desktop rerun passed 141 tests with one ignored, including
both corrected checks. The next full workspace run passed 607 tests and
34 Engine harness-protocol scenarios, with 21 tests ignored and no failures.
Formatting, the all-target workspace check, the geometry lint and all six
visual comparison unit tests passed.
[Initial workspace log](../../../../target/ui-filelist-checks/merged-workspace-tests.log) ·
[Desktop rerun](../../../../target/ui-filelist-checks/merged-desktop-tests.log) ·
[Passing workspace log](../../../../target/ui-filelist-checks/final-clean-workspace-tests.log)

The workspace run after the Path, Preview and Search changes passed 611
tests and all 34 Engine harness-protocol scenarios, with 21 tests ignored.
It included the 200,000-entry archive round trip and the Unicode Search
highlight test. The lane then integrated the typed backend and shared AT-SPI
test roles from `aa1a9a04` in `8e184e20`.
[Workspace run before the typed backend merge](../../../../target/ui-filelist-checks/final-workspace-tests.log)

The merged workspace passed 612 tests and all 34 Engine harness-protocol
scenarios, with 21 tests ignored and no failures. Formatting, the all-target
workspace check, geometry lint and six visual comparison unit tests passed.
[Merged workspace run](../../../../target/ui-filelist-checks/integrated-workspace-tests.log)

The clipped renderer passed the complete workspace suite with 612 passing
tests, all 34 Engine harness-protocol scenarios and 21 ignored tests.
With `CARGO_PROFILE_TEST_DEBUG` unset, the harness-protocol binary was
95,311,744 bytes. The Listing Details walk and the File Window and Pointer
Feedback journeys passed again.
[Exit statuses](../../../../target/ui-filelist-checks/native-final-status) ·
[Workspace log](../../../../target/ui-filelist-checks/native-final-workspace-tests.log) ·
[Listing Details](../../../../target/ui-filelist-checks/native-final-listing-details.log) ·
[File Window](../../../../target/ui-filelist-checks/native-final-window-file-window.log) ·
[Pointer Feedback](../../../../target/ui-filelist-checks/native-final-pointer-feedback.log)

The standalone vendored GPUI test command stopped during offline resolution
because its pinned `backtrace` dependency was absent from the cache. The
workspace and release window checks exercised the patched GPUI build.
[Standalone GPUI log](../../../../target/ui-filelist-checks/native-final-gpui-standalone.log)

```sh
cargo fmt --all
python3 -I scripts/check-ui-geometry.py
python3 -I scripts/check-gpui-vendor.py
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --locked --offline -j 2 --all-targets --workspace -- -D warnings
env -u CARGO_PROFILE_TEST_DEBUG AMPLEFILE_JOURNEY_TIMEOUT_SECONDS=3600 \
  bash target/ui-filelist-cargo.sh cargo test --workspace --locked --offline -j 4 --no-fail-fast
env -u CARGO_PROFILE_TEST_DEBUG bash target/ui-filelist-cargo.sh \
  cargo test --manifest-path vendor/gpui/Cargo.toml \
  --target-dir target/ui-filelist-gpui-standalone --locked --offline -j 2 --no-fail-fast
```
