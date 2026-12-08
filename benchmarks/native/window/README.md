# Linux window pilot

This probe times a real click on the first file after launching AmpleFile. It drives the installed Linux 0.4.1 release and the native Rust desktop on the same private Xvfb display. The endpoint requires the file's name and size to be visible in Info. The probe also samples their whole process families after selection.

## Five desktop workflows

The file manager, Agent, archives, folder watch and long Chat passed on one frozen Linux build. Each test started a separate private profile, sent keyboard and pointer input to a native window and checked visible output or effects on disk. The interaction fixture spoke the harness protocol locally. [Assertions, executable hashes and screenshot hashes](journeys/receipt.json)

| Workflow | Observed result |
| --- | --- |
| Files, Worker and Agent | Created and renamed files, used copy/cut/paste and Trash/Put Back, opened image and PDF previews, switched tabs, restored two windows and answered a live harness question. An accepted reply survived closing the last window. [Live question](journeys/question.png) |
| Linux system tray | A private StatusNotifierWatcher activated the Agent after the last window closed. [Agent overview](journeys/tray-overview.png) |
| Archives | Compressed and extracted real files, chose Keep Both, verified both copies and stopped a streaming archive without leaving partial output. [Archive progress](journeys/archive-progress.png) |
| External file changes | Two open windows followed external create, edit and rename events and a new folder created in the other window. The selected image retained its selection and showed its new preview. |
| 2,000-message Chat | Drag-selected and copied the exact last message text, went to the first message and copied it, then returned to the last message and copied it again. [Latest messages](journeys/long-chat-latest.png) |

To collect the same evidence on Linux, build the three program binaries and the smoke example into one directory. Keep those binaries fixed until the collector finishes. Its hashes are checked before and after collection. The recorder needs Xvfb, xdotool, ImageMagick, Mesa lavapipe, a private X11 window manager and a D-Bus session launcher. On machines without Openbox, the [serial journey runner](../run-all-journeys.sh) builds its local fixture window manager when the libX11 development files are available.

```sh
cargo build --locked -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
cargo run --locked --release --manifest-path benchmarks/native/window/Cargo.toml \
  --bin record_journeys -- target/debug /tmp/amplefile-new-journey-evidence
```

## File transfers with GNOME Files

The Linux clipboard checks launch the native package and Nautilus on an isolated display. Use a new evidence directory for each command. The Wayland driver starts a private niri compositor inside Xvfb. It requires niri, wtype, wl-paste, xdotool, Nautilus, jq, Xvfb, ImageMagick and a session D-Bus. It exchanges a directory and a filename containing spaces, Unicode, a percent sign and a hash. It checks the sources and destinations against untouched copies, then confirms Keep Both with a cut from Nautilus. The X11 driver uses Xvfb, GTK 3, PyGObject, ImageMagick, xdotool, Nautilus and a session D-Bus. Run it through `run-all-journeys.sh clipboard-x11` to select the local EWMH window manager when Openbox is unavailable.

```sh
benchmarks/native/window/qualify-wayland-clipboard.sh "$bundle" "$evidence/wayland"
python3 benchmarks/native/window/clipboard/nautilus-x11.py "$bundle/amplefile-desktop" "$evidence/x11"
```

## File-window dialog motion

The dialog pilot opens Go to Folder, Rename Chat and Delete Chat with real keyboard and pointer input. It samples the panel edge and backdrop every 5 ms in light and dark mode. With Reduce Motion enabled, the first changed sample must match the settled dialog. With system motion enabled on the private display, at least one intermediate paint must appear. Escape, clicking outside a sheet, cancelling a destructive confirmation and returning to folder navigation are checked against the original pixels and the disposable Chat transcript.

The packaged Linux build showed no intermediate paint in eight reduced-motion dialog openings. All eight normal openings showed intermediate paints. A separate test-only window opened a confirmation over Go to Folder and verified that Escape restored the underlying input. [Paint samples, executable hashes and prior-build comparison](dialog-motion.json)

Build the pilot and run it against a local bundle containing the desktop and engine executables. The JSON records the desktop hash, sample times, pixel hashes and interaction results.

