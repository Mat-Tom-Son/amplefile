# Linux window pilot

This probe times a real click on the first file after launching AmpleFile. It drives the installed Linux 0.4.1 release and the native Rust desktop on the same private Xvfb display. The endpoint requires the file's name and size to be visible in Info. The probe also samples their whole process families after selection.

## Recorded result

| December 7, 2026 · Linux | Installed 0.4.1 | Native Rust |
| --- | ---: | ---: |
| Launch to selected file and matching Info, median of 12 | 1,463.3 ms | 162.5 ms |
| Observed range | 1,165.7–1,952.0 ms | 151.2–183.1 ms |
| Whole-family PSS, median of six samples | 697.4 MiB | 102.2 MiB |
| Whole-family RSS, median of six samples | 1,338.7 MiB | 138.2 MiB |
| Processes at the first memory sample | 12 | 2 |

The Rust window reached the endpoint sooner in all 12 pairs. Its median was 88.9% lower. A Ryzen 5 PRO 7540U ran the paired launch test on Fedora 44 with Xvfb and lavapipe. The frozen executable and app.asar SHA-256 values are stored with the raw data. [Measurements](evidence/raw.json) · [Summary](evidence/summary.json) · [Released selection](evidence/released-selected.png) · [Native selection](evidence/rust-selected.png)

## Reproduce

Use Linux with Xvfb, xauth, xdotool, ImageMagick's `import`, Mesa's lavapipe Vulkan driver, the installed 0.4.1 RPM and release-mode `amplefile-desktop` and `amplefile-engine` binaries alongside one another. Set `VK_DRIVER_FILES` to the installed lavapipe ICD. Use an empty output directory for each run.

```sh
cargo build --locked --release --manifest-path benchmarks/native/window/Cargo.toml
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  xvfb-run -a -s '-screen 0 1440x900x24' \
  benchmarks/native/window/target/release/amplefile-window-pilot \
  /opt/AmpleFile/amplefile-desktop target/release/amplefile-desktop \
  /tmp/amplefile-window-results 12
```

To recalculate all the displayed figures, run `benchmarks/native/window/target/release/amplefile-window-pilot --summarize benchmarks/native/window/evidence/raw.json`.

The probe requires a dedicated Xvfb server. Run it with the wrapper above. It sends real keyboard and pointer input to the display it opens. It starts both apps with private HOME, XDG data, configuration, cache and runtime directories, no session bus, an explicit AmpleFile state root, the same PATH and no harness credentials.

## Workload and oracle

Each pair uses one real Connected Folder containing `Item-0001.txt` through `Item-1000.txt`. The first has 4,321 bytes, each other file has eight. Registration and portable identity follow the released storage format. Each side of each pair gets its own fresh profile and a discarded warmup. The warmup opens the folder, dismisses the release's first-run tour, selects the target and exercises the keyboard. The driver closes the app and terminates any surviving member of that private process family before measuring a new launch against the warmed profile. Installed binary and candidate alternate starting each pair. The filesystem cache stays warm. Both windows use 1280 × 800 pixels on a 1440 × 900 virtual X11 display, English labels, software graphics and dark appearance.

A monotonic clock starts immediately before spawning the application. The driver locates the mapped X window, sizes and focuses it, and reads the actual window pixels roughly every 8 ms. Once the third row's filename is visible, an XTEST pointer press and release targets the first row. The timer stops only when thresholded glyph shapes in the selected row, Info filename and Info size match the approved pixels for `Item-0001.txt` and `4.2 KB`. Each region requires a 97% intersection-over-union match on the foreground strokes. A different filename, a blank area, or an unpopulated inspector fails. No application-internal readiness marker or renderer automation API participates. After timing, Down must invalidate the target and Up must restore it. Reference screenshots and their four glyph masks are in `oracles/`. First measured screenshots and every raw observation are in `evidence/`.

The memory subset uses the first measured run of each variant. After 5 seconds it reads `/proc/<pid>/smaps_rollup` six times about one second apart. The process group, descendants and inherited per-run marker identify the application family, including a detached private Engine. Raw evidence lists each PID and its RSS and PSS contribution at each sample. RSS sums shared resident pages across processes. PSS apportions these pages among sharing processes.

## Interpretation

This is a process-cold, cache-warm virtual-display pilot. A physical display, Wayland, macOS, a machine reboot, indexed-idle parity and the scorecard's full duration remain separate qualifications. The short memory sample covers an open, unindexed Connected Folder with no harness running. Both binaries receive the same registered folder. The production release has features and background services that the native candidate has yet to implement, which affects memory and startup. The probe exercises the first three visible rows and a selection round trip. It does not verify reachability of every remaining row. Each raw observation records the machine load average before its unmeasured warmup.
