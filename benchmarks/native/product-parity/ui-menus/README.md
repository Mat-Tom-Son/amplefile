# Menus, popovers, notices and tour

The comparison target is the public Linux 0.4.1 release. Every screenshot pair places 0.4.1 on the left and Rust on the right. The visual driver uses a private profile, Xvfb and D-Bus session at 1440 × 900 and 96 DPI. Standard Text Size is 1.0 and Large is 1.2.

## Reference measurements

The [0.4.1 geometry fixture](../design-system/linux-0.4.1-geometry.json) records Action and item menus, the welcome and Connect Any Folder cards, the AI Agent Apps tour step, model and Context popovers, Go to Folder, the Info hover note, and the Path copied notice in both themes at both text sizes. The renderer supplies computed CSS and bounds. The Action pointer tooltip is drawn by Chromium outside the renderer. The `tooltip` visual state supplies its measured border, fill and offset from the pointer.

| Component | 0.4.1 renderer |
| --- | --- |
| MenuSurface and MenuRow | `.fm-menu`, `.fm-menu-i`, `.fm-menu-sep`, `.fm-menu-check` |
| TourCard and TourPlacement | `.fm-tour-card`, `.fm-tour-content`, `.fm-tour-ring`, `.fm-tour-dots` |
| PopoverSurface | `.composer-command-menu`, `.composer-model-menu`, `.composer-context-menu` |
| ModelCatalog | `.model-catalog-trigger`, `.model-catalog-popover`, `.model-catalog-list` |
| CompletionList | `.fm-goto-list`, `.fm-goto-row`, `.fm-goto-name`, `.fm-goto-path` |
| NoticeCard | `.toast-stack`, `.toast`, `.toast-icon`, `.toast-dismiss` |
| Tooltip | Chromium's native `title` widget. `.info-tip-note` is the renderer's Info hover note. |

The visual driver compares full-window AT-SPI bounds and exact RGB equality using the unchanged [tolerances](../../visual/tolerances.json). It pairs named elements by role and label and counts one-sided controls. The resulting score includes the file table, Sidebar and toolbar behind the overlay. Paired portable captures mask account paths and removable-drive labels.

## Decisions carried forward

- The in-app Browser remains deferred. Its tour step is absent in Rust, so the progress indicator has one fewer dot.
- Archive remains a Chat action under the owner's 2026-12-08 decision. The menu and Chats filter expose the existing Archive behavior.

## Inputs

The installed AmpleFile is 0.5.0. The official 0.4.1 RPM and the Fedora tools were extracted under `target/ui-menus-tools`. The tests used the 64-bit binaries. No package was installed.

