# Final UI Parity

The reference is the extracted Linux 0.4.1 RPM at source tag `linux-0.4.1`.
Each pair shows 0.4.1 on the left and Rust on the right. The visual driver
used a 1440 × 900 Xvfb display, Openbox, a private session bus, and synthetic
profiles. The 1.0 and 1.2 columns use Standard and Large Text Size.
The 20 PNG pairs are 1920 × 600 after export. The largest is 98,179 bytes.

| State | Dark 1.0 | Light 1.0 | Dark 1.2 | Light 1.2 |
| --- | --- | --- | --- | --- |
| Settings Search | [Pair](evidence/1.0/dark/settings-search-pair.png) | [Pair](evidence/1.0/light/settings-search-pair.png) | [Pair](evidence/1.2/dark/settings-search-pair.png) | [Pair](evidence/1.2/light/settings-search-pair.png) |
| Worker Chat | [Pair](evidence/1.0/dark/worker-chat-pair.png) | [Pair](evidence/1.0/light/worker-chat-pair.png) | [Pair](evidence/1.2/dark/worker-chat-pair.png) | [Pair](evidence/1.2/light/worker-chat-pair.png) |
| Older Chat | [Pair](evidence/1.0/dark/older-chat-pair.png) | [Pair](evidence/1.0/light/older-chat-pair.png) | [Pair](evidence/1.2/dark/older-chat-pair.png) | [Pair](evidence/1.2/light/older-chat-pair.png) |
| Model Picker | [Pair](evidence/1.0/dark/model-picker-pair.png) | [Pair](evidence/1.0/light/model-picker-pair.png) | [Pair](evidence/1.2/dark/model-picker-pair.png) | [Pair](evidence/1.2/light/model-picker-pair.png) |
| Icons Selection | [Pair](evidence/1.0/dark/icons-selection-pair.png) | [Pair](evidence/1.0/light/icons-selection-pair.png) | [Pair](evidence/1.2/dark/icons-selection-pair.png) | [Pair](evidence/1.2/light/icons-selection-pair.png) |

## Findings

### Settings Search

**Closed.** Commits `328aa69d` and `0e8a71a7` requalify the Search pane
connected to FE-SET-020 through FE-SET-024. The released
`SearchSettingsPane` renders the Connected Folder heading above
`IndexStatusRow`. Rust now uses the shared Settings heading, card, and
compact link button to give the folder the same layout. The paired walk
checks the single status line and activates Details and Hide Details.
Research Atlas and Details stay within 2 px of the released bounds at
both text sizes. Commit `d765e1a5` updates the AT-SPI walk to check the
sibling heading and landmark during Search recovery.
[Search Settings](../../../../crates/amplefile-desktop/src/settings_search.rs)

### Worker Chat

**Closed.** Commit `1800c14b` requalifies FE-PANEL-069 and FE-PANEL-074.
0.4.1 reverses the metadata under a person's bubble and right-aligns it.
Assistant messages have 6 px vertical and 2 px horizontal insets inside
the transcript rhythm. A live question adds the request section's 12 px
vertical padding around the card. Rust follows those rules and reserves
the 10 px transcript gutter when the compact transcript overflows.

The live reply originally wrapped to a third line when a trailing space
exceeded the available width. The recorded GPUI patch keeps the preceding
word on the line when it fits. Across the four theme and size combinations,
all 28 Copy Message buttons match the release x coordinate. Their y delta
ranges from 0 to 2 px. The live question border shares the release's x
coordinate and painted y range in every combination. The AT-SPI bounds
of the two choice buttons, Send Answer, and Stop Worker are within 2 px.
The paired journeys exercise Copy Message feedback, saved tools, written
answers, and choice answers. [Worker transcript](../../../../crates/amplefile-desktop/src/chat_views/transcript.rs)
[GPUI patch](../../../../vendor/gpui/patches/chat-32-trailing-space-wrap.patch)

