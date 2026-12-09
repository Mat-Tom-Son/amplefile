# File window, fifth pass

The open FE-WIN filter returned 29 findings from the merged filewin4 branch. The earlier runs and receipts remain in the [file-window report](README.md). This pass leaves recording the final register disposition to the coordinator.

## Window evidence

The [window probe](../../window/selection-rectangle.py) uses a private X11 display and session bus, real XTest input, AT-SPI selection, and client pixels. It checks click selection, eight isolated wheel detents, rectangle paint, Shift and Ctrl addition, and edge scrolling without another pointer movement. The timeout on the original binary's rectangle trial records the missing interaction. Use a 1440 × 900 Xvfb screen and a 1280 × 800 client for both binaries. `--cap` seeds 250,000 real files and checks the final reachable row and the limit note.

```sh
export TMPDIR="$PWD/target/lane-tmp"
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
export PYTHONDONTWRITEBYTECODE=1
dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24' \
  /usr/bin/python3 benchmarks/native/window/selection-rectangle.py \
  target/debug/amplefile-desktop list --verify
```

Repeat with `icons` and run the frozen baseline without `--verify`. The rectangle updates the selected appearance of visible rows during motion. It resolves paths and refreshes Info on release. The cap bounds the desktop listing and its path index. Initial enumeration and sorting still use the full core directory read.

### 100,000 files

| View | Click to painted selection, baseline → candidate | Wheel to changed filename pixels, baseline → candidate | Candidate rectangle paint |
| --- | ---: | ---: | ---: |
| List, two alternating pairs | 76.3 → 98.2 ms | 65.1 → 98.7 ms | 99.0 ms |
| Icons, one pair | 82.7 → 83.4 ms | 68.6 → 80.0 ms | 93.5 ms |

Medians use one click, eight wheel inputs and one rectangle input per launch.
The candidate's wheel samples were slower in these runs. The shared host
load ranged from 15.0 to 19.1, and the pilot does not establish how much of
the change comes from rendering. [Raw trials, executable hashes and cap check](filewin5-window.json)

### Merge review

Merge `8008bc78` includes both the file-window pass and `codex/rust-rebuild` at `29047475`. The review compared frozen development builds against `54f0baa9`, using a shared ordinary folder with 100,000 empty `.txt` files and a fresh profile for every launch. Each comparison used five interleaved pairs per view, alternated which build ran first, and sampled eight detents per launch after selecting the first file. The probe times the first changed pixels in the filename area and checks that the click selected the expected file.

The first five pairs confirmed the higher wheel medians in the merged build. The 500 Hz gperftools profiles used 100 detents per build and view. List inclusive samples in GPUI draw stacks rose from 972 to 1,294 and Taffy layout samples from 428 to 554. Icons draw samples rose from 1,764 to 2,359 and text layout samples from 231 to 482. The list added a layout container to distinguish name drags from rectangle drags. Icons added layout containers for artwork and captions. On these trials folder view memory ran on navigation, and the `.txt` files skipped the thumbnail cache.

In `06d604d5`, the renderer shares column widths, focus and the date reference across the visible range. The visible cells and their AT-SPI descriptions share the formatted metadata. Plain artwork and icon captions use their existing tile bounds. List detail cells align with the header while leaving blank space outside the name's drag target. The final profile recorded 901 draw and 408 Taffy samples in List, and 1,673 draw and 553 Taffy samples in Icons. Both rectangle probes passed at 100,000 files, including modifier keys and edge scrolling. The first rectangle pixels appeared at 48.2 ms in List and 53.5 ms in Icons in those runs.

| Comparison | View | Base median (P10–P90) | Candidate median (P10–P90) |
| --- | --- | ---: | ---: |
| Merged, before the fix | List | 47.8 ms (41.4–59.6) | 50.3 ms (41.4–67.9) |
| Merged, before the fix | Icons | 51.9 ms (43.2–66.5) | 57.7 ms (49.6–66.1) |
| Final | List | 50.6 ms (41.3–61.7) | 49.6 ms (41.3–59.6) |
| Final | Icons | 57.9 ms (49.9–70.3) | 50.4 ms (41.2–67.3) |

The median paired wheel change in the final run was −4.0 ms in List and −8.5 ms in Icons. The five click samples per build had medians of 59.5 and 57.5 ms in List, and 51.0 and 58.0 ms in Icons. The probe polls pixels at roughly 8 ms intervals. The first batch includes trials around a recovered filesystem stall. Final trial load averages ranged from 3.7 to 6.0. [Raw trials, intermediate revisions and executable hashes](filewin5-review-window.json)

Run the probe described above with `--wheel-only` to repeat a timing launch, or with `--profile path/to/wheel.prof` to profile 100 detents with `libprofiler.so.0`. `AMPLEFILE_WINDOW_FIXTURE` accepts a shared fixture under `target/`.

The released RPM was also opened on a separate private display with a disposable Downloads folder, where a drag from the Date Modified column selected the crossed rows. The tagged source confirms that the PDF viewer is Chromium's built-in viewer and that the tab limit is 64 with the notice verified by `tab-limit`.

## Findings

The numbers below use the `FE-WIN-` prefix.