| Artifact | License | SHA-256 |
| --- | --- | --- |
| [AmpleFile 0.4.1-1 RPM](https://github.com/Mat-Tom-Son/amplefile/releases/tag/linux-0.4.1) | MIT, with bundled third-party notices | `8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c` |
| [Fedora 44 Openbox 3.6.1-30 x86_64](https://packages.fedoraproject.org/pkgs/openbox/openbox/) | GPL-2.0-or-later | `a929bae04b9aae5ee262f64329c12afda9a7629cddcb868d483b82d7907f72f8` |
| [Fedora 44 Openbox libs 3.6.1-30 x86_64](https://packages.fedoraproject.org/pkgs/openbox/openbox-libs/) | GPL-2.0-or-later | `4036e57e71b2e5ea2424f4c26d6ae3e5809d46a50f18050f945727680e768e32` |
| [Fedora 44 Openbox libs 3.6.1-30 i686](https://packages.fedoraproject.org/pkgs/openbox/openbox-libs/) | GPL-2.0-or-later | `f5db9fff9e4aca8660993ea73c5e0b1e70adba5170c8be790473dfe5a2ad2cdc` |
| [Fedora 44 xdotool 3.20211022.1-10 x86_64](https://packages.fedoraproject.org/pkgs/xdotool/xdotool/) | LicenseRef-Callaway-BSD | `3929732cd97c4ee487fba43b8b9b1a3d0a7c5a7d873db5d6eedfc60b6811fe07` |
| [Fedora 44 libxdo 3.20211022.1-10 x86_64](https://packages.fedoraproject.org/pkgs/xdotool/libxdo/) | LicenseRef-Callaway-BSD | `9b29cf648aee5ec31350fb416d1df37d2af55ef63bf77a72097befaa542ca324` |
| [Fedora 44 imlib2 1.12.5-2 x86_64](https://packages.fedoraproject.org/pkgs/imlib2/imlib2/) | Imlib2 | `a014abd7682ffa7d49d047b10537eff151ce1bb82db00662259845c84fecb42a` |
| [Fedora 44 startup-notification 0.12-33 x86_64](https://packages.fedoraproject.org/pkgs/startup-notification/startup-notification/) | LGPL-2.0-or-later AND MIT | `6d099369affd42841472df5280d3e63027f85e2ef7b58a6a20cc222461ab960b` |
| [Fedora 44 Tesseract 5.5.4-1 x86_64](https://kojipkgs.fedoraproject.org/packages/tesseract/5.5.4/1.fc44/x86_64/tesseract-5.5.4-1.fc44.x86_64.rpm) | Apache-2.0 | `1bbeea706e3b8b7109c8005a2706f5ed68cdc3bc989fefa2faa8f8daf9d81982` |
| [Fedora 44 Tesseract English data 4.1.0-12](https://kojipkgs.fedoraproject.org/packages/tesseract-tessdata/4.1.0/12.fc44/noarch/tesseract-langpack-eng-4.1.0-12.fc44.noarch.rpm) | Apache-2.0 | `62ae59fc6f9e048b0dcca0b5726c240d55741f15cef5cb045da8387f08fde356` |

## Reproduction

Keep the 0.4.1 binary with its extracted `resources/` and `bin/` directories. Point `VISUAL_OPENBOX` and `VISUAL_XDOTOOL` at the private tools. The visual harness cleans up the app, Engine, window manager, display and buses for each session.

```sh
cargo build --locked --offline -j 4 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
export VISUAL_RELEASE="$PWD/target/ui-menus-tools/reference/opt/AmpleFile/amplefile-desktop"
export VISUAL_OPENBOX="$PWD/target/ui-menus-tools/openbox"
export VISUAL_XDOTOOL="$PWD/target/ui-menus-tools/xdotool"
export GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local
for size in standard large; do
  benchmarks/native/visual/run.sh --text-size "$size" \
    --state context-menu --state action-menu --state first-launch --state tour
done
```

At Standard Text Size, add `--state folder-menu --state drive-menu --state chat-menu --state path-completions --state message-suggestions --state model-picker --state agent-model-picker --state context-control --state tooltip --state notice --state tour-intro --state tour-model` for the other overlay surfaces.

The renderer measurement uses the same extracted binary.

```sh
/usr/bin/python3 benchmarks/native/journey-process.py \
  benchmarks/native/product-parity/design-system/capture-reference.sh \
  "$VISUAL_RELEASE" target/ui-menus-measured-final
```

## Full-window scores

The baseline is the frozen Rust Development binary from `d59fbe5e`. Standard migration captures use the desktop built from `9d0f057e` and earlier captures from `4befde79` for folder, drive, Chat, Context and notices. The Large refresh also uses `9d0f057e`. The tooltip and dark Worker model pairs use the merged desktop with the cursor-offset fix in `ee8f7c1f`. Each score shows the number of named elements within tolerance over the number paired or found on only one side. A dash marks an unavailable capture.

| State | Text Size | Dark before | Dark after | Light before | Light after |
| --- | ---: | ---: | ---: | ---: | ---: |
| context-menu | 1.0 | 8.4% (18/214) | 13.9% (30/216) | 13.6% (29/213) | 19.1% (41/215) |
| context-menu | 1.2 | 13.1% (28/213) | 13.4% (29/216) | 7.9% (17/214) | 18.6% (40/215) |
| action-menu | 1.0 | 21.0% (33/157) | 22.2% (35/158) | 21.7% (34/157) | 23.4% (37/158) |
| action-menu | 1.2 | 21.0% (33/157) | 16.0% (26/162) | 22.3% (35/157) | 22.2% (35/158) |
| first-launch | 1.0 | 0.8% (1/118) | 3.4% (4/118) | 0.8% (1/118) | 3.4% (4/118) |
| first-launch | 1.2 | 0.8% (1/118) | 3.4% (4/118) | 0.8% (1/118) | 3.4% (4/118) |
| tour | 1.0 | 0.6% (1/168) | 2.4% (4/168) | 0.6% (1/168) | 2.4% (4/168) |
| tour | 1.2 | 0.6% (1/166) | 2.4% (4/168) | 0.6% (1/168) | 2.4% (4/168) |

The strict gate failed at both sizes. These totals sum the named violations for the same eight required theme and state pairs at each text size. Some baseline pairs came from targeted retries.

| Text Size | Before within tolerance | After within tolerance | Before violations | After violations |
| --- | ---: | ---: | ---: | ---: |
| 1.0 | 9.0% (118/1,313) | 12.1% (159/1,319) | 1,195 | 1,160 |
| 1.2 | 8.9% (117/1,311) | 11.0% (146/1,323) | 1,194 | 1,177 |

The Standard refresh that included supplemental states reported 2,614 violations. The matched required states use runs `run-f55mhc0y` and `run-_adnfczn` for the Standard baseline, `run-w9w5ljd0` and `run-_6zvfpme` for the Large baseline, `run-xoorn7zg` for Standard after and `run-rjmrs0cl` for Large after. The preceding Large run `run-c644n2vt` reported 1,150 violations. Raw reports and screenshots live under `target/visual`.

In the Large captures, both context-menu surfaces measure 255 × 272 px at the same pointer position. Their ten 245 × 24 px rows have matching bounds. The Action menus measure 244 × 93 px with three 234 × 24 px rows. The Action trigger is 44 px farther right in Rust in the toolbar without Browser, and the menu follows its trigger. At Standard Text Size, Action measures 228 × 93 px. The Large welcome and returning tour cards measure 356 × 226 px. Their buttons differ by at most 1 px in size. The full-window gate also counts file-table columns and the accessibility nodes behind the modal.

In the supplemental AI Agent Apps capture, the 0.4.1 card is 431 × 404 px and the Rust card is 430 × 392 px. The cards follow model controls in different Connected Folders after the preceding tour step. The Agent's own model picker also inherits position differences from the Agent window. The warm Folder Suggestions check timed out waiting for Weekly Tidy-Up in the refresh.

The merged dark tooltip capture in `run-c08kc_3i` measures a 10 × 15 px offset from the pointer in both builds, with 55 × 26 px bounds in 0.4.1 and 54 × 26 px in Rust. The light Worker model pair in `run-e1h4xn8_` uses AT-SPI activation of the visible model control.

## Screenshot pairs

Each link opens a pair with 0.4.1 on the left and Rust on the right. The label is the exact RGB pixel agreement reported by the harness.

| State | Text Size | Dark | Light |
| --- | ---: | --- | --- |
| context-menu | 1.0 | [68.9%](evidence/standard/dark/context-menu-pair.png) | [77.6%](evidence/standard/light/context-menu-pair.png) |
| context-menu | 1.2 | [66.7%](evidence/large/dark/context-menu-pair.png) | [74.8%](evidence/large/light/context-menu-pair.png) |
| action-menu | 1.0 | [73.4%](evidence/standard/dark/action-menu-pair.png) | [86.8%](evidence/standard/light/action-menu-pair.png) |
| action-menu | 1.2 | [72.1%](evidence/large/dark/action-menu-pair.png) | [85.2%](evidence/large/light/action-menu-pair.png) |
| first-launch | 1.0 | [23.7%](evidence/standard/dark/first-launch-pair.png) | [48.2%](evidence/standard/light/first-launch-pair.png) |
| first-launch | 1.2 | [22.8%](evidence/large/dark/first-launch-pair.png) | [47.1%](evidence/large/light/first-launch-pair.png) |
| tour | 1.0 | [23.4%](evidence/standard/dark/tour-pair.png) | [45.3%](evidence/standard/light/tour-pair.png) |
| tour | 1.2 | [23.0%](evidence/large/dark/tour-pair.png) | [44.5%](evidence/large/light/tour-pair.png) |
| agent-model-picker | 1.0 | [53.8%](evidence/standard/dark/agent-model-picker-pair.png) | [70.2%](evidence/standard/light/agent-model-picker-pair.png) |
| chat-menu | 1.0 | [74.4%](evidence/standard/dark/chat-menu-pair.png) | [85.2%](evidence/standard/light/chat-menu-pair.png) |
| context-control | 1.0 | [75.4%](evidence/standard/dark/context-control-pair.png) | [88.3%](evidence/standard/light/context-control-pair.png) |
| drive-menu | 1.0 | [72.7%](evidence/standard/dark/drive-menu-pair.png) | [84.9%](evidence/standard/light/drive-menu-pair.png) |
| folder-menu | 1.0 | [74.0%](evidence/standard/dark/folder-menu-pair.png) | [84.9%](evidence/standard/light/folder-menu-pair.png) |
| message-suggestions | 1.0 | [75.1%](evidence/standard/dark/message-suggestions-pair.png) | [90.5%](evidence/standard/light/message-suggestions-pair.png) |
| model-picker | 1.0 | [67.0%](evidence/standard/dark/model-picker-pair.png) | [81.7%](evidence/standard/light/model-picker-pair.png) |
| notice | 1.0 | [71.3%](evidence/standard/dark/notice-pair.png) | [81.2%](evidence/standard/light/notice-pair.png) |
| path-completions | 1.0 | [72.2%](evidence/standard/dark/path-completions-pair.png) | [84.9%](evidence/standard/light/path-completions-pair.png) |
| tooltip | 1.0 | [75.2%](evidence/standard/dark/tooltip-pair.png) | [90.5%](evidence/standard/light/tooltip-pair.png) |
| tour-intro | 1.0 | [23.3%](evidence/standard/dark/tour-intro-pair.png) | [45.1%](evidence/standard/light/tour-intro-pair.png) |
| tour-model | 1.0 | [15.2%](evidence/standard/dark/tour-model-pair.png) | [59.8%](evidence/standard/light/tour-model-pair.png) |

## Behavior qualification

| Surface | Register findings exercised | Lane commits |
| --- | --- | --- |
| Item, Action, folder, drive and Chat menus | `FE-WIN-012`, `FE-WIN-023`, `FE-WIN-024`, `FE-WIN-033`, `FE-SET-120`, `BE-PLAT-092` | `575cf470`, `da17c1cd`, `094917fe`, `65b69f03` |
| Folder Suggestions, Go to Folder and model and Context popovers | `FE-SET-057`, `FE-SET-161`, `FE-PANEL-055`, `FE-PANEL-139`, `FE-PANEL-140` | `575cf470`, `da17c1cd`, `094917fe` |
| Tooltips, notices and toasts | `FE-WIN-061`, `FE-WIN-069`, `FE-PANEL-036`, `FE-PANEL-049` | `575cf470`, `b516da3c`, `9d0f057e`, `ee8f7c1f` |
| Welcome and Tour | `FE-PANEL-133` through `FE-PANEL-139` | `575cf470`, `da17c1cd`, `9d0f057e`, `7d689b38` |

The full AT-SPI sweep reported 16 passes and nine failures. The dialog recheck passed after the watcher assertion started counting table rows. The file-window recheck timed out waiting for Folder Tabs. The unresolved full-sweep cases also include Settings controls, Chats filtering and status order, folder-tab traversal, listing details, new-window placement and request work. The sweep passed drive menus, ordinary notices, notice timeout, notice cards and tour failures. [AT-SPI driver](../../accessibility/parity.py)

The full window sweep reported 27 passes, 18 failures and one blocked case. The tour, dialog motion, panel motion, pointer feedback and Agent popover journeys passed. The blocked Wayland terminal-drop case requires `foot`. The background and Open With journeys were initially using the old file-list roles, then switched to the merged table roles in `65b69f03`. The [file navigation](../../../../crates/amplefile-desktop/examples/window-smoke/file_navigation.rs#L113) and [setup](../../../../crates/amplefile-desktop/examples/window-smoke/setup.rs#L75) journeys still query the old list roles. [Window journey inventory](../../run-all-journeys.sh)

On the merged build, Open With, Background Menu and Tour passed. Window Smoke failed its `Contains` OCR assertion. The background-menu recheck in `target/j.2z0Rmp` drives pointer input through the actual file-row bounds and checks the empty state, clipboard notice and Info through AT-SPI. It also verifies the pasted file bytes and the resulting Connected Folder records.

```sh
python3 scripts/check-ui-geometry.py
/usr/bin/python3 -B benchmarks/native/visual/test_compare.py
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo build --locked --offline -j 4 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
cargo test --workspace --locked --offline -j 4 --no-fail-fast
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop dialogs
benchmarks/native/run-all-journeys.sh 'window-*'
```

The visual comparator tests and geometry lint passed. The lint reports 1,002 existing allowances across 76 files, with allowances removed for the migrated views. Formatting, the all-targets workspace check and the desktop build passed after merging `a0012dfc` as `b7ad534a`.

The complete workspace suite exited zero. It includes 135 passing Desktop tests and one ignored Desktop test, 34 passing Engine protocol scenarios, and the archive round trip with more than 200,000 entries. The run used a short disposable Home, a private D-Bus session and a private bind mount for disk-backed scratch data. A local copy of the journey supervisor allowed 60 minutes after the host paused the lane during compilation. The log is `target/ui-menus-workspace-final-canonical.log`.

## Release performance

The baseline is `a0012dfc` and the candidate contains the overlay changes through `7d689b38`. Both used Cargo's optimized release profile, the same 100,000-file fixture, and lavapipe with two renderer threads. Each List run sampled idle CPU for 30 seconds before the wheel readings. The order alternated across an initial three pairs and a two-pair follow-up with the binary arguments reversed. [Raw readings](release-performance.json)

| Metric | Baseline median | Candidate median | Median paired change |
| --- | ---: | ---: | ---: |
| List wheel to changed pixels | 55.983 ms | 58.233 ms | −0.577 ms |
| Icons wheel to changed pixels | 52.841 ms | 56.212 ms | +7.597 ms |
| Idle desktop CPU | 0.600% | 0.567% | 0.000 pp |
| Idle Engine CPU | 0.033% | 0.033% | 0.000 pp |

List paired changes ranged from −16.967 to +53.954 ms. The two follow-up List pairs improved by 16.967 and 0.577 ms. Icons moved in both directions, from −16.354 to +17.676 ms. Its two follow-up pairs changed by +16.748 and −16.354 ms. The host load was 14.3–19.1 in the first batch and 3.9–5.3 in the second. List and idle CPU showed no sustained increase in these runs. Icons remains inconclusive.

```sh
cargo build --release --locked --offline -j 4 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
LP_NUM_THREADS=2 /usr/bin/python3 -B benchmarks/native/product-parity/motion/qualify.py \
  target/ui-menus-perf-base-bin/amplefile-desktop target/release/amplefile-desktop \
  target/ui-menus-release-perf --mode list --mode icons --seconds 30 --pairs 3
LP_NUM_THREADS=2 /usr/bin/python3 -B benchmarks/native/product-parity/motion/qualify.py \
  target/release/amplefile-desktop target/ui-menus-perf-base-bin/amplefile-desktop \
  target/ui-menus-release-perf-repeat --mode list --mode icons --seconds 30 --pairs 2
```