```sh
cargo build --locked --release --manifest-path benchmarks/native/window/Cargo.toml --bin amplefile-window-pilot
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  benchmarks/native/window/run-with-window-manager.sh --dialog-motion "$bundle/amplefile-desktop" \
  > /tmp/amplefile-dialog-motion.json
```

## Durable questions across windows

Two restored windows showed the same Worker Chat while a real local harness protocol fixture held its turn open. Both displayed a durable person question. Clicking **Choose Amber** in the second window recorded that exact answer and removed the other window's answer controls. Reads for the Agent and a different Chat stayed empty. The answer remained queued until the Worker settled and exactly one continuation followed. The probe checked both painted controls and persisted request records. [Assertions and verified hashes](person-questions/receipt.json) · [Before answering](person-questions/durable-question-2.png) · [Other window after answering](person-questions/after-answer-other-window.png)

Use `record_journeys BUILD_DIRECTORY EMPTY_OUTPUT --questions-only` for this focused test. Set `AMPLEFILE_PILOT_OPENBOX` if Openbox is outside PATH. The recorder's default run now includes both the original five workflows and this two-window question.

The [AT-SPI question receipt](person-questions/accessible/receipt.json) exercises two labeled answer fields in separate windows. It activates the actual native input through AT-SPI Component focus, types a free-text answer on the virtual keyboard, presses Return and checks the single queued continuation.

## Native window with file operations, accessibility and folder observation

| December 7, 2026 · 12 paired launches | Installed 0.4.1 | Native Rust |
| --- | ---: | ---: |
| Launch to selected file and matching Info, median | 1,439.7 ms | 178.7 ms |
| Observed range | 1,329.9–2,996.4 ms | 162.6–534.6 ms |
| Whole-family PSS, six-sample median | 756.3 MiB | 115.7 MiB |
| Whole-family RSS, six-sample median | 1,329.3 MiB | 154.3 MiB |
| Processes at first memory sample | 12 | 2 |

The native window reached the visible selection endpoint sooner in all 12 pairs. Its median was 87.6% lower. Openbox managed focus and presentation in the private X11 session. The driver checked each client's process ID, actual size and focus before using the visible filename and size oracle. This frozen build includes the native folder watcher, archive operations, accessibility adapter and expanded Settings. Work on long-Chat rendering followed this build. [Raw observations and binary hashes](evidence-managed/raw.json) · [Summary](evidence-managed/summary.json) · [Released selection](evidence-managed/released-selected.png) · [Native selection](evidence-managed/rust-selected.png)

Previous attempts with a bare X server intermittently produced a black, unfocused window. An early managed trial also timed out on selection. Those attempts prompted explicit foreground-client, PID and geometry checks and are excluded from these figures.

## Wheel response in large folders

The original paired run found slower first-pixel wheel response in GPUI and roughly half the distance per discrete wheel detent. The X11 file list now uses the released 120-pixel step for a conventional wheel detent. Continuous scroll and other platforms retain their platform handling. [10,000- and 100,000-file qualification](../large-folders/README.md)

A follow-up with one paired launch per size and 12 wheel events per launch placed both windows at the same filename region after 12 detents. Both reached the final row with End. Under concurrent compilation and other testing, median wheel-to-visible-filename change was 17.2 ms released and 38.6 ms native with 10,000 files, and 26.8 ms and 92.5 ms with 100,000 files. The receipt includes per-trial system load. This run verifies the distance correction and leaves the latency regression open. [Raw events and hashes](wheel/raw.json) · [Released after 12 detents](wheel/released-after-12.png) · [Native after 12 detents](wheel/native-after-12.png)

For this frozen native build, the driver captured and inspected the actual selected filename and Info pixels before registration of its revised masks. It used the same crop coordinates and 97% glyph intersection-over-union threshold as the earlier probe. To repeat, set `AMPLEFILE_WINDOW_ORACLE_FILE=benchmarks/native/window/wheel/masks.json` and follow the large-folder instructions. `--capture-native-layout NATIVE_BINARY OUTPUT_PNG` runs independently of timing for a new layout. [Selected file calibration](wheel/calibration.png) · [Per-layout masks](wheel/masks.json)

