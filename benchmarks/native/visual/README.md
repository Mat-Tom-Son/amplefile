# Linux visual parity harness

Run from a Linux checkout with the Rust desktop, Engine and CLI built together.
The 0.4.1 input is the extracted RPM's `opt/AmpleFile/amplefile-desktop`.
Keep its sibling `resources/` and `bin/` directories in place.

```sh
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli
benchmarks/native/visual/run.sh
```

The driver uses Openbox, Xvfb, xdotool, ImageMagick `import`, Node 24,
system Python with PyGObject, pyatspi and Pillow, and the AT-SPI services.
Set `VISUAL_RELEASE`, `VISUAL_RUST`, `VISUAL_OPENBOX`, `VISUAL_XDOTOOL`
or `VISUAL_NODE` when these inputs live elsewhere. The defaults use the
adjacent lane's extracted 0.4.1 RPM and its private tools if the latter
are unavailable on PATH. No system installation is needed for that setup.
Use the checkout's existing linker environment when building on Fedora.
The baseline uses the debug desktop with the Rust development identity.

- A full run exercises the states in `run.sh --help` in dark and light at
  1440 × 900, 96 DPI and Standard Text Size. The file window is maximized by the same EWMH
  request. Settings, dialogs and the Agent retain the bounds picked by the
  app. Each uses Inter for interface text and the Original palette with a
  standard text size. Reduce Motion is set so frames measure settled layout.
- The cold session supplies only the appearance choice and disposable sample
  folder. This preserves the first-launch tour. The seeded sessions use 0.4.1's
  registry, Chat, History and placement writers through the identity lane's
  TypeScript loader. Chromium writes its own renderer preferences and the
  fixture carries the corresponding Rust development-profile records. Both
  apps start from copies of the same seed at the same absolute fixture path.
- The fixture includes Research Atlas and its nested Field Studies Connected
  Folder, Project Notes as a Standard Folder, four long-titled Chats and a
  History checkpoint. A local Pi protocol peer exposes the saved Field Notes
  Model, returns three requests and a Weekly Tidy-Up suggestion, and emits
  a work step and question in the existing Worker Chat. A local npm advisory
  offers a Pi update. The peer does not use vendor sign-in, keys or real models.
- The process supervisor reaps the desktop, detached Engine, private X server,
  window manager and buses. D-Bus activation on this session excludes the
  host's desktop services. The separate AT-SPI bus is explicit. The driver
  uses a short Chromium temporary socket path and leaves sandboxing enabled.

Use `--theme dark --state folder-tabs` for a focused run. Repeat
`--state` to include several states. Use `--text-size large` or `--text-scale 1.2`
to compare Large Text Size. Use `--evidence-dir PATH` to retain masked image
pairs, overlays and geometry tables. Use `--measure-chat` to record released Chat styles. Use `--replay target/visual/run-…`
to compare saved captures again. Add `--publish` to write the complete
matrix into [report.md](report.md) and [evidence/](evidence/).

Use `--state best-matches` to compare the ranked section with Smart Search
enabled on the synthetic Connected Folder. Other focused runs use the
default Smart Search setup.

`--state tour` captures the welcome from Settings → About. `--state tour-intro`
advances through Start Tour and checks the Connect Any Folder card.
`--state tour-model` advances to AI Agent Apps with a Connected Folder present.
`--state tooltip` keeps the pointer on the Action control during capture.
`--state path-completions` enters a partial path and waits for its completion.
The `folder-menu`, `drive-menu`, `chat-menu` and `notice` states open the menus
or copy the path through the visible commands.

The focused `--state sidebar` run opens Research Atlas and checks sidebar,
toolbar, and Info positions and widths with a 2 px tolerance. It uses
Chromium layout bounds, GPUI paint bounds for icon and label columns, and
AT-SPI bounds for native controls. The sidebar heading checks also compare
the resolved font weight and color and the bottom of the painted text.
Build the Rust candidate in the default debug profile to collect the GPUI
bounds. Pass `--text-size large` for the 1.2 scale. The driver also checks that
Chat Actions appears on hover, opens by click and right-click, and that the
Connected Folder caret closes and reopens the nested rows.
[Paired captures and measurement scope](../product-parity/design-system/glyphs/README.md)

The Search, file table, Custom Color and saved Chat states also assert
keyboard behavior and actions through AT-SPI.
[Focused command and paired screenshots](missing-features-2.md)

## Read the results

The run path printed on startup contains original screenshots, complete
AT-SPI JSON, action diagnostics, portable image pairs, overlays, geometry
tables and the summary. Published PNGs use two-thirds resolution and an
indexed palette. The pink overlay marks RGB differences on a dimmed release
image. Original pixels drive the **Same Pixels** percentage. Text and pixels
that expose the local UNIX account are masked in the published evidence.
When a dialog hides the underlying AT-SPI tree, the published image also
masks the Info value column behind it.

Geometry uses the bounding box reported by AT-SPI in screen pixels. For
example, a control's box can extend beyond a clipped container. AT-SPI can
report showing elements under an overlapping window. The pixel overlay
captures that overlap. The raw tree
retains text, all font runs returned by AT-SPI, roles, selected and focused
state, and node paths. Font sizes in the table are in points where available.
The Rust AccessKit bridge does not expose the interface font size on the
controls sampled in this baseline. A blank font cell records the missing
measurement.

Elements pair by AT-SPI role and name after Unicode and whitespace
normalization. Shared Sidebar and Path landmarks keep similarly named
controls in their own regions. Static labels can use their Text when the name
is empty.
Within a repeated role/name group, the assignment minimizes the sum of
absolute box deltas and uses tree order to break ties. Role changes therefore
appear as two one-sided rows. An unnamed structural box has no cross-app
identity. Unmapped windows are excluded, including the release's preloaded
Agent popover. The match score counts named pairs within tolerance over all
named visible rows after pairing. Geometry and pixel comparisons together
show differences in painted controls and accessibility exposure.

Edit [tolerances.json](tolerances.json) or pass `--tolerances PATH`.
Selectors are case-sensitive shell globs over theme, state, role and name.
The supplied rule gates all named elements. A selected one-sided element
also fails. Exit 0 means every selected element meets tolerance, exit 1
means differences were measured, and exit 2 means a capture was incomplete
or a driver failed. A complete run publishes evidence even when differences
violate tolerance. An incomplete run leaves its completed evidence under
`target/visual`.

```sh
/usr/bin/python3 -B benchmarks/native/visual/test_compare.py
```
