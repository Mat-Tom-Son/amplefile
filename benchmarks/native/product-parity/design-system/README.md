# Desktop design system

Phase 1 measures the Linux 0.4.1 file manager, adds shared GPUI components, and
uses them in the sidebar pilot, Info actions, Worker message box, and toolbar.
The existing Appearance roles supply the app colors.

## Release contract

[Computed geometry](linux-0.4.1-geometry.json) records each matching element
with its bounding rectangle and computed typography, spacing, borders, and
overflow. The driver opens the extracted 0.4.1 desktop in Xvfb with Chromium
sandboxing enabled and navigates to its bundled Connected Folder fixture.
It changes Color Mode and Text Size through the released Settings controls.
The four runs cover light and dark at Standard and Large. At each setting it
opens the main file window, a nested Connected Folder, a Chat, the Action
menu, New Connected Folder, Item Info, Preview, Go to Folder, Trash, and
Settings. Its synthetic Codex offer exercises the sidebar update row.

| Released class | Geometry at Standard Text Size | Rust owner |
| --- | --- | --- |
| .fm-toolbar | 56 px high, 10 px gap, 12 / 14 px side insets | TOOLBAR_HEIGHT, SPACE_10, SPACE_12, SPACE_14 |
| .fm-capsule | 32 px high, 3 px inset, 2 px gap | TOOL_GROUP_HEIGHT, SPACE_3, SPACE_2 |
| .fm-tool, .fm-capbtn, .fm-search | 28 × 26 px tools, 16 px glyph, 34 × 32 px Search | TOOL_WIDTH, TOOL_HEIGHT, ICON, SEARCH_TOOL_WIDTH |
| .fm-sidebar-heading | 26 px Standard Folders, 30 px Connected Folders and Chats | Metrics::standard_heading, Metrics::heading |
| .fm-heading-add | 20 × 20 px folder actions, 24 × 24 px Chat action, 14 px glyph, 5 px radius | HEADING_ACTION, CHAT_HEADING_ACTION, SMALL_ICON, RADIUS_SMALL |
| .fm-sidebar-item | 28 px high, 7 px radius, 21 px first gutter, +16 px per depth | Metrics::nav_row, RADIUS_CONTROL, NAV_GUTTER, NAV_INDENT |
| .fm-sidebar-caret | 15 px wide, 4 px inset at depth zero, 11 px glyph | NAV_CARET_WIDTH, NAV_CARET_INSET, CARET_ICON |
| .fm-chat-row, .fm-chat-lines | 40 px row, 1 px line gap, 13 / 11 px type | Metrics::chat_row, SPACE_1, Text::Body, Text::Caption |
| .fm-update-button | 28 px high, 7 px inset, 8 px gap, 18 px gutter and 8 px dot | Metrics::nav_row, SPACE_7, SPACE_8, ICON_GUTTER, UPDATE_DOT |
| .fm-row | 26 px high, 8 px inset, 6 px radius | Metrics::list_row, SPACE_8, RADIUS_COMPACT |
| .fm-menu-i | 24 px high, 10 px inset, 5 px radius | Metrics::menu_row, SPACE_10, RADIUS_SMALL |
| .fm-btn, .fm-btn.is-small, .ui-control | 28 / 24 / 26 px high, 12 / 10 / 12 px horizontal padding | ButtonSize::Standard, Compact, Settings |
| .fm-info-tile | 34 px high, 4 px icon gap, 3 px padding, 10 px radius, 1 px rasterized border | ButtonSize::Tile, SPACE_4, SPACE_3, RADIUS_CARD, BORDER |
| .fm-card, .fm-crow | 10 px card radius, 36 px row minimum, 6 / 12 px padding, 0.5 px separator | RADIUS_CARD, Metrics::info_row, SPACE_6, SPACE_12, HAIRLINE |
| .fm-sw, .fm-sw-knob | 34 × 20 px track, 16 px knob, 2 px inset | SWITCH_WIDTH, SWITCH_HEIGHT, SWITCH_KNOB, SPACE_2 |
| .fm-suggests, .fm-suggest | 6 px gap, 10 px bottom margin, 32 px chips, 12 px inset, 7 px icon gap | SPACE_6, SPACE_10, Metrics::chip, SPACE_12, SPACE_7 |
| .fm-comp, .fm-field | 12 px top and sides, 6 px bottom with metadata, 38 px field, 18 px radius, 1 px border, 14 / 4 px horizontal field insets | Field::composer, Metrics::message_field, RADIUS_MESSAGE, BORDER, SPACE_14, SPACE_4 |
| .text-input-modal and footer | 420 px dialog, 12 px radius, 18 / 20 / 20 px frame inset, 8 px footer gap, 84 px minimum button width | DIALOG_WIDTH, RADIUS_DIALOG, SPACE_18, SPACE_20, SPACE_8, DIALOG_BUTTON_WIDTH |
| .settings-field and preset input | 30 px dialog input, 34 px preset input, 10 px horizontal inset | FieldKind::Dialog, FieldKind::Settings, SPACE_10 |
| Sidebar headings, controls, Settings titles, Go to Folder | 11 / 12 / 13 / 15 / 17 px base sizes, 1.35, 1.4 Settings, and 1.25 title leading | Text, Metrics::font, Metrics::line |

Appearance Text Size maps to 0.92, 1, 1.08, and 1.2. Standard-density folder,
file and Chat rows are 33.6, 31.2, and 48 px at Large. Icon targets stay
fixed. Text-bearing components use the line height as a minimum. Single-line
labels fit the shaped text after layout and append an ellipsis at a glyph
cluster boundary.

The component gallery includes Button, IconButton, ToolGroup, SectionHeader,
NavRow, ListRow, MenuRow, InfoRow, Toggle, Chip, Card, DialogFrame, Field, and
UpdateRow. The branch's first lint commit records 1,274 matches across 92
legacy files. The lint counts rule matches, including a numeric size call
that contains a raw pixel conversion. A migrated toolbar has no allowlist
entry.

## Reproduce

```sh
benchmarks/native/product-parity/design-system/capture-reference.sh \
  /path/to/extracted/0.4.1/amplefile-desktop target/design-reference
cargo build --release --locked --offline -j 2 \
  -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example gallery
benchmarks/native/product-parity/design-system/capture-native.sh \
  target/release/examples/gallery target/design-gallery gallery
benchmarks/native/product-parity/design-system/capture-native.sh \
  target/design-baseline/amplefile-desktop target/design-before
benchmarks/native/product-parity/design-system/capture-native.sh \
  target/release/amplefile-desktop target/design-after pilot
python3 benchmarks/native/product-parity/design-system/compare.py \
  target/design-reference target/design-before target/design-after target/design-comparison
python3 scripts/check-ui-geometry.py
```

The baseline programs were built from `7749d207` with the same Cargo release
profile. The native capture driver uses temporary Connected Folder records
and a local npm advisory stub. The release's bundled demo and the native
fixtures carry comparable folder and Chat names. Their file lists, suggestion
text and Smart Search states come from their respective sample data.

To regenerate the control icons, pass the archive to
[scripts/generate-desktop-ui-icons.py](../../../../scripts/generate-desktop-ui-icons.py).
The archive is [Microsoft Fluent UI React Icons 2.0.333](https://registry.npmjs.org/@fluentui/react-icons/-/react-icons-2.0.333.tgz),
distributed under the [MIT license](../../../../crates/amplefile-desktop/assets/LICENSE).
Its SHA-256 is
`5e2b66658efed7583d84dd83930f99ee347590364b71f786f71380f336d5d1f8`.
