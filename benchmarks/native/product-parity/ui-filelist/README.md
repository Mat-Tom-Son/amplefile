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
    --state search --state trash --state recents \
    --state folder-tabs --state preview --state connected-folder-kind \
    --evidence-dir "benchmarks/native/product-parity/ui-filelist/$scale"

  benchmarks/native/visual/run.sh --text-scale "$scale" \
    --state search --state best-matches --state trash \
    --evidence-dir "benchmarks/native/product-parity/ui-filelist/$scale"

  benchmarks/native/visual/run.sh --text-scale "$scale" \
    --state best-matches \
    --evidence-dir "benchmarks/native/product-parity/ui-filelist/$scale"
done
```

## Before and after

10 states have before and after captures. Best Matches and nested Connected Folder
Kind have dedicated candidate captures. Each link opens the paired screenshot,
with Linux 0.4.1 on the left.

| Text scale | Theme | Before | After | Outside tolerance or only in one app after |
| --- | --- | ---: | ---: | ---: |
| 1.0 | dark | 123 / 1554 (7.92%) | 445 / 1537 (28.95%) | 1092 |
| 1.0 | light | 123 / 1554 (7.92%) | 375 / 1547 (24.24%) | 1172 |
| 1.2 | dark | 44 / 1547 (2.84%) | 452 / 1537 (29.41%) | 1085 |
| 1.2 | light | 44 / 1554 (2.83%) | 434 / 1532 (28.33%) | 1098 |

### Text scale 1.0

| State | Dark before → after | Light before → after |
| --- | ---: | ---: |
| List selection | 7.4% → [33.5%](1.0/dark/list-selection-pair.png) | 7.4% → [27.9%](1.0/light/list-selection-pair.png) |
| Icons selection | 11.5% → [32.1%](1.0/dark/icons-selection-pair.png) | 11.5% → [23.9%](1.0/light/icons-selection-pair.png) |
| File Info | 7.4% → [34.5%](1.0/dark/info-file-pair.png) | 7.4% → [27.9%](1.0/light/info-file-pair.png) |
| Folder Info | 7.3% → [33.5%](1.0/dark/info-folder-pair.png) | 7.3% → [27.9%](1.0/light/info-folder-pair.png) |
| Standard Folder Info | 13.7% → [38.3%](1.0/dark/info-standard-pair.png) | 13.7% → [28.4%](1.0/light/info-standard-pair.png) |
| Search | 11.9% → [19.7%](1.0/dark/search-pair.png) | 11.9% → [19.3%](1.0/light/search-pair.png) |
| Best Matches | — → [25.5%](1.0/dark/best-matches-pair.png) | — → [25.0%](1.0/light/best-matches-pair.png) |
| Trash | 12.5% → [23.4%](1.0/dark/trash-pair.png) | 12.5% → [22.8%](1.0/light/trash-pair.png) |
| Recents | 11.6% → [31.9%](1.0/dark/recents-pair.png) | 11.6% → [20.8%](1.0/light/recents-pair.png) |
| Folder tabs | 1.9% → [39.2%](1.0/dark/folder-tabs-pair.png) | 1.9% → [39.2%](1.0/light/folder-tabs-pair.png) |
| Preview | 0.6% → [2.3%](1.0/dark/preview-pair.png) | 0.6% → [2.3%](1.0/light/preview-pair.png) |
| Nested Connected Folder Kind | — → [32.9%](1.0/dark/connected-folder-kind-pair.png) | — → [32.9%](1.0/light/connected-folder-kind-pair.png) |

### Text scale 1.2

| State | Dark before → after | Light before → after |
| --- | ---: | ---: |
| List selection | 2.5% → [34.0%](1.2/dark/list-selection-pair.png) | 2.5% → [34.0%](1.2/light/list-selection-pair.png) |
| Icons selection | 4.3% → [32.8%](1.2/dark/icons-selection-pair.png) | 4.3% → [32.8%](1.2/light/icons-selection-pair.png) |
| File Info | 2.5% → [35.0%](1.2/dark/info-file-pair.png) | 2.5% → [34.0%](1.2/light/info-file-pair.png) |
| Folder Info | 2.4% → [34.0%](1.2/dark/info-folder-pair.png) | 2.4% → [34.0%](1.2/light/info-folder-pair.png) |
| Standard Folder Info | 5.2% → [39.1%](1.2/dark/info-standard-pair.png) | 5.1% → [39.1%](1.2/light/info-standard-pair.png) |
| Search | 4.3% → [19.7%](1.2/dark/search-pair.png) | 4.2% → [18.5%](1.2/light/search-pair.png) |
| Best Matches | — → [25.0%](1.2/dark/best-matches-pair.png) | — → [24.5%](1.2/light/best-matches-pair.png) |
| Trash | 4.5% → [23.4%](1.2/dark/trash-pair.png) | 4.5% → [23.3%](1.2/light/trash-pair.png) |
| Recents | 4.2% → [31.9%](1.2/dark/recents-pair.png) | 4.1% → [20.8%](1.2/light/recents-pair.png) |
| Folder tabs | 0.6% → [40.5%](1.2/dark/folder-tabs-pair.png) | 0.6% → [40.5%](1.2/light/folder-tabs-pair.png) |
| Preview | 0.6% → [2.3%](1.2/dark/preview-pair.png) | 0.6% → [2.3%](1.2/light/preview-pair.png) |
| Nested Connected Folder Kind | — → [34.1%](1.2/dark/connected-folder-kind-pair.png) | — → [34.1%](1.2/light/connected-folder-kind-pair.png) |

### Local run reports

- **Text scale 1.0** — [baseline](../../../../target/visual/run-hecdonjz/report.md), [candidate](../../../../target/visual/run-e94kg28t/report.md), [light Recents recapture](../../../../target/visual/run-jeh2zzs2/report.md), [final Search and Trash](../../../../target/visual/run-k83byoc8/report.md), [final Best Matches](../../../../target/visual/run-eapbrsfa/report.md).
- **Text scale 1.2** — [baseline](../../../../target/visual/run-wd0v0agl/report.md), [candidate](../../../../target/visual/run-bhkl306z/report.md), [light Recents recapture](../../../../target/visual/run-h6m8wldn/report.md), [final Search and Trash](../../../../target/visual/run-k275s4lf/report.md), [final Best Matches](../../../../target/visual/run-m_g9uc58/report.md).

## Visual review

All 48 pairs were visually reviewed. At Standard Text Size the selected PDF
row sits 1 px higher in Rust, with the same height as 0.4.1. At Large Text
Size it sits 1 px higher and is 1 px shorter. The Search excerpt now clips
inside Match, the Ask the Worker row spans the results, and the Trash note
stays above its column headers.

The 2 px gate remains open. Remaining differences include the Path and
toolbar accessibility bounds, Info thumbnail corners and card spacing,
Preview text and accessibility tree, Recents ordering for equal displayed
times, and the Best Matches ready note and excerpt highlighting. The
release’s light Clear Search follow-up timed out in the focused runs after
the Search images were captured.

Portable images mask the account details, Trash locations, and mounted
volume labels. The harness measures the original captures.

## Release performance

Three alternating baseline and candidate pairs used a shared 100,000-file
fixture, eight X11 wheel detents per mode, and a 30-second stationary List
sample per build. Each trial used a fresh profile and private display and
buses. The optimized baseline was `18d156ed` and the candidate was
`d2966fe5`. Load at the wheel trials ranged from 8.68 to 25.00.

| Workload | Baseline median | Candidate median | Median paired change |
| --- | ---: | ---: | ---: |
| List wheel to first changed pixels | 30.37 ms | 49.00 ms | +16.11 ms |
| Icons wheel to first changed pixels | 33.46 ms | 47.66 ms | +0.66 ms |
| Desktop CPU while stationary | 0.70% | 0.70% | −0.10 pp |
| Engine CPU while stationary | 0.033% | 0.033% | 0.00 pp |

Two List pairs were slower by 16.11 ms and 22.17 ms. The first pair was
faster by 51.57 ms during the highest load. The List performance gate remains
open. The median paired Icons change is below the driver's roughly 8 ms
polling interval. CPU is a percentage of one logical CPU.
[All paired samples and binary hashes](performance.json)

```sh
LP_NUM_THREADS=4 /usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/design-verified-window/amplefile-desktop target/release/amplefile-desktop \
  target/ui-filelist-perf --pairs 3 --seconds 30 --mode list --mode icons
```
