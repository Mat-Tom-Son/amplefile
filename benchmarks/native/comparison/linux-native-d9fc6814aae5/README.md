# Linux release and native Rust comparison

Measured on Fedora 44 with a Ryzen 5 PRO 7540U and Radeon 740M. Both products ran on this computer, one measured app at a time in alternating order. The installed RPM was AmpleFile 0.4.1-1. The [side-by-side capture](side-by-side.png) shows the installed release on the left and Rust on the right with the same file selected. The timed trials alternated to avoid competition for CPU and GPU time. The corrected Rust package was built in release mode and all 17 artifacts matched the package manifest. [Machine](machine.json) · [Rust package](bundle.json)

| Measured interaction | Installed Linux | Native Rust | Change in time or memory |
| --- | ---: | ---: | ---: |
| Launch to selected file and populated Info | 1,034.9 ms | 100.0 ms | -90.3% |
| Settled idle memory, whole application family (PSS) | 559.7 MiB | 59.5 MiB | -89.4% |
| Scrolling 10,000 entries, median visible interval | 16.86 ms | 16.71 ms | -0.9% |
| Scrolling 10,000 entries, p95 visible interval | 22.13 ms | 19.65 ms | -11.2% |
| First local-model Worker reply after launch | 1,466.1 ms | 799.1 ms | -45.5% |
| Follow-up local-model Worker reply | 1,000.1 ms | 797.0 ms | -20.3% |
| First model text emitted to visible, follow-up | 558.0 ms | 118.3 ms | -78.8% |

## Startup and memory

Eight independent paired launches used the same 1,000-file Connected Folder. Each launch started from a stopped process family with warmed filesystem caches and a previously opened private profile. A test clicked Item-0001.txt and waited for its selected row, name and 4.2 KB size in Info. Down and Up had to change and restore that selection. Rust reached the selected-file endpoint sooner in **8 of 8** pairs. Ranges were 1,024.8–1,113.1 ms for the release and 78.9–124.4 ms for Rust. [Launches](startup.json) · [Release window](release.png) · [Rust window](rust.png)

Each app had two additional independent idle sessions with one unindexed Connected Folder, one visible file window, and no active Chat. Seven readings at five-second intervals from 60 to 90 seconds after selection were taken per session. PSS divides the cost of shared pages among their processes. The statistics give each session equal weight. Linux counted 12 processes in the release family and 2 in Rust during this measurement. Summed resident memory (RSS) was 1,242.1 and 96.1 MiB, respectively. [Memory samples by process](idle.json)

## Large-folder scrolling

Three independent sessions per product each sent 600 wheel inputs in 10 seconds through a private 60 Hz output on the actual Radeon. An external observer read visible filename pixels about every 2 ms. It counted 1,728 release and 1,781 Rust changes across the respective 30 seconds. The share of intervals above 25 ms was 1.0% and 0.7%. The mean application-family graphics-engine time per ten-second scroll was 542.5 ms and 895.5 ms. These measurements cover visible row updates on the private output. Physical panel scanout and power use require other measurements. [Frame timestamps and GPU counters](scroll.json) · [Scroll summary](summary.json)

A follow-up measured the optimized file window with the same pilot and fixture. [Scroll GPU time before and after the rendering changes](../linux-native-0450c1e5b78d/README.md)

## Worker reply latency

The controlled test pressed Return in the real composer and timed the first recognisable answer word in the rendered Chat. Four fresh sessions per application each ran one first turn and three follow-ups. Both applications used the same external Pi 1.8.0, scripted local model and real file tool. All 32 turns produced the expected file and exactly one saved reply. The “model text emitted” row isolates the time to display text that the model had already sent. [All controlled turns](../../engine/reply-visible/controlled-samples.json) · [Paired-session statistics](../../engine/reply-visible/controlled-summary.json)

The live comparison used the same signed-in Codex executable supplied with ChatGPT (0.173.0-alpha.4.1), GPT-6.2-Sol, two short prompts and opposite order for the second prompt. Each answer was read back from the Chat and matched on screen. The user prompts matched. The two products supply their own system and tool context. Network, provider queueing and inference are included. [Live replies and usage](../../engine/reply-visible/live-codex.json)

| Live reply | Installed Linux | Native Rust |
| --- | ---: | ---: |
| Silver. | 2.795 s | 3.594 s |
| Copper. | 3.436 s | 2.533 s |

## Fixes in the measured build

Settings and the native tour discovered the release-managed Codex CLI 0.174.0 and its regular CLI sign-in on this machine. The account listed eight models. A separate Worker check exercised this discovered 0.174.0 executable using the desktop search path and verified the exact GPT-6.2-Sol reply in the portable Chat. [Managed Codex reply](managed-codex-worker.json) The sidebar now ends in Settings. With zero usable models, clicking the composer’s **Set Up AI** control opened AI Providers. [Setup from the composer](setup-pixels.json) A Linux tray exercise reopened the AmpleFile Agent after the last file window closed. [Account verification](../../engine/linux-niri-codex.json) · [Sidebar text check](sidebar-check.json) · [Tray check](tray-check.json)

The tour keeps provider actions and the searchable Worker Model chooser in its card and anchors it to the relevant window control. The first-launch and replay journeys exercised connecting a folder, dispatching an installer command to a recording terminal, refreshing providers, saving the model, and finishing with the keyboard at a narrow size. The Rust workspace passed 131 tests with 9 ignored. [Tour checks](tour-check.json) · [Release and Rust tour captures](../../window/guided-tour/README.md)

## Repeating the window measurements

Build the [window pilot](../../window/README.md) and use its [private Radeon display wrapper](../../window/frames/README.md). Set `AMPLEFILE_WINDOW_ORACLE_FILE` to the [paired filename and Info glyph masks](masks.json). From the repository root, set `output` to an empty results directory. With the Openbox and document-reader variables set as in the wrapper documentation, run each command with an empty output directory.

```sh
release=/opt/AmpleFile/amplefile-desktop
rust=out/native/linux-native-d9fc6814aae5/amplefile-desktop
runner=benchmarks/native/window/run-with-private-gpu.sh
"$runner" "$release" "$rust" "$output/startup" 8
"$runner" --settled-idle "$release" "$rust" "$output/idle" 2
"$runner" --frames "$release" "$rust" "$output/scroll" 3
```
