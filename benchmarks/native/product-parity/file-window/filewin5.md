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
| 117 | `8d0f87c9`. The listing walk paints the cached thumbnail after Quit, and the desktop suite checks eviction. |

## Remaining

- **013 blocked on physical verification.** The Engine already admits a whole-disk eject and refuses when an affected Worker is busy. The disposable drive walk verifies the refusal, the effect and navigation. The platform tests and the former pass cover the sibling partition plan. The acceptance check needs a physical two-partition USB device.
- **083 partial.** Full Screen was checked in both directions in filewin4. Whole-window Zoom still needs a GPUI content scaling mechanism for pixel-sized layout, text and hit testing together.
- **109 blocked on the Trash result.** The platform scanner discards failures opening non-home Trash roots. The listing sent to the desktop has no per-volume coverage field. Preserve readable items, add unavailable-volume details to that result, and show the released notice with Try Again.
- **114 blocked on PDF rendering.** The release embeds Chromium's PDF viewer. The preview still uses Poppler commands and page image controls. The smallest independent route is a sandboxed rendering process supporting on-demand pages, plus a virtualized scrolling Preview. The existing indexing reader cannot yet serve that Preview contract.

## Final checks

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
