# Desktop design system

Phase 1 measures the Linux 0.4.1 file manager, adds shared GPUI components, and
uses them in the sidebar pilot, Info actions, Worker message box, and toolbar.
The existing Appearance roles supply the app colors.

The sidebar alignment round adds four pairs from a shared Research Atlas
profile and a 2 px horizontal geometry gate. [Sidebar alignment](sidebar/README.md)

The glyph and vertical rhythm round measures both axes and adds paired
2× crops at both text sizes. [Glyph and layout evidence](glyphs/README.md)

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
The official RPM has SHA-256
`8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c`
and uses the MIT license with bundled notices. Its executable and
`app.asar` have SHA-256 `575c503ea13451a6c7f583edba9fe75fee7002c49eda3e40951a7608cdf86c20`
and `3ac6b9818c3018c73af076ddaa8855fb3894c327293d3f2c878b7245f6143b27`,
respectively. [Official Linux 0.4.1 RPM](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/AmpleFile-0.4.1-1-linux-x86_64.rpm)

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
that contains a raw pixel conversion. The integrated pilot has 1,205
matches across 91 files. The toolbar has no allowlist entry. The file-window migration reduces the legacy allowlist to 858 matches across 80 files.


## File window

The geometry fixture also samples a selected file row and icon tile, the
path footer, Search with Best Matches, Recents, folder tabs, Preview, and
Trash. `gallery --file-content` displays the matching shared components.
Add `--dark` or `--large` to inspect either Appearance setting.

| 0.4.1 classes | Shared Rust component | Measured geometry at Standard |
| --- | --- | --- |
| `.fm-list-head`, `.fm-col`, `.fm-row`, `.fm-cell` | ColumnHeader, FileRow | 28 px header, 26 px row, 8 px inset, 6 px row radius |
| `.fm-grid-row`, `.fm-tile`, `.fm-tile-icon`, `.fm-tile-name` | FileTile | 122 px tile, 80 × 74 px artwork slot, 12 px text on a 16 px line |
| `.fm-ic-*` | FileArtwork | Shapes scale with their glyph size, which is 18 px in List and 56 px in Icons |
| `.fm-pathbar`, `.fm-crumb`, `.fm-goto-button` | PathBar | 28 px footer, 14 px side insets, 22 px Go to Folder control |
| `.fm-search`, `.fm-scope`, `.fm-pill`, `.fm-best-hit` | Field, SearchScope, BestMatch | 32 px field, 34 px scope bar, 22 px pills, Best Match rows grow with their excerpt |
| `.fm-col-match mark` | SearchMatch | Highlight inside the single-line Match excerpt, with white highlighting in the selected row |
| `.fm-trash-bar`, `.fm-trash-actions` | TrashBar | 16 px side insets, 10 / 8 px top and bottom, 6 px action gap |
| `.fm-tab-bar`, `.fm-tab`, `.fm-tab-close` | FolderTabs | 38 px bar, up to 200 × 28 px per tab, 18 px close control |
| `.fm-preview`, `.fm-preview-bar`, `.fm-preview-text` | PreviewFrame | Up to 760 × 620 px, 40 px header, 12 px preview text |
| `.fm-ask-row` | SearchAsk | 30 px at Standard, 36 px at Large, 10 px horizontal padding, 7 px corner radius |
| `.fm-info-header`, `.fm-hd`, `.fm-crow` | ItemInfo, InfoRow | 4 / 10 px header insets, 124 px thumbnail frame, 36 px row minimum |

## Reproduce

