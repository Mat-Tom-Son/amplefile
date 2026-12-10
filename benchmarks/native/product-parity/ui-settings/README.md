# Settings and dialogs in the shared UI

The comparison uses the tagged Linux 0.4.1 RPM and an AmpleFile Rust Development build at 1440 × 900 and 96 DPI. Each pair shows 0.4.1 on the left and Rust on the right. The visual harness uses synthetic folders, isolated X11 and D-Bus sessions, and private app profiles. Standard and Large Text Size resolve to scales 1.0 and 1.2. The [geometry fixture](../design-system/linux-0.4.1-geometry.json) records direct measurements at both sizes.

## Shared components

| Released classes | Standard geometry | Rust component |
| --- | --- | --- |
| `.settings-window`, `.settings-tabs`, `.settings-tab`, `.settings-page-title` | 880 × 640 pane, 196 px rail, 28 px tabs, 52 px page header, 12 px frame radius | `SettingsPane` |
| `.appearance-settings-row`, `.about-card`, `.limits-rows` | 40 px minimum settings rows, 36 px fact rows, 6 × 14 px insets, 16 px control gap | `SettingsRow` |
| `.settings-list-row`, `.settings-actions` | 9 × 14 px insets, 12 px between text and actions, 8 px action gap, 11 px detail text | `SettingsRow::list_item` |
| `.keyboard-shortcut-row`, `.keyboard-shortcut-keys kbd` | 32 px minimum rows, 20 px keycaps, 5 px keycap corner radius | `ShortcutRow` |
| `.theme-segmented-control`, `.capabilities-type-chips` | 2 px inset, 24 px segments, 6 px segment radius | `SegmentedControl` |
| `.settings-tab-panel select`, `.model-catalog-trigger` | 26 px height, 205 px Appearance selector width, 7 px radius | `Select` |
| `.appearance-settings-save input`, `.text-input-modal .settings-field input`, `.recently-deleted-retention input` | 34 px preset input, 30 px name input, 58 × 32 px retention input | `Field`, `NumberField` |
| `.connect-harness-row`, `.connect-harness-help` | 58 px provider rows, 14 px horizontal insets, 16 px between the hint and provider card | `ProviderChoice` |
| `.connected-folder-appearance-modal`, `.customize-card`, `.connected-folder-icon-grid` | 720 × 780 pane, 38 px minimum icon track with 4 px gutters, six color columns | `CustomizePane` |
| `.text-input-modal`, `.confirm-dialog`, `.connect-ai-dialog`, `.fm-clash` | 420 / 480 / 560 px widths, 12 px radius, 18 / 20 / 20 px insets, 28 px footer buttons with 84 px minimum width | `DialogFrame`, `ButtonSize::Dialog` |
| `.fm-goto`, `.fm-goto-field`, `.fm-goto-list` | 560 px sheet, 72 px top offset, 52 px field, 28 px options, 6 px list inset | `PathSheetFrame`, `FieldKind::Path`, `ListBox` |

The [gallery](../../../../crates/amplefile-desktop/examples/gallery.rs) exposes the pane, row, controls and path sheet with `--settings`. It accepts `--dark` and `--large`.

