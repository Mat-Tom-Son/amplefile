# Desktop quality pass

Three alternating pairs at each folder size compared the formatted baseline
`8bc8c7b1` with the desktop through `7e57e07b`. Both dev builds used the same
Engine binary. The pilot used Openbox on a private 1440 × 900 Xvfb display with
lavapipe. All 12 windows displayed the selected filename and its Info size,
responded to 12 wheel inputs, and reached the final filename with End.

| Files | First visible rows, before → after | First row to selected Info, before → after | Wheel to changed filename pixels, before → after |
| ---: | ---: | ---: | ---: |
| 10,000 | 719.0 → 758.8 ms | 231.7 → 190.5 ms | 79.4 → 66.0 ms |
| 100,000 | 1,743.0 → 1,871.1 ms | 146.5 → 163.3 ms | 63.7 → 56.0 ms |

Wheel results are medians of the three launch medians. The pixel poll ran
every 8 ms, and the machine was also running qualification journeys.
One-minute load ranged from 6.05 to 8.70. The visible row refactor removes
the whole file entry clone and the Connected Folder scan from the paint path.
These timings establish the observed before and after behavior on this display.
[Trials and binary hashes](paired.json)

The historical masks timed out on both builds. The revised native mask came
from a baseline capture using `--capture-native-layout`. It uses the existing
crop geometry, 495 RGB-channel-sum threshold and 97% glyph overlap check.
OCR read the third filename, the selected filename and 4.2 KB before the
timed trials. [Shared masks](masks.json)

Build the [window pilot](../README.md) and use the same document reader and
display dependencies as the [large-folder run](../../large-folders/README.md).
Keep a sibling Engine beside each desktop executable.

```sh
export AMPLEFILE_WINDOW_ORACLE_FILE="$PWD/benchmarks/native/window/quality-desktop/masks.json"
benchmarks/native/window/run-with-window-manager.sh --compare-native-large-folders \
  "$baseline/amplefile-desktop" "$candidate/amplefile-desktop" "$evidence" 3
```