| IDs | Implementation and evidence |
| --- | --- |
| 009, 010 | The merged disclosure and activity changes passed `nested-folders` and `folder-activity`. |
| 011, 015, 016 | `8069390c`. The isolated drives walk sends a UDisks2 signal without input, checks the mounted volume’s capacity, exercises the busy Worker refusal and verifies that eject returns to the last Connected Folder. |
| 012 | The merged drive menu passed `drive-menu`. |
| 017 | `chat-status-order` starts real protocol turns for Question, New Reply and Working. The earlier folder-activity walk checks the painted unread status. |
| 020 | `ad53ad0e`. The app-updates walk checks the Update row before Settings, version-specific dismissal, a waiting and canceled update, and an actual local fixture upgrade. |
| 027 | `b6c58c83`, `c00fa2ed`. `listing-details` checks the painted selected caption below the two-line slot. |
| 030 | `841e8d75`. List and Icons rectangle input and geometry tests, including the 100,000-file pixel probe. |
| 052 | `4961aecf`. The listing walk checks Link to Folder using an actual symbolic link. |
| 056 | `61a7ba82`. The 250,000-file window reaches Item-200000.txt with the release's limit note. |
| 061 | The merged notice cards passed `notice-cards`, `ordinary-notice`, `notice-timeout` and `trash-show`. |
| 062 | `aee07cc7`. The listing walk sees the measured 3.0 KB in the file row. |
| 063, 064 | `7baa88c3`. The listing walk opens a new folder in Icons. Desktop tests exercise inheritance, explicit choices and eviction from more than 400 view files. |
| 067, 069, 070, 072 | `5ebdd0cb`, `6f9812a8`, `604cd61c`, `c296e0b1`. The folder-tabs and tab-limit walks check drag order, paths, arrow and endpoint keys, and the notice at the cap. |
| 074, 075 | `f48dbfd4`, `1c0d7dad`. The native window walk checks a 28-pixel offset, the plain AmpleFile title and the Connected Folder title. |
| 097, 103 | Merged Search behavior. The desktop suite checks preserved Best Matches, and `search-worker` checks the Worker row, Return and cancellation. |
| 109 | `3551d969`. Trash keeps readable items, names the drives it could not check, and offers Try Again. `trash-coverage` verifies the warning and retry against a private mounted volume. |
| 117 | `8d0f87c9`. The listing walk paints the cached thumbnail after Quit, and the desktop suite checks eviction. |

## Remaining

- **013 blocked on physical verification.** The Engine already admits a whole-disk eject and refuses when an affected Worker is busy. The disposable drive walk verifies the refusal, the effect and navigation. The platform tests and the former pass cover the sibling partition plan. The acceptance check needs a physical two-partition USB device.
- **083 partial.** Full Screen was checked in both directions in filewin4. Whole-window Zoom still needs a GPUI content scaling mechanism for pixel-sized layout, text and hit testing together.
- **114 blocked on PDF rendering.** The release embeds Chromium's PDF viewer. The preview still uses Poppler commands and page image controls. The smallest independent route is a sandboxed rendering process supporting on-demand pages, plus a virtualized scrolling Preview. The existing indexing reader cannot yet serve that Preview contract.

## Original checks

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --locked --offline -j 2 -p amplefile-desktop
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop
```

Formatting, the workspace check and the build passed. The complete desktop
suite passed 97 tests with one intentionally ignored timing test.

All 21 AT-SPI journeys passed across the suite and isolated retries. The
aggregate invocation ended during Search Worker, so the remaining journeys
were run separately. Initial tree arrival required fresh sessions on some
runs.

- Aggregate run through sidebar status order: `drives`, `window`, `dialogs`,
  `chooser`, `chooser-keys`, `settings-controls`, `chats-filter`,
  `app-updates`, `nested-folders`, `folder-activity`, `chat-status-order`.
- Separate runs: `search-worker`, `notice-cards`, `ordinary-notice`,
  `notice-timeout`, `trash-show`, `drive-menu`, `folder-tabs`,
  `tab-limit`, `listing-details`, `new-window-position`.

## Merge review checks

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --locked --offline -j 2 --all-targets -p amplefile-platform -- -D warnings
cargo test --locked --offline -j 2 -p amplefile-desktop -p amplefile-platform
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
scratch=$(mktemp -d /dev/shm/amplefile-atspi.XXXXXX)
AMPLEFILE_ATSPI_SCRATCH="$scratch" TMPDIR="$scratch" \
  benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop
```

The merged workspace check and strict platform Clippy passed. The complete desktop suite passed 97 tests with one intentionally ignored timing test. The platform suite passed 24 unit tests and 7 integration tests. The driver now starts tracking AT-SPI tree arrival afresh after an intentional desktop relaunch. A missing initial tree can still use the original fresh-session retry. A missing control in an exported tree still fails its walk.

For this run, `$scratch` was a disposable directory under `/dev/shm` after Btrfs stalled while writing a Worker fixture. The window walk kept its transfer under `target/` so the progress bar and Stop remained observable.

One aggregate invocation passed all 22 journeys on the final executable, including Search Worker and the new Trash coverage walk. The runner retried six journeys with a missing initial tree, including two retries for Folder Tabs. Search Worker completed on its first launch in that invocation. Formatting checks for the touched Rust files and the desktop, Engine and CLI build passed.
