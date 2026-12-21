# Contributing to AmpleFile

This branch builds the GPUI and Rust preview. See [AGENTS.md](AGENTS.md) for repository rules and [the product model](docs/product-model.md) for behavior. The shipped Linux comparison target is `linux-0.4.1`.

## Prerequisites

Install Git, Python 3.9 or later, a Rust toolchain that supports edition 2024 and the versions in `Cargo.lock`, Cargo, and the platform's C toolchain. On Fedora, the desktop uses Fontconfig, FreeType, xkbcommon, xkbcommon-x11, Xcursor, Xfixes, Xrandr and Vulkan. Build-time development packages provide linker files and headers. Use Xvfb and a private session bus for headless Linux window checks. The release comparison and packaging tooling have additional requirements. [Linux build and package guide](docs/native-linux.md)

For Apple silicon, [prepare the native Mac toolchain](docs/native-macos.md#prepare-the-mac). The [development build](docs/native-rust.md#build-the-apple-silicon-preview) runs alongside the installed app. Signed releases follow the [Mac release runbook](docs/macos-release.md).

## First run

Fetch the [pinned reader models](resources/reader-models/manifest.json) and build before changing the home and cache directories. Run the example from the repository root in a disposable shell.

```sh
set -e
python3 scripts/fetch-reader-models.py
cargo build --locked --workspace -j 3
fixture=$(mktemp -d /tmp/af-dev.XXXXXX)
fixture=$(cd "$fixture" && pwd -P)
export HOME="$fixture/home"
export XDG_CONFIG_HOME="$fixture/config"
export XDG_DATA_HOME="$fixture/data"
export XDG_CACHE_HOME="$fixture/cache"
export AMPLEFILE_DESKTOP_STATE_DIR="$fixture/profile"
export AMPLEFILE_CLI_STATE_DIR="$fixture/profile"
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$fixture/folder"
target/debug/amplefile-desktop "$fixture/folder"
```

Use the same profile for `target/debug/amplefile`. On Linux, use a private D-Bus session for integration checks that change desktop preferences or access a credential service. On macOS, the temporary home still shares the login Keychain. Return to your regular shell before running Cargo again.

## Find the right part of the project

| Work | Start here |
| --- | --- |
| Files, Chats, navigation, layout | `crates/amplefile-desktop`, [Native Rust development](docs/native-rust.md#source-map) |
| Folder rules and portable data | `crates/amplefile-core`, [Product model](docs/product-model.md) |
| Turns, harnesses, requests, Automations | `crates/amplefile-engine`, [Collaboration contract](docs/collaboration-contract.md) |
| CLI, IPC, receipts and desktop lifetime | `crates/amplefile-cli`, `crates/amplefile-host`, [CLI guide](docs/amplefile-agent-and-cli.md#rust-preview) |
| OS integration and packages | `crates/amplefile-platform`, `packaging/native`, [Linux guide](docs/native-linux.md), [Mac guide](docs/native-macos.md) |

## Check your change

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test -p amplefile-cli --locked --offline -j 3
```

Run the complete suite for each crate you change. Keep one Cargo invocation at a time on shared build machines. For CLI changes, drive the installed command against a host with a disposable profile. The [contract checks](benchmarks/native/contracts/README.md) compare CLI processes against the release, including JSON field types, exit status, output stream, help text and refusal messages. Use `packaging/native/verify-linux.py` to inspect a built package and its bundle without installing either. For user-visible changes, run the [window journeys](benchmarks/native/window/README.md) with an isolated display and bus. Keep test names tied to outcomes and evidence tied to the version tested.

## Legacy TypeScript and Electron

Node 24 and npm 11.16 or newer are required for the TypeScript and Electron toolchain. Use the checked-in dependency-script policy with `npm ci`. `npm run check` and `npm test` cover that source. Cargo runs the preview checks. For an Electron change that affects runtime resources or packaging, also run `npm run desktop:prepare`. [Legacy development and verification](docs/development.md#verification)

## Commits and pull requests

Keep changes focused, include the checks you ran, and link format or behavior evidence when a change affects the CLI or the window. Keep the preview's identity distinct from the release, and use disposable profiles for all paired observations. [Repository rules](AGENTS.md) · [Reporting security issues](SECURITY.md)
