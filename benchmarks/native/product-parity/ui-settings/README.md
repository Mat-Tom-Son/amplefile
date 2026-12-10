# Settings and dialogs in the shared UI

The comparison uses the tagged Linux 0.4.1 RPM and an AmpleFile Rust Development build at 1440 × 900 and 96 DPI. Each pair shows 0.4.1 on the left and Rust on the right. The visual harness uses synthetic folders, isolated X11 and D-Bus sessions, and private app profiles. Standard and Large Text Size resolve to scales 1.0 and 1.2. The [geometry fixture](../design-system/linux-0.4.1-geometry.json) records direct measurements at both sizes.

## Shared components

| Released classes | Standard geometry | Rust component |
| --- | --- | --- |
| `.settings-window`, `.settings-tabs`, `.settings-tab`, `.settings-page-title` | 880 × 640 pane, 196 px rail, 28 px tabs, 52 px page header, 12 px frame radius | `SettingsPane` |
| `.appearance-settings-row`, `.about-card`, `.limits-rows` | 40 px minimum settings rows, 36 px fact rows, 6 × 14 px insets, 16 px control gap | `SettingsRow` |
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
/usr/bin/python3 -B benchmarks/native/product-parity/ui-settings/capture-update.py \
    "$(dirname "$VISUAL_RELEASE")" target/release target/ui-update-capture
/usr/bin/python3 -B benchmarks/native/product-parity/ui-settings/capture-update.py \
    "$(dirname "$VISUAL_RELEASE")" target/release target/ui-update-capture-large --text-size large
```