The release has Command Line Skill controls. The tagged user interface has no Skills & Extensions dialog, and [the product contract](../../../../AGENTS.md#product-rails) excludes a general Skill manager.

## Reproduce

Build the desktop, Engine and CLI together, then point `VISUAL_RELEASE` at
the extracted 0.4.1 RPM executable. Use each state below with `--text-size standard` and `--text-size large`.

```sh
states=()
for pane in appearance ai-providers ai-models computer-control search automations command-line file-manager recently-deleted shortcut-keys about; do
    states+=(--state "settings-$pane")
done
for dialog in rename new-folder new-connected-folder delete go-to-folder copy-conflict move-conflict customize connect-ai recently-deleted-confirmation; do
    states+=(--state "$dialog")
done
benchmarks/native/visual/run.sh --text-size standard "${states[@]}"
benchmarks/native/visual/run.sh --text-size large "${states[@]}"
```

Candidates for the update dialog must have an RPM identity. The fixture
builder uses private Git metadata under `target/` and leaves the source
repository's tags alone. The watcher sees files change in an isolated
install prefix. The capture cancels before restarting.

```sh
benchmarks/native/product-parity/ui-settings/build-update-candidate.sh
VISUAL_RUST="$PWD/target/release/amplefile-desktop" \
    benchmarks/native/visual/run.sh --text-size standard --state settings-file-manager
VISUAL_RUST="$PWD/target/release/amplefile-desktop" \
    benchmarks/native/visual/run.sh --text-size large --state settings-file-manager
/usr/bin/python3 -B benchmarks/native/product-parity/ui-settings/capture-update.py \
    "$(dirname "$VISUAL_RELEASE")" target/release target/ui-update-capture
/usr/bin/python3 -B benchmarks/native/product-parity/ui-settings/capture-update.py \
    "$(dirname "$VISUAL_RELEASE")" target/release target/ui-update-capture-large --text-size large
```

The File Manager comparison uses the candidate's Linux release identity.
Both sides read the same private desktop entry and default folder handler.
The File Manager check reads both raw run directories and verifies the
released copy, three enabled Turn On controls, their bounds and the selected
rail's appearance. [File Manager check results](file-manager-checks.json)

## Paired measurements

The before executable is the design-system baseline at `b1c256aa`. The after captures use the integrated Settings branch. `measurements.json` identifies the individual capture runs, including retries. When a release frame needed a separate run, the pair uses the same released binary, scene, theme and Text Size.

Each score is the fraction of named on-screen AT-SPI rows that pair within the harness tolerance. The gate allows 2 px on position and size and requires equal font size when both sides expose it. The four counts are within tolerance, outside tolerance, 0.4.1 only and Rust only. Images show 0.4.1 on the left and Rust on the right.

The visual gate remains open. Chromium and AccessKit expose several equivalent controls with different roles or names. Chromium's Settings scroll bounds also describe different extents. The Command Line captures use the development identity. Visible differences remain in pane copy, provider and model states, and some dialog spacing and icon treatment.

The Standard Connect Your AI frame and first provider row have identical bounds in both themes. The Large frame is 4 px taller in Rust. The dark Standard update frame and heading match exactly, with both footer buttons within 1 px. The Standard Go to Folder field, list and all three completion rows have identical bounds. The Large completion rows are within 2 px. The committed images mask local paths before publication.

The aggregate scores use scenes with a before and after capture. Both update measurements use the 0.4.1 RPM and private 0.4.2-1 candidate builds with their respective Rust source revisions. [Capture identities](builds.json) · [Measurements](measurements.json)

| Theme | Text Size | Before | After |
| --- | --- | ---: | ---: |
| Dark | 1.0 | 4.6% | 26.7% |
| Light | 1.0 | 5.2% | 26.7% |
| Dark | 1.2 | 11.8% | 26.4% |
| Light | 1.2 | 11.8% | 26.4% |

| Text scale | Theme | Surface | Before | After | Within / Outside / 0.4.1 Only / Rust Only | Pair |
| --- | --- | --- | ---: | ---: | ---: | --- |
| 1.0 | Dark | Appearance | 4.6% | 21.5% | 14 / 1 / 36 / 14 | [Pair](pairs/dark-1.0/settings-appearance-pair.png) |
| 1.0 | Dark | AI Providers | 3.8% | 17.5% | 14 / 3 / 48 / 15 | [Pair](pairs/dark-1.0/settings-ai-providers-pair.png) |
| 1.0 | Dark | AI Models | 5.0% | 23.3% | 14 / 2 / 37 / 7 | [Pair](pairs/dark-1.0/settings-ai-models-pair.png) |
| 1.0 | Dark | Computer Control | 10.7% | 53.6% | 15 / 1 / 9 / 3 | [Pair](pairs/dark-1.0/settings-computer-control-pair.png) |
| 1.0 | Dark | Search | 10.3% | 51.7% | 15 / 1 / 12 / 1 | [Pair](pairs/dark-1.0/settings-search-pair.png) |
| 1.0 | Dark | Automations | 11.5% | 53.8% | 14 / 2 / 9 / 1 | [Pair](pairs/dark-1.0/settings-automations-pair.png) |
| 1.0 | Dark | Command Line | 6.1% | 28.6% | 14 / 3 / 28 / 4 | [Pair](pairs/dark-1.0/settings-command-line-pair.png) |
| 1.0 | Dark | File Manager | 5.5% | 27.3% | 15 / 1 / 26 / 13 | [Pair](pairs/dark-1.0/settings-file-manager-pair.png) |
| 1.0 | Dark | Recently Deleted | 7.1% | 35.7% | 15 / 3 / 19 / 5 | [Pair](pairs/dark-1.0/settings-recently-deleted-pair.png) |
| 1.0 | Dark | Shortcut Keys | 2.7% | 12.4% | 14 / 3 / 72 / 24 | [Pair](pairs/dark-1.0/settings-shortcut-keys-pair.png) |
| 1.0 | Dark | About | 8.1% | 40.5% | 15 / 2 / 16 / 4 | [Pair](pairs/dark-1.0/settings-about-pair.png) |
| 1.0 | Dark | Rename | 9.1% | 63.6% | 7 / 0 / 4 / 0 | [Pair](pairs/dark-1.0/rename-pair.png) |
| 1.0 | Dark | New Folder | 9.1% | 63.6% | 7 / 0 / 4 / 0 | [Pair](pairs/dark-1.0/new-folder-pair.png) |
| 1.0 | Dark | New Connected Folder | 9.1% | 54.5% | 6 / 1 / 4 / 0 | [Pair](pairs/dark-1.0/new-connected-folder-pair.png) |
| 1.0 | Dark | Delete | 11.1% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/dark-1.0/delete-pair.png) |
| 1.0 | Dark | Go to Folder | 6.7% | 26.7% | 4 / 1 / 6 / 4 | [Pair](pairs/dark-1.0/go-to-folder-pair.png) |
| 1.0 | Dark | Move Conflict | 4.8% | 25.0% | 5 / 2 / 13 / 0 | [Pair](pairs/dark-1.0/move-conflict-pair.png) |
| 1.0 | Dark | Copy Conflict | 4.8% | 25.0% | 5 / 2 / 13 / 0 | [Pair](pairs/dark-1.0/copy-conflict-pair.png) |
| 1.0 | Dark | Customize Connected Folder | 0.5% | 5.4% | 5 / 58 / 28 / 2 | [Pair](pairs/dark-1.0/customize-pair.png) |
| 1.0 | Dark | Connect Your AI | 2.5% | 23.5% | 8 / 0 / 23 / 3 | [Pair](pairs/dark-1.0/connect-ai-pair.png) |
| 1.0 | Dark | Delete for Good | 11.1% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/dark-1.0/recently-deleted-confirmation-pair.png) |
| 1.0 | Dark | Restart to Update | 10.0% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/dark-1.0/update-restart-pair.png) |
| 1.0 | Light | Appearance | 4.6% | 21.5% | 14 / 1 / 36 / 14 | [Pair](pairs/light-1.0/settings-appearance-pair.png) |
| 1.0 | Light | AI Providers | 3.8% | 17.5% | 14 / 3 / 48 / 15 | [Pair](pairs/light-1.0/settings-ai-providers-pair.png) |
| 1.0 | Light | AI Models | 5.0% | 23.3% | 14 / 2 / 37 / 7 | [Pair](pairs/light-1.0/settings-ai-models-pair.png) |
| 1.0 | Light | Computer Control | 10.7% | 53.6% | 15 / 1 / 9 / 3 | [Pair](pairs/light-1.0/settings-computer-control-pair.png) |
| 1.0 | Light | Search | 10.3% | 51.7% | 15 / 1 / 12 / 1 | [Pair](pairs/light-1.0/settings-search-pair.png) |
| 1.0 | Light | Automations | 11.5% | 53.8% | 14 / 2 / 9 / 1 | [Pair](pairs/light-1.0/settings-automations-pair.png) |
| 1.0 | Light | Command Line | 6.1% | 28.6% | 14 / 3 / 28 / 4 | [Pair](pairs/light-1.0/settings-command-line-pair.png) |
| 1.0 | Light | File Manager | 5.5% | 27.3% | 15 / 1 / 26 / 13 | [Pair](pairs/light-1.0/settings-file-manager-pair.png) |
| 1.0 | Light | Recently Deleted | 7.1% | 35.7% | 15 / 3 / 19 / 5 | [Pair](pairs/light-1.0/settings-recently-deleted-pair.png) |
| 1.0 | Light | Shortcut Keys | 2.7% | 12.4% | 14 / 3 / 72 / 24 | [Pair](pairs/light-1.0/settings-shortcut-keys-pair.png) |
| 1.0 | Light | About | 8.1% | 40.5% | 15 / 2 / 16 / 4 | [Pair](pairs/light-1.0/settings-about-pair.png) |
| 1.0 | Light | Rename | 9.1% | 63.6% | 7 / 0 / 4 / 0 | [Pair](pairs/light-1.0/rename-pair.png) |
| 1.0 | Light | New Folder | 9.1% | 63.6% | 7 / 0 / 4 / 0 | [Pair](pairs/light-1.0/new-folder-pair.png) |
| 1.0 | Light | New Connected Folder | 9.1% | 54.5% | 6 / 1 / 4 / 0 | [Pair](pairs/light-1.0/new-connected-folder-pair.png) |
| 1.0 | Light | Delete | 11.1% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/light-1.0/delete-pair.png) |
| 1.0 | Light | Go to Folder | 6.7% | 26.7% | 4 / 1 / 6 / 4 | [Pair](pairs/light-1.0/go-to-folder-pair.png) |
| 1.0 | Light | Move Conflict | 4.8% | 25.0% | 5 / 2 / 13 / 0 | [Pair](pairs/light-1.0/move-conflict-pair.png) |
| 1.0 | Light | Copy Conflict | 4.8% | 25.0% | 5 / 2 / 13 / 0 | [Pair](pairs/light-1.0/copy-conflict-pair.png) |
| 1.0 | Light | Customize Connected Folder | 1.0% | 5.4% | 5 / 58 / 28 / 2 | [Pair](pairs/light-1.0/customize-pair.png) |
| 1.0 | Light | Connect Your AI | 2.5% | 23.5% | 8 / 0 / 23 / 3 | [Pair](pairs/light-1.0/connect-ai-pair.png) |
| 1.0 | Light | Delete for Good | 11.1% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/light-1.0/recently-deleted-confirmation-pair.png) |
| 1.0 | Light | Restart to Update | 10.0% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/light-1.0/update-restart-pair.png) |
| 1.2 | Dark | Appearance | 12.3% | 21.5% | 14 / 1 / 36 / 14 | [Pair](pairs/dark-1.2/settings-appearance-pair.png) |
| 1.2 | Dark | AI Providers | 10.0% | 17.5% | 14 / 3 / 48 / 15 | [Pair](pairs/dark-1.2/settings-ai-providers-pair.png) |
| 1.2 | Dark | AI Models | 13.3% | 23.3% | 14 / 2 / 37 / 7 | [Pair](pairs/dark-1.2/settings-ai-models-pair.png) |
| 1.2 | Dark | Computer Control | 28.6% | 53.6% | 15 / 1 / 9 / 3 | [Pair](pairs/dark-1.2/settings-computer-control-pair.png) |
| 1.2 | Dark | Search | 27.6% | 51.7% | 15 / 1 / 12 / 1 | [Pair](pairs/dark-1.2/settings-search-pair.png) |
| 1.2 | Dark | Automations | 30.8% | 53.8% | 14 / 2 / 9 / 1 | [Pair](pairs/dark-1.2/settings-automations-pair.png) |
| 1.2 | Dark | Command Line | 16.3% | 28.6% | 14 / 3 / 28 / 4 | [Pair](pairs/dark-1.2/settings-command-line-pair.png) |
| 1.2 | Dark | File Manager | 14.5% | 27.3% | 15 / 1 / 26 / 13 | [Pair](pairs/dark-1.2/settings-file-manager-pair.png) |
| 1.2 | Dark | Recently Deleted | 19.0% | 35.7% | 15 / 3 / 19 / 5 | [Pair](pairs/dark-1.2/settings-recently-deleted-pair.png) |
| 1.2 | Dark | Shortcut Keys | 7.1% | 14.3% | 16 / 1 / 72 / 23 | [Pair](pairs/dark-1.2/settings-shortcut-keys-pair.png) |
| 1.2 | Dark | About | 21.6% | 40.5% | 15 / 2 / 16 / 4 | [Pair](pairs/dark-1.2/settings-about-pair.png) |
| 1.2 | Dark | Rename | 9.1% | 63.6% | 7 / 0 / 4 / 0 | [Pair](pairs/dark-1.2/rename-pair.png) |
| 1.2 | Dark | New Folder | 9.1% | 63.6% | 7 / 0 / 4 / 0 | [Pair](pairs/dark-1.2/new-folder-pair.png) |
| 1.2 | Dark | New Connected Folder | 9.1% | 54.5% | 6 / 1 / 4 / 0 | [Pair](pairs/dark-1.2/new-connected-folder-pair.png) |
| 1.2 | Dark | Delete | 11.1% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/dark-1.2/delete-pair.png) |
| 1.2 | Dark | Go to Folder | 6.7% | 26.7% | 4 / 1 / 6 / 4 | [Pair](pairs/dark-1.2/go-to-folder-pair.png) |
| 1.2 | Dark | Move Conflict | 4.8% | 25.0% | 5 / 2 / 13 / 0 | [Pair](pairs/dark-1.2/move-conflict-pair.png) |
| 1.2 | Dark | Copy Conflict | 4.8% | 25.0% | 5 / 2 / 13 / 0 | [Pair](pairs/dark-1.2/copy-conflict-pair.png) |
| 1.2 | Dark | Customize Connected Folder | 1.1% | 4.3% | 4 / 58 / 28 / 3 | [Pair](pairs/dark-1.2/customize-pair.png) |
| 1.2 | Dark | Connect Your AI | 2.5% | 14.7% | 5 / 3 / 23 / 3 | [Pair](pairs/dark-1.2/connect-ai-pair.png) |
| 1.2 | Dark | Delete for Good | 11.1% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/dark-1.2/recently-deleted-confirmation-pair.png) |
| 1.2 | Dark | Restart to Update | 10.0% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/dark-1.2/update-restart-pair.png) |
| 1.2 | Light | Appearance | 12.3% | 21.5% | 14 / 1 / 36 / 14 | [Pair](pairs/light-1.2/settings-appearance-pair.png) |
| 1.2 | Light | AI Providers | 10.0% | 17.5% | 14 / 3 / 48 / 15 | [Pair](pairs/light-1.2/settings-ai-providers-pair.png) |
| 1.2 | Light | AI Models | 13.3% | 23.3% | 14 / 2 / 37 / 7 | [Pair](pairs/light-1.2/settings-ai-models-pair.png) |
| 1.2 | Light | Computer Control | 28.6% | 53.6% | 15 / 1 / 9 / 3 | [Pair](pairs/light-1.2/settings-computer-control-pair.png) |
| 1.2 | Light | Search | 27.6% | 51.7% | 15 / 1 / 12 / 1 | [Pair](pairs/light-1.2/settings-search-pair.png) |
| 1.2 | Light | Automations | 30.8% | 53.8% | 14 / 2 / 9 / 1 | [Pair](pairs/light-1.2/settings-automations-pair.png) |
| 1.2 | Light | Command Line | 16.3% | 28.6% | 14 / 3 / 28 / 4 | [Pair](pairs/light-1.2/settings-command-line-pair.png) |
| 1.2 | Light | File Manager | 14.5% | 27.3% | 15 / 1 / 26 / 13 | [Pair](pairs/light-1.2/settings-file-manager-pair.png) |
| 1.2 | Light | Recently Deleted | 19.0% | 35.7% | 15 / 3 / 19 / 5 | [Pair](pairs/light-1.2/settings-recently-deleted-pair.png) |
| 1.2 | Light | Shortcut Keys | 7.1% | 14.3% | 16 / 1 / 72 / 23 | [Pair](pairs/light-1.2/settings-shortcut-keys-pair.png) |
| 1.2 | Light | About | 21.6% | 40.5% | 15 / 2 / 16 / 4 | [Pair](pairs/light-1.2/settings-about-pair.png) |
| 1.2 | Light | Rename | 9.1% | 63.6% | 7 / 0 / 4 / 0 | [Pair](pairs/light-1.2/rename-pair.png) |
| 1.2 | Light | New Folder | 9.1% | 63.6% | 7 / 0 / 4 / 0 | [Pair](pairs/light-1.2/new-folder-pair.png) |
| 1.2 | Light | New Connected Folder | 9.1% | 54.5% | 6 / 1 / 4 / 0 | [Pair](pairs/light-1.2/new-connected-folder-pair.png) |
| 1.2 | Light | Delete | 11.1% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/light-1.2/delete-pair.png) |
| 1.2 | Light | Go to Folder | 6.7% | 26.7% | 4 / 1 / 6 / 4 | [Pair](pairs/light-1.2/go-to-folder-pair.png) |
| 1.2 | Light | Move Conflict | 4.8% | 25.0% | 5 / 2 / 13 / 0 | [Pair](pairs/light-1.2/move-conflict-pair.png) |
| 1.2 | Light | Copy Conflict | 4.8% | 25.0% | 5 / 2 / 13 / 0 | [Pair](pairs/light-1.2/copy-conflict-pair.png) |
| 1.2 | Light | Customize Connected Folder | 1.1% | 4.3% | 4 / 58 / 28 / 3 | [Pair](pairs/light-1.2/customize-pair.png) |
| 1.2 | Light | Connect Your AI | 2.5% | 14.7% | 5 / 3 / 23 / 3 | [Pair](pairs/light-1.2/connect-ai-pair.png) |
| 1.2 | Light | Delete for Good | 11.1% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/light-1.2/recently-deleted-confirmation-pair.png) |
| 1.2 | Light | Restart to Update | 10.0% | 50.0% | 5 / 0 / 4 / 1 | [Pair](pairs/light-1.2/update-restart-pair.png) |