The three-pair follow-up used a reserved machine and 36 discrete input events per product and directory size. All 12 windows selected the correct file and reached the final named file with End. The median launch-to-visible-selection fell from 1,394 to 166 ms at 10,000 entries, and from 2,781 to 515 ms at 100,000. Individual wheel detents still reached the screen more slowly. At 10,000 entries the medians were 16.54 ms released and 28.15 ms native. At 100,000 they were 12.72 and 25.57 ms. The 8 ms sampling interval limits finer timing conclusions. [Compact results](wheel/paired/summary.json) · [All trials and hashes](wheel/paired/raw.json)

A separate diagnostic build logged actual GPUI input, visible row layout, Vulkan queue submission and the first changed filename pixels. Both wheel handlers ran in the same executable, with the same 10,000-entry fixture. The stock handler reached visible ink in a median 19.84 ms and the corrected detent handler in 20.23 ms. For the corrected handler, median input-to-root render was 6.02 ms, root-to-row layout 1.37 ms, row layout-to-renderer 2.60 ms and encode-to-completed queue submission 7.40 ms. The Mesa immediate-presentation experiment reached ink in 31.14 ms. These instrumented virtual-display runs used a 2 ms pixel poll and include their system loads. They do not measure physical GPU or panel delivery. [Stage evidence](wheel/stages/summary.json)

## Continuous scrolling and tab switching

Across two balanced GPU pairs, median visible file-list intervals were 16.64 ms released and 16.65 ms native. All 80 tab switches restored the scrolled folder and selected item. The median latency was 238.98 ms released and 18.24 ms native. On software rendering under simultaneous compilation, Rust showed substantially fewer filename changes and longer intervals than the release. Each report records its display, sample size and actual observed behavior. [Sustained scrolling evidence and reproduction](frames/README.md)

## Earlier native window


| December 7, 2026 · Linux | Installed 0.4.1 | Native Rust |
| --- | ---: | ---: |
| Launch to selected file and matching Info, median of 12 | 1,463.3 ms | 162.5 ms |
| Observed range | 1,165.7–1,952.0 ms | 151.2–183.1 ms |
| Whole-family PSS, median of six samples | 697.4 MiB | 102.2 MiB |
| Whole-family RSS, median of six samples | 1,338.7 MiB | 138.2 MiB |
| Processes at the first memory sample | 12 | 2 |

The Rust window reached the endpoint sooner in all 12 pairs. Its median was 88.9% lower. A Ryzen 5 PRO 7540U ran the paired launch test on Fedora 44 with Xvfb and lavapipe. The frozen executable and app.asar SHA-256 values are stored with the raw data. [Measurements](evidence/raw.json) · [Summary](evidence/summary.json) · [Released selection](evidence/released-selected.png) · [Native selection](evidence/rust-selected.png)

## Reproduce

Use Linux with Openbox, Xvfb, xauth, xprop, xdotool, ImageMagick's `import`, Mesa's lavapipe Vulkan driver, the installed 0.4.1 RPM and release-mode `amplefile-desktop` and `amplefile-engine` binaries alongside one another. Set `VK_DRIVER_FILES` to the installed lavapipe ICD. Use an empty output directory for each run.

```sh
cargo build --locked --release --manifest-path benchmarks/native/window/Cargo.toml
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  benchmarks/native/window/run-with-window-manager.sh \
  /opt/AmpleFile/amplefile-desktop target/release/amplefile-desktop \
  /tmp/amplefile-window-results 12
```

Recalculate the current figures with `benchmarks/native/window/target/release/amplefile-window-pilot --summarize benchmarks/native/window/evidence-managed/raw.json`. The earlier experiment used its own approved pixel layout. Its inputs remain in `evidence/`.

The probe requires a dedicated Xvfb server. Run it with the wrapper above. It sends real keyboard and pointer input to the display it opens. It starts both apps with private HOME, XDG data, configuration, cache and runtime directories, no session bus, an explicit AmpleFile state root, the same PATH and no harness credentials.