```sh
benchmarks/native/product-parity/design-system/capture-reference.sh \
  /path/to/extracted/0.4.1/amplefile-desktop target/design-reference
cargo build --release --locked --offline -j 1 \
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

## Released glyphs

The `linux-0.4.1` renderer uses both Fluent components and inline SVG.
`components/chrome/icons.tsx` chooses the 16 px drawing for sizes of 16 px
or smaller. A control that renders a named 20 px component into a 16 px
box still uses that 20 px drawing. The table distinguishes the component
variant from the size of its box.

| Rust icon ID | 0.4.1 drawing or shared asset | Surface or provenance |
| --- | --- | --- |
| `agent-new-chat` | `Compose16Regular` | Popover New Chat via SquarePen |
| `appearance` | `PaintBrush20Regular` |  |
| `arrow-down` | `ArrowDown16Regular` |  |
| `arrow-up` | `ArrowUp16Regular` |  |
| `automations` | `Flash20Regular` |  |
| `back` | `ChevronLeft16Regular` | Toolbar ChevronLeft size 16 |
| `back-20` | `ChevronLeft20Regular` | Worker panel back |
| `caret-right` | `FileManagerSidebar disclosure` | `FileManagerSidebar.tsx` |
| `chat` | `Chat16Regular` |  |
| `chat-archive` | `Archive16Regular` |  |
| `check` | `Checkmark16Regular` |  |
| `check-20` | `Checkmark20Regular` | Copied message and source text |
| `check-circle` | `CheckmarkCircle16Filled` | Smart Search ready |
| `checkbox-checked` | `CheckboxChecked16Regular` | Rust chooser and confirmation glyph |
| `checkbox-unchecked` | `CheckboxUnchecked16Regular` | Rust chooser and confirmation glyph |
| `chevron` | `ChevronRight16Regular` |  |
| `chevron-down` | `ChevronDown16Regular` |  |
| `chevron-up` | `ChevronUp16Regular` |  |
| `clock` | `Clock16Filled` | Smart Search waiting |
| `close` | `Dismiss16Regular` |  |
| `close-12` | `Dismiss12Regular` | Tab close and Go to Folder clear |
| `close-20` | `Dismiss20Regular` | Settings and Customize close |
| `connect` | `PlugConnected20Regular` |  |
| `copy` | `Copy20Regular` |  |
| `desktop` | `Desktop20Regular` |  |
| `dismiss-circle` | `DismissCircle16Filled` | Smart Search problem |
| `documents` | `Document16Regular` |  |
| `downloads` | `ArrowDownload16Regular` |  |
| `drive` | `HardDrive16Regular` | Generic drive asset |
| `eject` | `EjectGlyph` | `file-manager-glyphs.tsx` |
| `file-link` | `EntryIcon` link arrow | `FileEntries.tsx` |
| `folder` | `Folder16Regular` |  |
| `folder-open` | `FolderOpen20Regular` | Settings File Manager page |
| `forward` | `ChevronRight16Regular` | Toolbar ChevronRight size 16 and path separator |
| `go-to-folder` | `FolderArrowRight16Regular` | File window path bar |
| `grid` | `Grid20Regular` |  |
| `history` | `History16Regular` |  |
| `home` | `Home16Regular` |  |
| `info` | `Info20Regular` |  |
| `keyboard` | `Keyboard20Regular` |  |
| `list` | `TextBulletListLtr20Regular` |  |
| `message-send` | `FileManagerComposer send` | `FileManagerPanel.tsx` |
| `model-arrows` | `ChevronUpDown16Regular` | GPUI toolkit compatibility alias |
| `models` | `Sparkle20Regular` |  |
| `more` | `MoreHorizontal20Regular` | Toolbar Action |
| `more-16` | `MoreHorizontal16Regular` | WorkerChats row actions |
| `notice-error` | `ErrorCircle16Filled` | Error toast |
| `notice-info` | `Info16Filled` | Info toast |
| `notice-success` | `CheckmarkCircle16Filled` | Success toast |
| `open` | `Open16Regular` | Shared toolkit asset |
| `options` | `Options16Regular` |  |
| `panel` | `PanelRight20Regular` |  |
| `pause-circle` | `PauseCircle16Filled` | Smart Search paused |
| `pictures` | `Image16Regular` |  |
| `place-desktop` | `StandardFolderGlyph(desktop)` | `file-manager-glyphs.tsx` |
| `place-documents` | `StandardFolderGlyph(documents)` | `file-manager-glyphs.tsx` |
| `place-downloads` | `StandardFolderGlyph(downloads)` | `file-manager-glyphs.tsx` |
| `place-drive` | `DriveGlyph, fixed disk` | `file-manager-glyphs.tsx` |
| `place-folder` | `StandardFolderGlyph(folder)` | `file-manager-glyphs.tsx` |
| `place-home` | `StandardFolderGlyph(home)` | `file-manager-glyphs.tsx` |
| `place-icloud` | `StandardFolderGlyph(icloud)` | `file-manager-glyphs.tsx` |
| `place-pictures` | `StandardFolderGlyph(pictures)` | `file-manager-glyphs.tsx` |
| `place-recents` | `RecentsGlyph` | `file-manager-glyphs.tsx` |
| `place-removable-drive` | `DriveGlyph, removable disk` | `file-manager-glyphs.tsx` |
| `place-settings` | `SettingsGlyph` | `file-manager-glyphs.tsx` |
| `place-trash` | `TrashGlyph` | `file-manager-glyphs.tsx` |
| `plus` | `Add16Regular` |  |
| `providers` | `PlugConnected20Regular` |  |
| `refresh` | `ArrowClockwise20Regular` |  |
| `search` | `Search16Regular` | File window Search size 16 |
| `search-20` | `Search20Regular` | Settings Search page |
| `send` | `ArrowUp16Regular` | Standalone and Worker Chat Composer ArrowUp |
| `settings` | `Settings16Regular` |  |
| `sparkle` | `Sparkle16Regular` |  |
| `spinner` | `SpinnerIos16Regular` | Loading via Loader2 at 16 px or smaller |
| `stop` | `Square16Regular` | Chat Composer Square |
| `subtract-circle` | `SubtractCircle16Filled` | Smart Search off |
| `suggest-chat` | `FileManagerComposer suggestion bubble` | `FileManagerPanel.tsx` |
| `sync-16` | `ArrowSync16Regular` | FileOperationsTray artwork |
| `terminal` | `WindowConsole20Regular` |  |
| `trash` | `Delete20Regular` |  |
| `update-hide` | `HarnessUpdate` dismiss mark | `panes/HarnessUpdate.tsx` |
| `warning` | `Warning16Filled` | Smart Search attention |
| `window-close` | `WindowButtonIcon(close)` | `chrome/DesktopTitleBar.tsx` |
| `window-maximize` | `WindowButtonIcon(maximize)` | `chrome/DesktopTitleBar.tsx` |
| `window-minimize` | `WindowButtonIcon(minimize)` | `chrome/DesktopTitleBar.tsx` |
| `window-restore` | `WindowButtonIcon(restore)` | `chrome/DesktopTitleBar.tsx` |

The renderer audit also traced Connected Folder symbols to the
filled and regular Fluent variants in `connected-folder-icons.ts`.
File-type marks use the separate `vs:…` atlas in the file tree and CSS
Finder-inspired drawings in `FileEntries.tsx`. They are independent of
this control-icon catalog. The file list retains the file-icon lane’s
artwork and classification.
The [renderer inventory](glyphs/release-fluent-inventory.tsv) lists the exact
Fluent import names by source file, including symbols offered in Customize.

## Pilot measurements

Each native capture reads the painted control bounds through AT-SPI. Chromium's
rectangles retain fractional CSS pixels. AT-SPI rounds to integer screen
pixels. A row's usable width depends on the sidebar's scrollbar and fixture
content. The comparisons use the same 1280 × 800 window in every column.

| Control | 0.4.1 Standard / Large | Rust before Standard / Large | Pilot Standard / Large |
| --- | --- | --- | --- |
| Standard Folders add target | 20 × 20 / 20 × 20 | 18 × 18 / 18 × 18 | 20 × 20 / 20 × 20 |
| Connected Folders add target | 20 × 20 / 20 × 20 | 21 × 26 / 21 × 26 | 20 × 20 / 20 × 20 |
| New Chat target | 24 × 24 / 24 × 24 | 30 × 30 / 30 × 30 | 24 × 24 / 24 × 24 |
| Selected Connected Folder | 197 × 28 / 197 × 33.59 | 141 × 29 / 159 × 29 | 207 × 28 / 207 × 34 |
| Nested folder indent | 16 / 16 | 12 / 12 | 16 / 16 |
| Chat row and title | 40 / 48, ellipsis | 42 / 42, clipped | 40 / 48, ellipsis |
| Update row height | 28 / 33.59 | 19 / 23 | 28 / 34 |
| Smart Search and Customize heights | 34, 34 / 40.80, 40.80 | 52, 32 / 52, 32 | 34, 34 / 40, 40 |
| Suggestion chip height | 32 / 32 | 31 / 31 | 32 / 32 |
| Message box side inset / send target | 12 / 28 × 28 | 10 / 30 × 30 | 12 / 28 × 28 |
| Back, Forward, Icons, List and Panel targets | 28 × 26 | 30 × 30 | 28 × 26 |
| Search target | 34 × 32 | 30 × 30 | 34 × 32 |

The [before](measured/baseline.json) and [pilot](measured/pilot.json) AT-SPI
rectangles record all four runs. The screenshot triptychs show the released
surface, the same Rust view before the pilot, and the pilot.

| Surface | Light, Standard | Light, Large | Dark, Standard | Dark, Large |
| --- | --- | --- | --- | --- |
| Gallery | [Capture](gallery/light-1.png) | [Capture](gallery/light-1.2.png) | [Capture](gallery/dark-1.png) | [Capture](gallery/dark-1.2.png) |
| Sidebar sections, Chats and update | [Compare](comparison/light-1-sidebar.png) | [Compare](comparison/light-1.2-sidebar.png) | [Compare](comparison/dark-1-sidebar.png) | [Compare](comparison/dark-1.2-sidebar.png) |
| Selected nested Connected Folder | [Compare](comparison/light-1-selected-folder.png) | [Compare](comparison/light-1.2-selected-folder.png) | [Compare](comparison/dark-1-selected-folder.png) | [Compare](comparison/dark-1.2-selected-folder.png) |
| Chat title | [Compare](comparison/light-1-chat-title.png) | [Compare](comparison/light-1.2-chat-title.png) | [Compare](comparison/dark-1-chat-title.png) | [Compare](comparison/dark-1.2-chat-title.png) |
| Toolbar | [Compare](comparison/light-1-toolbar.png) | [Compare](comparison/light-1.2-toolbar.png) | [Compare](comparison/dark-1-toolbar.png) | [Compare](comparison/dark-1.2-toolbar.png) |
| Info tiles, suggestions and message box | [Compare](comparison/light-1-info-composer.png) | [Compare](comparison/light-1.2-info-composer.png) | [Compare](comparison/dark-1-info-composer.png) | [Compare](comparison/dark-1.2-info-composer.png) |
| Chat message box | [Compare](comparison/light-1-chat-composer.png) | [Compare](comparison/light-1.2-chat-composer.png) | [Compare](comparison/dark-1-chat-composer.png) | [Compare](comparison/dark-1.2-chat-composer.png) |

The native fixture runs without a configured model and starts Smart Search
off. Its suggestions are the built-in fallback. In the bundled release
demo, Smart Search is ready and the three requests come from the fixture.
The comparison preserves both states and the geometry contract records
the release controls in use.

[Shared suggestion fixture](comparison/light-1-shared-suggestions.png) uses the
visual harness's local Pi stub and Research Atlas profile in all three columns.
At Standard Text Size the three release chips are 295 × 32 px each. The pilot
matches those dimensions and the 12 px right gutter. Before the pilot they
were 299 × 31 px with a 10 px right gutter. In this 1440 × 900 window the
pilot's chip stack sits 6 px higher and its Info actions sit 15 px lower
than the release. To reproduce, run the visual harness with
`--theme light --state message-suggestions` against each Rust build and pass
their two comparison PNGs to `compare.py --shared-suggestions BEFORE_PAIR AFTER_PAIR`.

## Private test tools

The window driver uses Fedora 44 RPMs extracted under `target/design-tools`.
xdotool and Openbox drive the private display, Tesseract reads labels using
the host's English model, and foot runs the Wayland terminal drop. The
receipt lists each dependency, license, download URL, and checksum.
[Test tool receipt](measured/tools.json)

## Release performance

The first comparison used `7749d207` before the pilot and `97c8dbde` after
the pilot, before the window-motion merge.

```sh
/usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/design-baseline/amplefile-desktop target/release/amplefile-desktop \
  target/design-perf --pairs 3 --seconds 30 --mode list --mode icons
