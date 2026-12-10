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

The baseline is the frozen Rust Development binary from `d59fbe5e`. The initial migration captures use the desktop built from `4befde79`. Each score shows the number of named elements within tolerance over the number paired or found on only one side. A dash marks an unavailable capture.

| State | Text Size | Dark before | Dark after | Light before | Light after |
| --- | ---: | ---: | ---: | ---: | ---: |
| context-menu | 1.0 | 8.4% (18/214) | — | 13.6% (29/213) | 13.8% (30/218) |
| context-menu | 1.2 | 13.1% (28/213) | 18.6% (40/215) | 7.9% (17/214) | 18.6% (40/215) |
| action-menu | 1.0 | 21.0% (33/157) | — | 21.7% (34/157) | 17.5% (28/160) |
| action-menu | 1.2 | 21.0% (33/157) | 23.4% (37/158) | 22.3% (35/157) | 22.2% (35/158) |
| first-launch | 1.0 | 0.8% (1/118) | 3.4% (4/118) | 0.8% (1/118) | 3.4% (4/118) |
| first-launch | 1.2 | 0.8% (1/118) | 3.4% (4/118) | 0.8% (1/118) | 3.4% (4/118) |
| tour | 1.0 | 0.6% (1/168) | 2.4% (4/168) | 0.6% (1/168) | 2.4% (4/170) |
| tour | 1.2 | 0.6% (1/166) | 2.4% (4/168) | 0.6% (1/168) | 2.4% (4/168) |

The strict visual gate failed. It reported 3,228 violations across the Standard migration sweep with supplemental states and 1,150 across the four required Large states. The Standard baseline runs report 771 violations in the initial sweep and 961 in the targeted retry. The Large baseline reports 1,027. Baseline coverage varies by run because some windows did not reach the requested state. The table reports each available pair.

In the Large captures, both context-menu surfaces measure 255 × 272 px at the same pointer position. Their ten 245 × 24 px rows have matching bounds. The Action menus measure 244 × 93 px with three 234 × 24 px rows. The Action trigger is 44 px farther right in Rust in the toolbar without Browser, and the menu follows its trigger. At Standard Text Size, Action measures 228 × 93 px. The Large welcome and returning tour cards measure 356 × 226 px. Their buttons differ by at most 1 px in size. The full-window gate also counts file-table columns and the accessibility nodes behind the modal.

## Screenshot pairs

Each link opens a pair with 0.4.1 on the left and Rust on the right. The label is the exact RGB pixel agreement reported by the harness.

| State | Text Size | Dark | Light |
| --- | ---: | --- | --- |
| context-menu | 1.0 | — | [77.3%](evidence/standard/light/context-menu-pair.png) |
| context-menu | 1.2 | [66.7%](evidence/large/dark/context-menu-pair.png) | [74.8%](evidence/large/light/context-menu-pair.png) |
| action-menu | 1.0 | — | [86.5%](evidence/standard/light/action-menu-pair.png) |
| action-menu | 1.2 | [72.1%](evidence/large/dark/action-menu-pair.png) | [85.2%](evidence/large/light/action-menu-pair.png) |
| first-launch | 1.0 | [23.7%](evidence/standard/dark/first-launch-pair.png) | [48.2%](evidence/standard/light/first-launch-pair.png) |
| first-launch | 1.2 | [22.8%](evidence/large/dark/first-launch-pair.png) | [47.0%](evidence/large/light/first-launch-pair.png) |
| tour | 1.0 | [23.4%](evidence/standard/dark/tour-pair.png) | [45.2%](evidence/standard/light/tour-pair.png) |
| tour | 1.2 | [23.0%](evidence/large/dark/tour-pair.png) | [44.5%](evidence/large/light/tour-pair.png) |
| chat-menu | 1.0 | [74.4%](evidence/standard/dark/chat-menu-pair.png) | [85.2%](evidence/standard/light/chat-menu-pair.png) |
| context-control | 1.0 | [75.4%](evidence/standard/dark/context-control-pair.png) | [88.3%](evidence/standard/light/context-control-pair.png) |
| drive-menu | 1.0 | [72.7%](evidence/standard/dark/drive-menu-pair.png) | [84.9%](evidence/standard/light/drive-menu-pair.png) |
| folder-menu | 1.0 | [74.0%](evidence/standard/dark/folder-menu-pair.png) | [84.9%](evidence/standard/light/folder-menu-pair.png) |
| model-picker | 1.0 | [67.0%](evidence/standard/dark/model-picker-pair.png) | — |
| notice | 1.0 | [71.3%](evidence/standard/dark/notice-pair.png) | [81.2%](evidence/standard/light/notice-pair.png) |
| path-completions | 1.0 | — | [84.8%](evidence/standard/light/path-completions-pair.png) |
| tooltip | 1.0 | [74.8%](evidence/standard/dark/tooltip-pair.png) | [89.2%](evidence/standard/light/tooltip-pair.png) |
| tour-intro | 1.0 | [23.3%](evidence/standard/dark/tour-intro-pair.png) | [45.1%](evidence/standard/light/tour-intro-pair.png) |
| tour-model | 1.0 | — | [60.4%](evidence/standard/light/tour-model-pair.png) |