## Workload and oracle

Each pair uses one real Connected Folder containing `Item-0001.txt` through `Item-1000.txt`. The first has 4,321 bytes, each other file has eight. Registration and portable identity follow the released storage format. Each side of each pair gets its own fresh profile and a discarded warmup. The warmup opens the folder, dismisses the release's first-run tour, selects the target and exercises the keyboard. The driver closes the app and terminates any surviving member of that private process family before measuring a new launch against the warmed profile. Installed binary and candidate alternate starting each pair. The filesystem cache stays warm. Both windows use 1280 × 800 pixels on a 1440 × 900 virtual X11 display, English labels, software graphics and dark appearance.

A monotonic clock starts immediately before spawning the application. The driver locates the mapped X window, sizes and focuses it, and reads the actual window pixels roughly every 8 ms. Once the third row's filename is visible, an XTEST pointer press and release targets the first row. The timer stops only when thresholded glyph shapes in the selected row, Info filename and Info size match the approved pixels for `Item-0001.txt` and `4.2 KB`. Each region requires a 97% intersection-over-union match on the foreground strokes. A different filename, a blank area, or an unpopulated inspector fails. No application-internal readiness marker or renderer automation API participates. After timing, Down must invalidate the target and Up must restore it. Reference screenshots and their four glyph masks are in `oracles/`. The corresponding evidence directory holds the first measured screenshots and every recorded observation.

The memory subset uses the first measured run of each variant. After 5 seconds it reads `/proc/<pid>/smaps_rollup` six times about one second apart. The process group, descendants and inherited per-run marker identify the application family, including a detached private Engine. Raw evidence lists each PID and its RSS and PSS contribution at each sample. RSS sums shared resident pages across processes. PSS apportions these pages among sharing processes.

Pass `--settled-idle` before the two executable paths to sample the same file window at 60, 65, 70, 75, 80, 85 and 90 seconds after selection on every measured launch. The summary gives the median of the per-launch median PSS and RSS values, along with the number of independent sessions and total observations. Two pairs exercise both launch orders. The folder has 1,000 files, with no active index or Worker Chat.

## Interpretation

This is a process-cold, cache-warm virtual-display pilot. A physical display, Wayland, macOS, a machine reboot, indexed-idle parity and the scorecard's full duration remain separate qualifications. The short memory sample covers an open, unindexed Connected Folder with no harness running. Both binaries receive the same registered folder. The production release has features and background services that the native candidate has yet to implement, which affects memory and startup. The probe exercises the first three visible rows and a selection round trip. It does not verify reachability of every remaining row. Each raw observation records the machine load average before its unmeasured warmup.

The private Radeon detent pilot matched one session from each app at each size. The median interval from one wheel pulse to changed filename pixels was 17.32 ms released and 19.22 ms native at 10,000 entries. At 100,000 entries, it was 17.37 ms and 17.34 ms. Each session exercised twelve wheel inputs and reached the final name with End. Both applications used the same privately rendered 60 Hz output. The raw trials include each process family's DRM activity. [Discrete wheel samples](wheel/hardware/raw.json) · [Per-session summary](wheel/hardware/summary.json) · [Earlier onboarding failure](wheel/hardware/onboarding-attempt.json) · [Sustained rendering and tab switches](frames/README.md)


## Generated Chat pictures

A portable Chat displayed the verified local image, whose two known color regions produced more than 40,000 pixels each. Altered bytes for a second reference produced zero of its distinctive blue pixels. A separate Worker Chat's Add to Folder button wrote the exact original PNG. Show in Files selected its URI on the system clipboard. An independent screen-reader probe activated both actions and verified the selected filename and size. [Native display and pointer evidence](generated-pictures/receipt.json) · [Actual rendered Chat](generated-pictures/generated-pictures.png) · [AT-SPI file round trip](../accessibility/picture-roundtrip.json)

[Guided tour, About replay, model refresh and Worker shortcut evidence](guided-tour/receipt.json) · [Test setup](guided-tour/README.md)