## Qualification

The release-identity File Manager fixture matched the three enabled Turn On buttons within 2 px in every capture. Both builds show the released introduction and a neutral selected tab. The first selected Appearance tab also has no blue outline on entry. Keyboard navigation retains its visible focus indicator.

The full window sweep passed 44 of 46 on the first run. Isolated retries passed Attachment and Pointer Feedback after the drivers read the full chip label and targeted the current composer bounds. The six Settings journeys and all 27 AT-SPI walks passed. Dialogs, Settings Controls and Chooser passed their final targeted reruns. The separate accessibility smoke passed with focus diagnostics enabled after two startup focus timeouts. The workspace suite passed with test debug info unset, and the desktop suite passed again after the final shared Settings change.

```sh
cargo fmt --all
python3 -I scripts/check-ui-geometry.py
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --locked --offline -j 2 --all-targets --workspace -- -D warnings
env -u CARGO_PROFILE_TEST_DEBUG cargo test --workspace --locked --offline -j 4 --no-fail-fast
benchmarks/native/run-all-journeys.sh 'settings-*'
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all
benchmarks/native/run-all-journeys.sh accessibility-smoke
benchmarks/native/run-all-journeys.sh 'window-*'
benchmarks/native/run-all-journeys.sh window-attach
benchmarks/native/run-all-journeys.sh window-pointer-feedback
```