```

Three interleaved pairs used frozen optimized programs, the same 100,000
ordinary files, and fresh profiles. Each wheel trial sent eight detents.
The stationary List sample counted CPU ticks for 30 seconds per build.
CPU is a percentage of one logical CPU.

| Workload | Before median | Pilot median | Median paired change |
| --- | ---: | ---: | ---: |
| List wheel to changed filename pixels | 24.925 ms | 24.974 ms | +0.049 ms |
| Icons wheel to changed filename pixels | 24.846 ms | 24.866 ms | −0.022 ms |
| Idle desktop CPU | 0.267% | 0.267% | 0.000 percentage points |
| Idle Engine CPU | 0.033% | 0.033% | 0.000 percentage points |

The paired changes were below the wheel polling interval. The desktop
and Engine idle medians were equal. All 12 wheel sessions completed.
[Raw pairs and hashes](measured/performance.json)

The window-motion integration was measured again after the restart with two
lavapipe threads. It used the same three-pair workload and the same
`7749d207` baseline. The wheel samples in this run varied more than in the
first comparison. The paired Icons median rose by 0.507 ms, with individual
changes from −8.348 to +16.445 ms.

| Workload | Before median | Integrated pilot median | Median paired change |
| --- | ---: | ---: | ---: |
| List wheel to changed filename pixels | 41.400 ms | 41.307 ms | −1.067 ms |
| Icons wheel to changed filename pixels | 33.242 ms | 33.749 ms | +0.507 ms |
| Idle desktop CPU | 0.400% | 0.467% | −0.033 percentage points |
| Idle Engine CPU | 0.033% | 0.033% | 0.000 percentage points |

[Integrated raw pairs and hashes](measured/performance-integrated.json)

The final comparison used the same baseline and the optimized product at
`dc9e8b3e`. It completed five interleaved pairs with four lavapipe threads.

```sh
export PATH="$PWD/target/design-tools/bin:$PATH" GVFS_DISABLE_FUSE=1
export LP_NUM_THREADS=4 OMP_THREAD_LIMIT=1 MALLOC_ARENA_MAX=2
/usr/bin/python3 benchmarks/native/product-parity/motion/qualify.py \
  target/design-baseline/amplefile-desktop target/design-latest-window/amplefile-desktop \
  target/design-perf-latest --pairs 5 --seconds 30 --mode list --mode icons
