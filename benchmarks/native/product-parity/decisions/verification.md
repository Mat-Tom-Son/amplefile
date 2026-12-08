# Owner decisions verification

The reference is the installed Fedora 0.4.1 app. All window checks used
disposable profiles, a private Xvfb display and a private D-Bus session.
The [hidden feature audit](hidden-features.md) records the file-by-file search.

## Integration merge

Merged `codex/rust-rebuild` at `4fd1b911` with `ec9541fc`. Panel4, cli3,
and filewin3 are included. The five conflicts resolved as follows.

| File | Resolution |
| --- | --- |
| [AppImage activation](../appimage-activation.py) | Retained chooser cold activation through the real portal frontend, stable launcher quoting, and optional FUSE unmount checks. Removed preview File Reveal setup and activation. |
| [Worker Pi fixture](../worker-chat/pi-fixture.py) | Retained the new abort gate and wrote the RPC trace before acknowledgement. The fixture replies once to each requested RPC. |
| [Folder-tab menu](../../../../crates/amplefile-desktop/src/tabs/chat_menu.rs) | Retained close-command order and enablement. The reference fixture still captures the released disabled entry, and the preview contract expects only its three close commands. |
| [Host dispatch](../../../../crates/amplefile-host/src/lib.rs) | Retained the inbound admission policy for Folder acts. Harness readiness remains available through Engine diagnostics. |
| [Rust guide](../../../../docs/native-rust.md) | Combined the new Smart Search progress details with the preview chooser, folder handler, and legacy registration cleanup. |

The chooser passed cold launch from a disposable AppDir launcher with a
space in its name. FUSE packaging and mount checks were outside this run.
The transcript format is the sole documentation reference to the retired
lifecycle field. The retired public commands still have CLI refusal
coverage.

## Cargo

The lane used the configured `LIBRARY_PATH` and two Cargo jobs to stay within
the shared machine's memory limit.

```sh
cargo fmt --all
cargo fmt --all -- --check
git diff --check
cargo check --workspace --all-targets --locked --offline -j 2
cargo clippy --all-targets --locked --offline -j 2 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -p amplefile-platform -p amplefile-clipboard -p amplefile-computer -- -D warnings
TMPDIR="$PWD/target/t" cargo test --no-fail-fast --locked --offline -j 2 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -p amplefile-platform -p amplefile-desktop
CARGO_TARGET_DIR="$PWD/target" cargo test --locked --offline -j 2 --manifest-path benchmarks/native/Cargo.toml
CARGO_TARGET_DIR="$PWD/target" cargo test --locked --offline -j 2 --manifest-path benchmarks/native/window/Cargo.toml
rg -in snooz docs
git diff --name-only 4fd1b911 HEAD -- benchmarks/native/parity-register
```

All-target checking, strict backend Clippy, the six complete crate suites,
and both benchmark suites exited 0. Formatting passed for the touched
files. The workspace format check still reports existing differences in
seven other desktop files.

## Paired CLI

```sh
CARGO_TARGET_DIR="$PWD/target" cargo build --locked --offline -j 2 --manifest-path benchmarks/native/Cargo.toml --bin compare_contracts
CARGO_TARGET_DIR="$PWD/target" cargo build --locked --offline -j 2 --manifest-path benchmarks/native/window/Cargo.toml --bin profile_journey
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
```

The [contract instructions](../../contracts/README.md) give the arguments for
the real `profile_journey` and `compare_contracts` processes. The lane ran
`{release,native}-chats`, `{release,native}-mutate`,
`{release,native}-cli-flags` and `{release,native}-contract`. The released
profile was seeded with the tagged Linux installed-smoke script, its cached
Pi package in offline mode, and explicit X11 startup flags.

The checked-in receipts reproduce the comparisons with these commands.

```sh
replay=$(mktemp -d "$PWD/target/decision-runs/replay.XXXXXX")
for workload in chats flags effects reads; do
  target/debug/compare_contracts "benchmarks/native/contracts/released-$workload.json" "benchmarks/native/contracts/native-$workload.json" "$replay/$workload.json"
  printf '%s exit %s\n' "$workload" "$?"
done
```

