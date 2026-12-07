# Sustained file scrolling and folder tabs

The driver opens a 10,000-entry Connected Folder in a 1280×800 window. It identifies the first three filenames, clicks the first row, and checks the selected filename and 4.2 KB size in Info. A second X connection injects 600 discrete wheel events over 10 seconds. An external 2 ms poll records each time at least 65 pixels change in the filename strokes, away from the pointer. The raw data records every injection and every observed change, including the longest interval between polls. Changes can arrive between polls and a compositor can present the same image twice.

Each session then opens a second tab at a different folder, selects Cobalt.txt there, and leaves the first tab showing different scrolled rows with Item-0001.txt selected. OCR checks filenames and each Info pane before their glyphs become the targets. Each of 20 real Ctrl+Tab events must restore both its original filename region and selected Info region. The output includes screenshots of the scrolled view and both calibrated tab states. The tab switch timer ends when both regions match.

Two balanced pairs on the Radeon rendered 600 wheel inputs per session. The median interval between visible filename changes was 16.64 ms for the release and 16.65 ms for Rust. The p95 was 21.48 and 19.06 ms, with 0.51% and 1.10% of observed intervals above 25 ms. The process families occupied the AMD graphics engine for a mean 563 ms and 849 ms per ten-second scroll. Each app restored both the folder and selected Info item on all 40 tab switches. Median shortcut-to-restored-content time was 238.98 and 18.24 ms, with p95 372.60 and 22.41 ms. This is a private hardware-rendered 60 Hz output. Four sessions do not estimate physical display latency or power consumption. [Individual observations](hardware/raw.json) · [Summary](hardware/summary.json)

An earlier matched GPU pair and a later reversed-order attempt are retained. Two release warmups in the latter failed to dismiss the onboarding tour, while the corresponding native sessions produced 594 and 597 distinct changes. [Initial completed pair](hardware/completed-pair.json) · [Initial statistics](hardware/completed-summary.json) · [Warmup failures](hardware/hover-variant-run.json)

The software-rendered run overlapped development and packaging. Its longest external poll exceeded one nominal refresh interval in both applications. Two preparatory captures independently found the correct selected title in Info, while OCR missed the single blue selected row. The final driver isolates the actual filename strokes in that row before OCR. [Software-rendered results](developer-load/summary.json) · [First calibration attempt](initial-oracle-failure.json) · [Second calibration attempt](crop-only-failure.json)

The GPU wrapper launches a private headless Sway process in the local acceptance container with one render node and no network, input devices or user-session sockets. A rootful Xwayland server and Openbox use one 1440×900 output. The driver verifies the private Xauthority and Xwayland process before accepting input. It records DRI3, XTEST, Mesa's GL renderer, and graphics-engine nanoseconds for the application family's own DRM clients before and after scrolling. This measures GPU rendering to a nested output. Display scanout, physical input latency and screen-reader behavior have separate checks. [Environment and executable inputs](hardware/environment.json)

Run on Linux with rootless Podman, the repository's local wlroots acceptance image, Mesa GLX, Xwayland, xdotool, Openbox, ImageMagick and the native document reader. Point TMPDIR at a filesystem with space for the private profiles. Set the installed Vulkan ICD and reader path for the host.

~~~sh
cargo build --locked --release --manifest-path benchmarks/native/window/Cargo.toml --bin amplefile-window-pilot
export TMPDIR=/dev/shm
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/radeon_icd.x86_64.json
export AMPLEFILE_BENCH_DOCUMENT_READER=/path/to/amplefile-document-reader
export AMPLEFILE_WINDOW_ORACLE_FILE=benchmarks/native/window/frames/hardware/masks.json
benchmarks/native/window/run-with-private-gpu.sh --frames \
  /opt/AmpleFile/amplefile-desktop /path/to/frozen/amplefile-desktop /path/to/new-output 2
benchmarks/native/window/target/release/amplefile-window-pilot \
  --summarize-frames /path/to/new-output/raw.json
~~~

Glyph masks belong to their captured layout and renderer. The hardware run uses the same crop geometry and 97% intersection-over-union requirement as the software comparison. Each original calibration screenshot must show the selected filename in Info. The initial GPU session includes a release warmup whose tour appeared after the attempted dismissal. Its screenshot identified both buttons. The driver now waits for those actual pixels before dismissing the tour in untimed warmups. [Initial GPU sessions](hardware/first-run.json) · [Captured first-run tour](hardware/first-run-tour.png)

The two tour captures show the Skip control with and without pointer hover. Its glyph and the blue Start Tour button identify the dialog in either state. The timed file and Info checks keep their original thresholds. [Unhovered tour](hardware/hover-variant-tour.png)
