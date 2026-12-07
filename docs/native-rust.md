# Native Rust development

The native candidate uses a GPUI window, an AmpleFile Engine written in Rust, and a Rust CLI. The development profile defaults to **AmpleFile Rust Development** in the platform configuration directory. The current Mac and Linux releases remain the compatibility references. Their source and fixtures stay available in this checkout while the candidate is under development.

## Build and open a folder

On Fedora x86_64, GPUI uses the platform's Vulkan driver and Wayland or X11. Building it needs the development libraries for Fontconfig, FreeType, xkbcommon, xkbcommon-x11, Xcursor, Xfixes, and Xrandr, plus the usual Rust and C build toolchains. Build all three binaries into the same directory. The window locates its Engine there and the Engine supplies that directory's CLI to Workers.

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

## Qualification

Use the [native scorecard](../benchmarks/native/scorecard.json) for the fixed workloads, required outcomes, statistical thresholds and release identities. The [measurement guide](../benchmarks/native/README.md) and retained release receipts describe what was actually measured. An adapter's deterministic protocol test and its connection probe answer separate questions. A live turn with a specific vendor needs its own evidence.

The parity target includes ordinary and Connected Folder file operations, system Trash and Recently Deleted, tabs and windows, accessibility, search and previews, Chat and AmpleFile Agent turns, questions and delegation, Automations, History, packaging, and upgrading existing data. The embedded browser and its actions are the explicit scope cut. A passing slice is evidence for the behaviors exercised by that slice. The release switch requires the remaining cases in the scorecard to pass on the supported operating systems.

## Linux acceptance evidence

| Workload | Released Linux app | Native build | Evidence |
| --- | ---: | ---: | --- |
| Launch, select the first of 1,000 files and display its name and size | 1,463.3 ms | 162.5 ms | [12 paired launches and rendered selections](../benchmarks/native/window/README.md) |
| Whole-family memory, short idle sample with indexing off | 697.4 MiB PSS | 102.2 MiB PSS | [Six samples, raw process data](../benchmarks/native/window/evidence/raw.json) |
| Start the CLI in an empty profile and return the correct context | 615.25 ms | 3.13 ms | [Released run](../benchmarks/native/linux-baseline.json), [repeat](../benchmarks/native/linux-baseline-repeat.json), [native run](../benchmarks/native/linux-rust-cli.json) |

The timing results are medians from this Fedora machine. The window pilot used Xvfb and software Vulkan. Physical display scrolling, indexed idle memory, accessibility, and Apple-silicon behavior have separate workloads. The [qualification ledger](../benchmarks/native/status.json) tracks evidence and open gates. The [command inventory](../benchmarks/native/linux-rust-command-inventory.json) compares help discovery with the released command union. Its count measures available command paths. Each command still needs its own output, effect, refusal, and recovery checks.

The Rust workspace tests use disposable profiles. To run the complete suite and the independent History reader against an installed release checkout:

```sh
cargo test --locked --workspace
AMPLEFILE_RELEASE_LOCAL_JS=/path/to/release/dist/desktop/src/local \
  cargo test --locked -p amplefile-core --test history released_app_reads -- --ignored
```

On Linux the native acceptance driver starts the real GPUI window and its Engine on X11, gives an independently installed Pi a local scripted model, lets the Worker create a file through the installed native CLI, quits, and reopens the same private profile. Pass the directory holding the three optimized binaries, the external Pi executable, and a new JSON receipt path:

```sh
cargo build --release --locked --workspace
cargo build --locked -p amplefile-host --example native_smoke
xvfb-run -a -s '-screen 0 1280x800x24' \
  target/debug/examples/native_smoke target/release /path/to/pi /tmp/native-smoke.json
```

The separate `vendor_loopback` Engine example exercises real installed provider executables against scripted local model peers. Pass `--product-bin /absolute/path/to/target/release` to include Claude Code's call through the native MCP server and CLI. Its output identifies which vendors actually ran.