The Context popover itself measures 3 px shorter at Large Text Size.
[Context layout](../../../../crates/amplefile-desktop/src/models/composer.rs#L646)

### Model Picker

**Blocked within the backend scope.** Commit `6e5323d7` checks the saved
selection. The picker opens with Field Notes
Model selected in both builds. The missing Pi default option and Pi heading
shift that row down by 60 px at 1.0 and 66 px at 1.2.

The 0.4.1 RPM's bundled Engine 0.1.13 declares `PI_DEFAULT_MODEL` in
`resources/engine/server-CjQAoskY.mjs` at line 70107 and joins it to Pi's
discovered inventory. Its slug is `default` and it has no sub-provider.
`src/local/engine/harness-choices.ts` projects that snapshot. The composer
groups Pi default under Pi, alongside the inventory's Pi · fixture group.
The released Engine lets Pi resolve the model when that option is chosen.
Rust's catalog projects Pi's RPC inventory, and its launch paths pass a
selected model explicitly. A selectable Pi default requires the Engine
catalog and launch paths to support that choice. The backend crate diff is
empty. FE-SET-151 covers the related picker semantics. [Rust catalog](../../../../crates/amplefile-engine/src/catalog.rs)
[Pi launch](../../../../crates/amplefile-engine/src/process.rs)

### Listing Details

**Closed.** Commit `2a312cfb` requalifies FE-WIN-027. The baseline walk
reported the tile selected. Its second text line extended sideways and
the selected caption had zero text pixels in the expansion crop. GPUI's
wrap cache does not include the line clamp in its key. The unselected
caption requested a two-line layout and the selected caption reused that
layout with the rest of the filename on the second line. Both states now
shape the full wrap. The unselected painter uses two lines and adds the
ellipsis. The selected painter expands and remains clipped to the file
viewport. The walk also checks selection semantics, the path-bar clip, and
thumbnail reuse after Quit. [Caption layout](../../../../crates/amplefile-desktop/src/ui/ellipsis.rs)
[AT-SPI regression](../../accessibility/parity.py)

## Reproduce the visual checks

The [visual driver](../../visual/README.md) describes the disposable
profiles and tool overrides. Point `VISUAL_RELEASE` at the extracted RPM's
desktop binary and `VISUAL_OPENBOX` and `VISUAL_XDOTOOL` at the shared
tools. Use `target/debug/amplefile-desktop` for Rust.

```sh
for scale in 1.0 1.2; do
    benchmarks/native/visual/run.sh --text-scale "$scale" --measure-chat \
        --state settings-search --state worker-chat --state older-chat \
        --state context-control --state model-picker --state icons-selection \
        --tolerances benchmarks/native/product-parity/final-ui-polish/tolerances.json \
        --evidence-dir "target/final-ui-polish/evidence-$scale"
done
```

The focused geometry gate passed with zero violations at both text sizes.
The paired width and y-coordinate checks use the raw screen pixels and
AT-SPI boxes before image compression. [Geometry tolerances](tolerances.json)

## Qualification commands

The AT-SPI sweep used `AMPLEFILE_WINDOW_CPU_SAMPLER=$PWD/target/debug/profile_journey`
to include both caret walks, `AMPLEFILE_ATSPI_STARTUP_ATTEMPTS=3`, and
`GVFS_DISABLE_FUSE=1` with `GIO_USE_VFS=local`. The workspace tests ran
with disposable Home and XDG directories and a private session bus.

```sh
cargo fmt --all --check
python3 -I scripts/check-ui-geometry.py
python3 -I scripts/check-gpui-vendor.py
node scripts/check-repository.mjs
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --locked --offline -j 2 --all-targets --workspace -- -D warnings
unset CARGO_PROFILE_TEST_DEBUG
dbus-run-session -- cargo test --locked --offline -j 2 --no-fail-fast --workspace
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all
benchmarks/native/run-all-journeys.sh settings-native-index
benchmarks/native/run-all-journeys.sh worker-chat-native
benchmarks/native/run-all-journeys.sh window-file-navigation
benchmarks/native/run-all-journeys.sh window-long-chat
benchmarks/native/run-all-journeys.sh window-questions-accessible
/usr/bin/python3 -B benchmarks/native/visual/test_compare.py
```

## Results

The lane merged `codex/rust-rebuild` at `1abe62e9` in `cd76382f`.
The workspace check, strict Clippy, formatting, repository check, and
GPUI vendor check passed. The geometry check reported **0 legacy calls
across 0 files**. The workspace test exited 0, with 667 passes and 21
ignored tests in the libtest summaries and 34 successful protocol
harness checks. The isolated test build used the read-only Reader model
cache via `AMPLEFILE_READER_MODEL_CACHE` after the first attempt could
not find those assets under the disposable cache directory.

Settings Native Index, File Navigation, Long Chat, and Accessible
Questions passed on the merged build. File Navigation uses Tesseract's
TSV output. The lane-local wrapper supplies
`-c tessedit_create_tsv=1` because the extracted tool lacks the
`tsv` config file. The visual comparator's seven unit tests passed.

The standalone `worker-chat-native` journey timed out locating its
1280 × 800 Workshop window, the same startup failure recorded in the
Chat lane. The paired Worker Chat, Long Chat, and Accessible Questions
journeys completed on the merged build.
[Standalone startup probe](../worker-chat/run.py#L161)
[Earlier Chat qualification](../ui-chat/README.md)

The final aggregate exited 0 with **27 of 27 AT-SPI walks passing** on
the merged desktop and Engine. This includes **Listing Details**, Settings
Controls, Trash Show, and both caret walks. The pre-merge sweep caught the
obsolete Settings card lookup and an Engine startup timeout in Trash Show.
The first merged aggregate was interrupted after 11 passes. The other 16
walks passed in focused sessions before the final aggregate completed.

The worktree finished clean with zero mounts under the lane path.

The merged desktop executable used for the visual and AT-SPI checks
has SHA-256
`deecff597729211767b40e77eb7c5c9c6e1ccbdd65e7360f06239e8f77a31297`.
