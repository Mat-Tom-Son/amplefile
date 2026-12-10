# Folder artwork, Chat actions and Info composer

Each pair uses the same Research Atlas fixture in a private 1440 × 900
window. Linux 0.4.1 is on the left. All eight sides are fresh captures,
including the Dark 1.2 hover. [Executable hashes](provenance.json)

| Theme and text scale | Sidebar | Chat hover | Glyphs at 2× | Info |
| --- | --- | --- | --- | --- |
| Light, 1.0 | [Pair](light-1.png) | [Pair](light-1-hover.png) | [Pair](light-1-glyphs.png) | [Pair](light-1-info.png) |
| Light, 1.2 | [Pair](light-1.2.png) | [Pair](light-1.2-hover.png) | [Pair](light-1.2-glyphs.png) | [Pair](light-1.2-info.png) |
| Dark, 1.0 | [Pair](dark-1.png) | [Pair](dark-1-hover.png) | [Pair](dark-1-glyphs.png) | [Pair](dark-1-info.png) |
| Dark, 1.2 | [Pair](dark-1.2.png) | [Pair](dark-1.2-hover.png) | [Pair](dark-1.2-glyphs.png) | [Pair](dark-1.2-info.png) |

The release draws its filled folder artwork with `.fm-ic-folder` and
the `::before` and `::after` layers. At both text sizes, the Chromium
styles and the solid Rust screenshot pixels gave the same fills in
Light and Dark. The tab uses 80% of the folder's base color in sRGB and
the body uses 62%, with white making up the rest. The front has the
release's thin, 35% white highlight. The ordinary filled folder uses
`#4a9de6` and `#62b3f4` with the default accent. Project Notes shows the
released 16 px outline in the sidebar. [Computed layers and fills](folder-artwork.json)

| Folder | Base | Tab | Body |
| --- | --- | --- | --- |
| Research Atlas and its Chats | `#0e7490` | `#3e90a6` | `#6aa9ba` |
| Field Studies and its Chats | `#0d74ce` | `#3d90d8` | `#69a9e1` |

The Chat label ends 4 px before the action when hovered or focused.
The driver moves the pointer away, confirms the resting label expands,
and then focuses the row through AT-SPI to check the keyboard state.
Opening the menu by click and right-click passed in all four runs.

The Info composer controls match absolute screen y at both scales.
The largest absolute y difference elsewhere in Info is 1.625 px at 1.0
and 1.969 px at 1.2. The complete comparison passed 110 of 113 per run.
The three toolbar controls displaced by the deferred Browser capsule
are the remaining differences beyond 2 px.
[Geometry](geometry.tsv), [Visual measurements](visual-metrics.json), [Pixel samples](ink.tsv)

[Baseline and branch results](regression-matrix.md)
