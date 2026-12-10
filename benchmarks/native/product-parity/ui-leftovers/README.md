# File-window UI follow-up

The Rust file window uses the shared UI geometry for History, panel search,
window chrome, controls, the Linux chooser, transfers, jobs, and file artwork.
The geometry ratchet has 36 calls across four Chat and Motion files after
integrating the Chat lane.

The paired runs use the cached Linux 0.4.1 RPM and synthetic Research Atlas
and Project Notes folders. The paired captures show 0.4.1 on the left and
Rust on the right. The driver redacts local account data and absolute
completion paths. The Dark Go to Folder well is `#19191C` in both raw captures.
The earlier published comparison sampled outside the list during redaction.

The 0.4.1 Pi status uses `#1E9E4A` in Light mode. Rust uses accent blue for
Ready as specified for this lane. The title bar and Info headings use the
released semibold weight. [Inter license](../../../../crates/amplefile-desktop/assets/Inter-OFL.txt)

## Reproduce the captures

Build the desktop, Engine, CLI and gallery with the repository's linker
environment. Use the existing read-only visual-tool cache.

```sh
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example gallery
visual_tools=/home/mat/Documents/Dev/amplefile-rust-lanes/tools/visual-tools
export VISUAL_RELEASE="$visual_tools/reference/opt/AmpleFile/amplefile-desktop"
export VISUAL_OPENBOX="$visual_tools/openbox" VISUAL_XDOTOOL="$visual_tools/xdotool"
export GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local

for scale in 1.0 1.2; do
  for theme in light dark; do
    states=(--state first-launch --state history --state custom-color
            --state info-connected --state settings-ai-providers --state go-to-folder
            --state list-selection --state icons-selection)
    if [[ "$theme" == light ]]; then
      states+=(--state trash --state tour)
      if [[ "$scale" == 1.2 ]]; then states+=(--state settings-file-manager); fi
    fi
    benchmarks/native/visual/run.sh --theme "$theme" --text-scale "$scale" \
      "${states[@]}" --evidence-dir "$PWD/target/leftovers-evidence/$scale/$theme"
  done
done
```

Pass the four resulting `target/visual/run-…` directories to
[check-captures.py](check-captures.py) with system Python. The focused check
uses the raw pixels and AT-SPI bounds. The full visual driver also reports
geometry differences across the surrounding windows and both accessibility
trees.

The four focused checks passed using these raw captures. The complete
window comparison still flags differences in the surrounding window and
accessibility tree.

| Text size and theme | Capture | Full-window violations |
| --- | --- | ---: |
| 1.0 Light | `run-8gz7p0xt` | 791 |
| 1.0 Dark | `run-_4drp_h1` | 615 |
| 1.2 Light | `run-60ee1gnz` | 832 |
| 1.2 Dark | `run-ei0y3a66` | 612 |

The Rust Development executable that produced the pairs has SHA-256
`8afe61918e188d964dd0b33f9e6a041b81cef70bccbafb58121d4c5d70d69c23`.
The File Manager page shows its development-specific description.

The bundled static semibold face is derived from Inter 4.001 with the weight
axis pinned to 600 using HarfBuzz 14.1.0. [Generator](instantiate-semibold.py)

| Asset | SHA-256 |
| --- | --- |
| `InterVariable.ttf` | `e0b3169d56d1906ceb1d5fa8a780be33fc2d1b8e8adb1fc424d6a08bae059b69` |
| `Inter-Semibold.ttf` | `8fb10da56d58586116e838a3195f7af524c179faed6c47c2d2300a32a3b5bc8a` |

## Paired captures

37 PNGs. The largest is 143,749 bytes.

| State | Light 1.0 | Dark 1.0 | Light 1.2 | Dark 1.2 |
| --- | --- | --- | --- | --- |
| First Launch | [Pair](pairs/1.0/light/first-launch-pair.png) | [Pair](pairs/1.0/dark/first-launch-pair.png) | [Pair](pairs/1.2/light/first-launch-pair.png) | [Pair](pairs/1.2/dark/first-launch-pair.png) |
| Guided Tour | [Pair](pairs/1.0/light/tour-pair.png) | — | [Pair](pairs/1.2/light/tour-pair.png) | — |
| History | [Pair](pairs/1.0/light/history-pair.png) | [Pair](pairs/1.0/dark/history-pair.png) | [Pair](pairs/1.2/light/history-pair.png) | [Pair](pairs/1.2/dark/history-pair.png) |
| Connected Folder Info | [Pair](pairs/1.0/light/info-connected-pair.png) | [Pair](pairs/1.0/dark/info-connected-pair.png) | [Pair](pairs/1.2/light/info-connected-pair.png) | [Pair](pairs/1.2/dark/info-connected-pair.png) |
| Customize Connected Folder | [Pair](pairs/1.0/light/customize-pair.png) | [Pair](pairs/1.0/dark/customize-pair.png) | [Pair](pairs/1.2/light/customize-pair.png) | [Pair](pairs/1.2/dark/customize-pair.png) |
| AI Providers | [Pair](pairs/1.0/light/settings-ai-providers-pair.png) | [Pair](pairs/1.0/dark/settings-ai-providers-pair.png) | [Pair](pairs/1.2/light/settings-ai-providers-pair.png) | [Pair](pairs/1.2/dark/settings-ai-providers-pair.png) |
| File Manager | — | — | [Pair](pairs/1.2/light/settings-file-manager-pair.png) | — |
| Trash | [Pair](pairs/1.0/light/trash-pair.png) | — | [Pair](pairs/1.2/light/trash-pair.png) | — |
| Go to Folder | [Pair](pairs/1.0/light/go-to-folder-pair.png) | [Pair](pairs/1.0/dark/go-to-folder-pair.png) | [Pair](pairs/1.2/light/go-to-folder-pair.png) | [Pair](pairs/1.2/dark/go-to-folder-pair.png) |
| List Selection | [Pair](pairs/1.0/light/list-selection-pair.png) | [Pair](pairs/1.0/dark/list-selection-pair.png) | [Pair](pairs/1.2/light/list-selection-pair.png) | [Pair](pairs/1.2/dark/list-selection-pair.png) |
| Icons Selection | [Pair](pairs/1.0/light/icons-selection-pair.png) | [Pair](pairs/1.0/dark/icons-selection-pair.png) | [Pair](pairs/1.2/light/icons-selection-pair.png) | [Pair](pairs/1.2/dark/icons-selection-pair.png) |

## Integrated verification

Merge `8eec40ad` includes `codex/rust-rebuild` at `5e6f60ca`. The focused
pixel checks passed again for Light 1.2 in `run-nrdxtvhb` and Dark 1.0 in
`run-odl56m1y`. The integrated Rust desktop SHA-256 is
`f29f6ed2edb1bef21b60f0d95b5f121f7f81a1329aa71de1431646b13116d2a0`.

The `window`, `dialogs`, `domain-controls`, and `chooser` AT-SPI walks
passed against the merged build. The workspace suite passed with
`CARGO_PROFILE_TEST_DEBUG` unset and the pinned Reader models available in
the read-only cache. The Engine protocol harness was 95,311,744 bytes.