```

| Workload | Before median | Final pilot median | Median paired change | Range of paired changes |
| --- | ---: | ---: | ---: | ---: |
| List wheel to changed filename pixels | 25.206 ms | 25.679 ms | +0.474 ms | −0.125 to +10.773 ms |
| Icons wheel to changed filename pixels | 25.062 ms | 26.023 ms | +1.024 ms | −11.210 to +16.719 ms |
| Idle desktop CPU | 0.333% | 0.367% | +0.067 percentage points | −0.067 to +0.200 points |
| Idle Engine CPU | 0.033% | 0.033% | 0.000 percentage points | −0.033 to +0.033 points |

The wheel medians shifted by less than the 8 ms polling interval. Host load
rose during the run, and the final two pairs had larger shifts. The desktop
idle paired median rose by two CPU ticks per 30-second sample. These results
leave small performance changes in the final merge unresolved. All 20 trials
completed on their first attempt. The outer shell exited 143 after the
driver wrote and printed the complete result.
[Final raw pairs and binary hashes](measured/performance-latest.json)

## Workspace verification

The final workspace checks ran after the restart in a disposable profile
with one Cargo job and `RUST_TEST_THREADS=1`. All commands below exited
successfully. Cargo reported 647 passing tests and 21 ignored tests across
93 test targets. The Engine's custom harness reported 34 passing protocol
checks. The workspace tests exercised the release geometry contract and
the 200,000-entry archive round trip.

```sh
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked --offline -j 1
cargo clippy --workspace --all-targets --locked --offline -j 1 -- -D warnings
cargo build --locked --offline -j 1 \
  -p amplefile-desktop -p amplefile-host -p amplefile-cli \
  --bins --example window-smoke --example accessibility_smoke
