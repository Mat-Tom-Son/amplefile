# Native Rust development

The native candidate uses a GPUI window, an AmpleFile Engine written in Rust, and a Rust CLI. The development profile defaults to **AmpleFile Rust Development** in the platform configuration directory. The current Mac and Linux releases remain the compatibility references. Their source and fixtures stay available in this checkout while the candidate is under development.

## Build and open a folder

On Fedora x86_64, GPUI uses the platform's Vulkan driver and Wayland or X11. Building it needs the development libraries for Fontconfig, FreeType, xkbcommon, xkbcommon-x11, Xcursor, Xfixes, and Xrandr, plus the usual Rust and C build toolchains. Build the desktop, Engine and CLI into the same directory. The full Smart Search configuration also uses the separate document reader, embedding worker and model assets. The window locates its Engine there and the Engine supplies that directory's CLI to Workers.

```sh
cargo build --locked --workspace
target/debug/amplefile-desktop "$HOME/Documents"
```

To try connecting folders and starting Chats with a disposable profile, open another terminal in the checkout with the same state directory exported.

```sh
scratch=$(mktemp -d)
export AMPLEFILE_DESKTOP_STATE_DIR="$scratch/profile"
mkdir "$scratch/Test folder"
target/debug/amplefile-desktop "$scratch/Test folder" &
target/debug/amplefile connected-folders register --path "$scratch/Test folder" --json
target/debug/amplefile connected-folders list --json
```

The window starts the Engine for that profile. The CLI reads context even when the app is closed. Acts need a running interactive session. Each accepted act uses a request UUID and leaves a receipt. An installed AI coding harness owns its own sign-in and executes its vendor protocol in a separate process.

## Source map

| Package | Responsibility |
| --- | --- |
| `amplefile-desktop` | GPUI window, focus, folder navigation, file presentation, and Worker composer |
| `amplefile-core` | Ordinary files, Connected Folder identity, machine registry, portable Chat and History data |
| `amplefile-engine` | Harness discovery, wire protocols, session continuity, turn persistence and cancellation |
| `amplefile-host` | Per-profile Engine lifetime, private IPC, act receipts and shared domain entry points |
| `amplefile-cli` | Terminal arguments and the public JSON projection |
| `amplefile-platform` | OS Trash, Linux file-manager associations and the native file chooser portal |

## Qualification

Use the [native scorecard](../benchmarks/native/scorecard.json) for the fixed workloads, required outcomes, statistical thresholds and release identities. The [measurement guide](../benchmarks/native/README.md) and retained release receipts describe what was actually measured. An adapter's deterministic protocol test and its connection probe answer separate questions. A live turn with a specific vendor needs its own evidence.

The parity target includes ordinary and Connected Folder file operations, system Trash and Recently Deleted, tabs and windows, accessibility, search and previews, Chat and AmpleFile Agent turns, questions and delegation, Automations, History, packaging, and upgrading existing data. The embedded browser and its actions are the explicit scope cut. A passing slice is evidence for the behaviors exercised by that slice. The release switch requires the remaining cases in the scorecard to pass on the supported operating systems.

## Linux acceptance evidence

| Workload | Released Linux app | Native build | Evidence |
| --- | ---: | ---: | --- |
| Launch, select the first of 1,000 files and display its name and size | 1,439.7 ms | 178.7 ms | [12 paired launches with a window manager](../benchmarks/native/window/evidence-managed/launch-interval.json) |
| Whole-family memory, short idle sample with indexing off | 756.3 MiB PSS | 115.7 MiB PSS | [Six samples, raw process data](../benchmarks/native/window/evidence-managed/raw.json) |
| Start the CLI in an empty profile and return the correct context | 615.25 ms | 3.33 ms | [Released run](../benchmarks/native/linux-baseline.json), [repeat](../benchmarks/native/linux-baseline-repeat.json), [native run](../benchmarks/native/linux-rust-cli.json) |
| Launch and select in a 100,000-file folder | 3,995 ms | 745 ms | [Three alternating pairs](../benchmarks/native/large-folders/README.md) |
| Wheel input to changed filename pixels in that folder | 16.6 ms | 37.6 ms | [Twelve wheel inputs per launch](../benchmarks/native/large-folders/window-linux.json) |

The timing results are medians from this Fedora machine. The window pilot used Xvfb and software Vulkan. The physical display, indexed idle, screen reader and Apple-silicon workloads each have their own checks. The Linux screen-reader probe restored a saved version through the actual window, undid the restore, and verified the file bytes. [Accessibility](../benchmarks/native/accessibility/README.md) The [qualification ledger](../benchmarks/native/status.json) tracks evidence and open gates. The [command inventory](../benchmarks/native/linux-rust-command-inventory.json) compares help discovery with the released command union. Its count measures available command paths. Each command still needs its own output, effect, refusal, and recovery checks.

The Rust workspace tests use disposable profiles. To run the complete suite and the independent History reader against an installed release checkout:

```sh
cargo test --locked --workspace
AMPLEFILE_RELEASE_LOCAL_JS=/path/to/release/dist/desktop/src/local \
  cargo test --locked -p amplefile-core --test history released_app_reads -- --ignored
```

On Linux the native acceptance driver starts the real GPUI window and its Engine on X11, gives an independently installed Pi a local scripted model, lets the Worker create a file through the installed native CLI, quits, and reopens the same private profile. Pass the native bundle directory, the external Pi executable, and a new JSON receipt path:

```sh
cargo build --release --locked --workspace
cargo build --locked -p amplefile-host --example native_smoke
env -u WAYLAND_DISPLAY AMPLEFILE_TEST_X11_FOCUS="$(command -v xdotool)" \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json xvfb-run -a -s '-screen 0 1280x800x24' \
  target/debug/examples/native_smoke target/release /path/to/pi /tmp/native-smoke.json
```

The separate `vendor_loopback` Engine example exercises real installed provider executables against scripted local model peers. Pass `--product-bin /absolute/path/to/target/release` to include Claude Code's call through the native MCP server and CLI. Its output identifies which vendors actually ran.

## Build a complete local Fedora bundle

The three application binaries run independently of Electron, Chromium, Node and a local web server. The external harness runs in its vendor-provided runtime. The separate document reader and embedding worker link upstream native libraries. The desktop discovers both helpers and the pinned Granite model beside the Engine. System Tesseract and its English language data support offline OCR. Fedora package dependencies include the Vulkan loader and XDG desktop utilities.

```sh
cargo build --release --locked --workspace
cargo build --release --locked -p amplefile-core --features document-reader --bin amplefile-document-reader
cargo build --release --locked -p amplefile-core --features llama-cpp-2 --bin amplefile-index-worker
cargo build --release --locked -p amplefile-host --example local_candidate --example local_rpm
target/release/examples/local_candidate target/release /opt/AmpleFile/resources/index-model out/native
```

The last command prints the immutable bundle directory. Launch its `amplefile-desktop` with an ordinary directory argument. To build a local Fedora RPM, pass that bundle directory and an output directory to `target/release/examples/local_rpm`. The development package installs to `/opt/amplefile-native-local`, supplies `/usr/bin/amplefile-native`, and has its own desktop identity and profile. The native preview has been run from the extracted RPM on Fedora. [RPM verification](../benchmarks/native/linux-rpm.json)

The same released Linux profile has completed an actual release → Rust → release journey including Worker and task recovery. Lexical and hybrid search have separate accuracy and timing receipts on the released evaluation corpus. [Profile qualification](../benchmarks/native/profile/README.md) · [Smart Search](../benchmarks/native/search/README.md) · [Native screenshot](../benchmarks/native/window/reference/native.png)