| Comparison | Result |
| --- | --- |
| [Chats](../../contracts/chats.json) | Exit 0. 7 matched and 7 matched owner expectations. |
| [CLI flags](../../contracts/flags.json) | Exit 0. 77 matched and 5 matched owner expectations. |
| [Effects](../../contracts/effects.json) | Exit 0. 26 matched. The journey verified oldest-first receipt order in the release and newest-first in the preview. |
| [Released-profile reads](../../contracts/reads.json) | Exit 0. 24 matched and one matched the owner expectation. The [Recently Deleted response](../../../../crates/amplefile-host/src/management.rs#L334) keeps the released damage count. The [request projection](../../../../crates/amplefile-host/src/conversation.rs#L966) uses the released detail shape. Agent action history remains available through `agent status`. |

A negative control removed `archivedAt` from the preview's archive response.
The same grader exited 1 and identified that field.

The [command inventory](../../linux-rust-command-inventory.json) found 85
of the 86 released paths. `chat snooze` is the expected absence.

```sh
CARGO_TARGET_DIR="$PWD/target" cargo build --locked --offline -j 2 --manifest-path benchmarks/native/Cargo.toml --bin command_inventory
git -C /home/mat/Documents/Dev/amplefile show linux-0.4.1:src/local/cli/act-commands.ts >target/decision-runs/release-scripts/act-commands.ts
target/debug/command_inventory target/decision-runs/release-scripts/act-commands.ts target/debug/amplefile target/decision-runs/command-inventory.json
```

## Window and AT-SPI

The [released archive](release-archived.png) and the
[preview archive](native-archived.png) were captured at 1280 × 800. The
preview screenshot shows the archived transcript with Restore in place of
the message box and the archived row hidden under the default filter.

```sh
runner=benchmarks/native/accessibility/run-parity.sh
for journey in chats-filter drives window dialogs chooser chooser-keys settings-controls request-work domain-controls; do
  "$runner" target/debug/amplefile-desktop "$journey"
done
```

All nine walks passed. The Chats filter walk verified both scope options
and the archive checkbox, opening an archived Chat through its marked row,
the read-only transcript and Restore, tab sharing, new-window defaults and
persistence after Quit. Settings verified the two remaining File Manager
switches. The window walk checked the folder-tab menu after removing the
disabled Reopen Closed Tab entry. The dialogs walk verified the new
History Undo toast, including restoration of the live file bytes.

The release observation used `run.py release` with its session directories
under `target/`. The final native runs placed the small disposable profile
under `/tmp` to avoid filesystem transaction stalls observed on the shared
checkout.

The native Worker Chat journey exited 0 with all 26 checks passing. It
asserts the Delete dialog title through AT-SPI as soon as the portable
rename event is saved, then checks removal of the copied Chat and its saved
draft. The Delete menu handler reads the portable title when the dialog
opens. [Native receipt](worker-native.json) ·
[Delete confirmation](native-sidebar-chat-delete.png) ·
[Release observation receipt](worker-release.json)

```sh
session=$(mktemp -d /tmp/amplefile-decisions-worker.XXXXXX)
mkdir -m 700 "$session"/{home,config,data,cache,state,runtime}
export HOME="$session/home" XDG_CONFIG_HOME="$session/config" XDG_DATA_HOME="$session/data"
export XDG_CACHE_HOME="$session/cache" XDG_RUNTIME_DIR="$session/runtime"
export AMPLEFILE_DESKTOP_STATE_DIR="$session/state" AMPLEFILE_STATE_DIR="$session/state"
export PYTHONDONTWRITEBYTECODE=1 VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
env -u WAYLAND_DISPLAY xvfb-run -a -n 190 -s '-screen 0 1280x800x24 -noreset' dbus-run-session -- /usr/bin/python3 benchmarks/native/product-parity/worker-chat/run.py native "$session/output"
```

The release visual observation also exited 0.

```sh
session=$(mktemp -d "$PWD/target/decisions-merge/release-worker.XXXXXX")
mkdir -m 700 "$session"/{home,config,data,cache,state,runtime}
env -u WAYLAND_DISPLAY HOME="$session/home" XDG_CONFIG_HOME="$session/config" XDG_DATA_HOME="$session/data" XDG_CACHE_HOME="$session/cache" XDG_RUNTIME_DIR="$session/runtime" AMPLEFILE_DESKTOP_STATE_DIR="$session/state" AMPLEFILE_STATE_DIR="$session/state" PYTHONDONTWRITEBYTECODE=1 dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24 -noreset' /usr/bin/python3 benchmarks/native/product-parity/worker-chat/run.py release "$session/output"
```