cargo test --workspace --locked --offline -j 1 --no-fail-fast
cargo build --release --locked --offline -j 1 \
  -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example gallery
cargo build --manifest-path benchmarks/native/window/Cargo.toml \
  --target-dir target/window-pilot --locked --offline -j 1 --bins
python3 scripts/check-ui-geometry.py
python3 scripts/check-gpui-vendor.py
python3 scripts/check-accesskit-vendor.py
git diff --check
```

The optimized application and gallery passed the four capture modes. The
native display checks ran after Cargo exited, using a frozen optimized
application and rebuilt window drivers.

All 27 AT-SPI walks and 46 window cases passed on the final integration of
`codex/rust-rebuild` at `82172edb`. Four AT-SPI walks and seven window cases
passed on focused reruns after the drivers were updated for the merged
accessible names, layout, and clipboard behavior. The standalone
accessibility smoke test passed.
[Final qualification receipt](measured/qualification-latest.json)

```sh
benchmarks/native/accessibility/run-parity.sh "$BUILD/amplefile-desktop" all
benchmarks/native/run-all-journeys.sh 'window-*'
benchmarks/native/run-all-journeys.sh accessibility-smoke
```

The sweep uses `AMPLEFILE_JOURNEY_BUILD` for the frozen build,
`AMPLEFILE_JOURNEY_RELEASE_DESKTOP` for the extracted 0.4.1 executable,
and `AMPLEFILE_WINDOW_CPU_SAMPLER` for the `profile_journey` binary.

`node scripts/check-repository.mjs` ran the geometry lint successfully and
exited 1 on seven pre-existing links. Two links point to removed packaging
files, one points to a missing Motion anchor, and four point to files omitted
from the rav1d vendor snapshot.
[CLI parity notes](../cli3.md),
[Settings parity notes](../settings/README.md),
[rav1d README](../../../../vendor/rav1d/README.md)
