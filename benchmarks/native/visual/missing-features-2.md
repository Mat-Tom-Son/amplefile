# Toolbar, file table, Custom Color and historical Chats

Each pair shows Linux 0.4.1 on the left and the Rust desktop on the right.
Both windows were captured at 1440 × 900, 96 DPI and 100% app scale in
disposable Xvfb and D-Bus sessions. Screenshots use the visual harness’s
two-thirds-scale indexed output and account-name masking.

## Shared toolbar after the merge

Merge `8eabc498` brings in the design-system foundation at `18d156ed`.
Search uses the shared field and clear button. The list table uses shared
headers, and the Custom Color trigger uses the shared button with the
existing color picker.

| Toolbar Search on the merged build | Dark | Light |
| --- | --- | --- |
| Idle | [Paired screenshot](evidence/missing-features-2/merged/dark/toolbar-search-pair.png) | [Paired screenshot](evidence/missing-features-2/merged/light/toolbar-search-pair.png) |
| Focused | [Paired screenshot](evidence/missing-features-2/merged/dark/toolbar-search-focused-pair.png) | [Paired screenshot](evidence/missing-features-2/merged/light/toolbar-search-focused-pair.png) |
| With a query | [Paired screenshot](evidence/missing-features-2/merged/dark/toolbar-search-query-pair.png) | [Paired screenshot](evidence/missing-features-2/merged/light/toolbar-search-query-pair.png) |

In both themes, AT-SPI reports a 34 × 32 px idle entry, 236 × 32 px with
focus and no query, and 210 × 32 px beside Clear Search when a query is
present. The horizontal position agrees with 0.4.1 in all three states.
The Rust entry sits 1 px higher.

All four AT-SPI journeys passed in both themes on both builds. The wider
Rust file-window journey also passed, including both copy conflicts and
**Keep Both**. The combined visual report contains 16 pairs and reports
2,188 geometry or one-sided-element differences.
[Merged executable hashes, Search bounds and screenshot hashes](evidence/missing-features-2/merged/receipt.json)

## Original lane captures

| Behavior | Dark | Light |
| --- | --- | --- |
| Search in the toolbar | [Idle](evidence/missing-features-2/dark/toolbar-search-pair.png) · [Focused](evidence/missing-features-2/dark/toolbar-search-focused-pair.png) · [With a query](evidence/missing-features-2/dark/toolbar-search-query-pair.png) | [Idle](evidence/missing-features-2/light/toolbar-search-pair.png) · [Focused](evidence/missing-features-2/light/toolbar-search-focused-pair.png) · [With a query](evidence/missing-features-2/light/toolbar-search-query-pair.png) |
| File-list table | [Sorted by Size](evidence/missing-features-2/dark/file-table-pair.png) | [Sorted by Size](evidence/missing-features-2/light/file-table-pair.png) |
| Custom Color | [Trigger](evidence/missing-features-2/dark/custom-color-pair.png) · [Picker opened by AT-SPI](evidence/missing-features-2/dark/custom-color-open-pair.png) | [Trigger](evidence/missing-features-2/light/custom-color-pair.png) · [Picker opened by AT-SPI](evidence/missing-features-2/light/custom-color-open-pair.png) |
| Historical Chat | [Folded](evidence/missing-features-2/dark/older-chat-pair.png) · [Expanded](evidence/missing-features-2/dark/older-chat-steps-pair.png) | [Folded](evidence/missing-features-2/light/older-chat-pair.png) · [Expanded](evidence/missing-features-2/light/older-chat-steps-pair.png) |

## AT-SPI journey

- The toolbar exposes **Search Project Notes** as an editable entry with a
  34 × 32 px idle target. Clicking expands it in the toolbar. Ctrl+F selects
  the existing query. **Clear Search** restores the folder and keeps focus
  in the entry. Down selects a match, Return opens the selected folder, and
  Escape clears the query and returns focus to the contents. **Search
  Trash** filters by name and clears through the same action.
- **Project Notes contents** exposes one table with a header row and four
  column headers. The **Field Budget.xlsx** row exposes four cells and
  exposes selection on the row. Activating **Size** through AT-SPI reverses
  the relative order of the large and small fixture files on the second
  activation.
- **Choose Connected Folder Color** opens the visible picker through its
  AT-SPI action. Each build continues to use its existing picker surface.
- A saved Pi reply starts with a collapsed **Read Field notes.txt**
  summary. Activating it exposes the **Thought** disclosure and the separate
  **Field notes.txt** file action in recorded order. Expanding **Thought**
  reveals the saved second sentence. Folding the group removes its
  children from the accessibility tree.

The paired geometry report still measures existing differences in the
sidebar, file columns, Customize dialog and Chat layout, as well as differences
from the deferred Browser pane. The journey checks run against the actual
controls in each window. All four journeys passed in both themes on both
builds. The harness produced 16 pairs and exited 1 because 2,322 elements
were outside its geometry tolerance or appeared on only one side.
[Executable hashes, paired image hashes and selected AT-SPI nodes](evidence/missing-features-2/receipt.json)

Recents keeps its existing Rust behavior of filtering recent filenames, with
the label **Search Recents**. The release uses the underlying folder name for
the entry in that view. [Baseline Recents tree](evidence/dark/recents.tsv)

## Reproduce

Build the Rust desktop, Engine and CLI. Use the shipped 0.4.1 RPM extracted
under this worktree, keeping the release binary beside its original resources.
Point `VISUAL_OPENBOX` and `VISUAL_XDOTOOL` at the isolated test tools. For
extracted Fedora packages, wrappers can set `LD_LIBRARY_PATH` to the
extraction’s `usr/lib64`. Openbox also needs its extracted `usr/share` on
`XDG_DATA_DIRS` for the stock theme.

```sh
cargo build --locked --offline -j 4 -p amplefile-desktop -p amplefile-host -p amplefile-cli
benchmarks/native/visual/run.sh \
  --state toolbar-search --state toolbar-search-focused --state toolbar-search-query \
  --state file-table --state custom-color --state custom-color-open \
  --state older-chat --state older-chat-steps
```

The input RPMs were downloaded to this worktree and extracted without
installation. Their versions, licenses, source URLs and SHA-256 digests
match the [first lane’s fixture manifest](missing-features.md#fixture-packages).
