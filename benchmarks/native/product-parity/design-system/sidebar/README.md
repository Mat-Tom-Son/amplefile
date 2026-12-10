# Sidebar alignment

The [visual harness](../../../visual/README.md) starts Linux 0.4.1 and Rust
from copies of the same seeded profile in a 1440 × 900 window. Research Atlas
is selected and expanded. Both apps show the same Standard Folders, nested
Field Studies folder, four Chats, and Pi update offer. Each image shows the
complete sidebars at captured pixel size.

| Text Size | Light | Dark |
| --- | --- | --- |
| Standard, 1.0 | [Resting](light-1.png) · [Chat hover](light-1-hover.png) | [Resting](dark-1.png) · [Chat hover](dark-1-hover.png) |
| Large, 1.2 | [Resting](light-1.2.png) · [Chat hover](light-1.2-hover.png) | [Resting](dark-1.2.png) · [Chat hover](dark-1.2-hover.png) |

[Measured horizontal geometry](geometry.tsv) records 87 element comparisons
per variant. All four variants met the 2 px tolerance. The largest difference
was 0.609 px at Standard Text Size and 1 px at Large. The table uses
Chromium bounding rectangles, GPUI paint bounds for columns and glyphs, and
AT-SPI hit boxes for native controls.

| Element | x from the sidebar edge | Width | Rust owner |
| --- | ---: | ---: | --- |
| Body and footer rows | 10 | 207 | `SIDEBAR_INSET`, `NavRow` |
| Top-level body icon and label | 31 / 57 | 18 / 152 | `NAV_GUTTER`, `ICON_GUTTER`, `NAV_LABEL_GAP` |
| Nested Connected Folder icon and label | 47 / 73 | 18 / 136 | `NAV_INDENT` |
| Connected Folder caret | 14 | 15 | `NAV_CARET_INSET`, `NAV_CARET_WIDTH` |
| Update and Settings icon and label | 17 / 43 | 18 / 166 | `NAV_FOOT_GUTTER` |
| Update dot | 22 | 8 | `UPDATE_DOT` |
| Standard and Connected Folder add buttons | 195 | 20 | `SectionHeader`, `HEADING_ACTION` |
| New Chat and Chat Actions | 191 | 24 | `SectionHeader`, `CHAT_HEADING_ACTION` |

0.4.1 uses the narrower leading gutter for its footer. Both footer rows use
that inset through the same `NavRow` as the scrolling rows. The caret sits in
an overlay inside the row. Pointer activation leaves the caret unboxed, and
keyboard focus draws an inset outline.

The driver confirmed visible labels, an invisible resting Chat Actions
glyph, the glyph on hover, an open menu from both the glyph and right-click,
and closing and reopening Field Studies through the caret. Chats shows its
chevron after its label. The Rust preview's Filter Chats action is an
icon-only command available on heading hover or keyboard focus.

## Reproduce

Use a debug build to record GPUI bounds. Run the two captures in sequence
and use the run directories printed by the harness.

```sh
cargo build --locked --offline -j 1 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
benchmarks/native/visual/run.sh --state sidebar --text-size standard
benchmarks/native/visual/run.sh --state sidebar --text-size large
/usr/bin/python3 -B benchmarks/native/visual/check_sidebar.py \
  "$STANDARD_RUN" "$LARGE_RUN" benchmarks/native/product-parity/design-system/sidebar
```

The Standard run's dark 0.4.1 preparation process timed out. Its subsequent
capture recorded the correct scale, selected folder, nested row, and all
three interaction checks. The final gate rechecked that capture along with
the other three variants. The Large run completed with its disposable
profile in a small temporary directory in memory after a host filesystem
stall. [Executable hashes](binaries.json)
