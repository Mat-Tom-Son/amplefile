# Backend structure qualification

The comparison starts at `24d9463f`. The backend review listed seven structural
items and assigned no parity-register IDs. The final code commit is
`ae4101a1`. The worktree was inspected with `git status` and `git diff` after
the machine restart, and the final workspace check parsed all targets.

## Scope and counts

| Measurement | Starting tree | Lane |
| --- | ---: | ---: |
| Untyped field-key expressions and helper calls in the four request graph modules, excluding tests | 492 | 16 |
| Named functions returning `io::Result` in the seven backend crates | 1,630 | 1,678 |
| Literal `io::Result` occurrences in the same source trees | 1,836 | 1,890 |
| Host Conversation dispatch, lines | 467 | 184 |
| Exact Search entry point, lines | 463 | 83 |
| Engine overview entry point, lines | 435 | 45 |
| Ranked Search entry point, lines | 422 | 142 |
| CLI dispatch, lines | 370 | 150 |
| Host management dispatch, lines | 318 | 93 |

Function lengths include the signature and closing brace. The longest new
stages in the listed pipelines are the 248-line file scan and 173-line ranked
match projection. The count of named `io::Result` returns includes the focused
stages extracted from the larger functions. The broad error migration remains
open.

The field count scans `requests.rs`, `requests/delivery.rs`,
`requests/journal.rs` and `requests/work_view.rs` up to their test modules. It
counts bracketed string keys and calls to the old `string` and `rows` helpers.
The return-type count scans named Rust function signatures in the Core, Engine,
Host, CLI, Platform, Clipboard and Computer Control source trees, including
inline test modules in those trees.

The request graph holds typed request, question, result and job-reference
records. The codec preserves the existing native encoding and keeps unknown
release-owned fields, missing fields and explicit nulls. The remaining keyed
accesses in this measurement are at input and projection boundaries.
[Recorded 0.4.1 journals](../../../crates/amplefile-engine/tests/fixtures/request-journal-0.4.1/README.md)

Live turn status reads use active snapshots. A Chat listing traverses the
ordered index for that Chat and skips a damaged saved turn. When a request
record exposes a continuation ID during admission, a read of that ID waits for
its own turn to become durable. Agent Stop releases admission before waiting
for a sharing helper to stop.

Replay refusal text had an extra apostrophe in the starting tree. The paired
flags comparison exposed it, and the CLI process test now asserts the released
recovery sentence with the development command name.

## Change audit

| Review item | Status | Commits and evidence |
| --- | --- | --- |
| Durable request records | Partial | `bc9e26fa`, `4b199a4f`, `4d1dfdd7`, `91c1529d`. Released request and question rows and a result file round-trip against the existing native encoding. The records use typed fields for lifecycle data. The compatibility codec carries extension fields and arbitrary result data. Several request projections, validated boundary inputs and the separate job journal still use JSON values. |
| Domain errors | Partial | `5ed0ace8`, `3c6d263e`, `1bd5a6ba`. Core folder selection and Search and Engine request failures have domain variants. The wire uses an enum with stable legacy discriminants, and the CLI uses typed codes for exit classification. The paired flags comparison checked the displayed wording. Other domain operations still return I/O errors, and some wording still originates in Core and Engine. |
| Turn state and indexing | Partial | `cd8a82ff`, `3e663077`, `35577489`, `37470c23`, `ae4101a1`. Turn, job, retention and collaboration writes covered by the refactor use short state snapshots. The per-Chat index limits the files visited to the requested Chat. Dedicated tests cover a status read during a slow write and a damaged saved turn. Automation settlement still reads a saved request while holding the Engine state lock. |
| Module ownership | Closed | `3070445b`, `8dc776e2`. History and Automations use normal Rust modules, and crate-level exports come from the owning modules. The workspace check includes the separate document reader entry point. |
| Six large functions | Closed | `02b5b003`, `972e1141`. The entry points delegate to dispatch handlers or named pipeline stages. Complete Core, Engine, Host and CLI tests passed. |
| Shared implementations and types | Partial | `47f2b902`, `25b575e0`, `1b83a8fe`, `6f4d2806`. Core and Engine share the descriptor-based atomic writer. The image provider reuses its HTTP client and Tokio runtime. Caller-decoded success replies and the shared folder reference preserve wire shape. Runtime and serialization tests passed. Other command payloads are still untyped, and multi-generation journal rotations have separate rename sequences. |
| Hygiene and process identity | Partial | `601bbd16`, `eca8a020`. Workspace lints, safety comments and the shared poison-recovery helper cover the four edited backend crates. Linux job recovery reads procfs start time and supports old stamps. Other backend crates still have independent poison recovery and undocumented unsafe blocks. |

Examples of remaining paths include [request projections](../../../crates/amplefile-engine/src/requests.rs#L276),
[request work-view wording](../../../crates/amplefile-engine/src/requests/work_view.rs#L427),
[Automation settlement](../../../crates/amplefile-engine/src/automations/execution.rs#L265),
[job-journal rotation](../../../crates/amplefile-engine/src/jobs.rs#L218),
[receipt-journal rotation](../../../crates/amplefile-host/src/receipt_journal.rs#L163),
[X11 Clipboard lock recovery](../../../crates/amplefile-clipboard/src/x11.rs#L129)
and [macOS Computer Control FFI](../../../crates/amplefile-computer/src/bin/amplefile-computer-mac/trust.rs#L63).

## Cargo qualification

The lane ran one Cargo command at a time and used one build job under the revised
2.8 GB lane limit. Tests used a disposable home and session bus and the existing
reader model cache.

```sh
cargo fmt --all
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 1
cargo clippy --locked --offline -j 1 --all-targets -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -- -D warnings
RUST_BACKTRACE=1 bash target/lane-test-env.sh cargo test --locked --offline -j 1 --no-fail-fast -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli
RUST_BACKTRACE=1 RUST_TEST_THREADS=1 bash target/lane-test-env.sh cargo test --workspace --locked --offline -j 1 --no-fail-fast
cargo build --workspace --locked --offline -j 1
cargo build --locked --offline -j 1 -p amplefile-desktop --example window-smoke --example accessibility_smoke
```

Formatting, the all-targets workspace check, strict Clippy, the workspace
build and both smoke-example builds exited zero.
The initial four-crate run had 383 passing and 18 ignored tests. The final
workspace run had 606 passing and 21 ignored tests, with no failures.
The custom `harness_protocols` binary reported 34 passing scenarios. These
include the unchanged slow sharing shutdown, automatic continuation and
retention regressions that caught intermediate refactor errors.
The disposable test wrapper starts a private D-Bus session, sets
`GVFS_DISABLE_FUSE=1`, and sets
`AMPLEFILE_READER_MODEL_CACHE` to the existing build cache.

The first full-workspace run enabled serde_json's insertion-order feature and
exposed two journal byte tests that were passing in the four-crate build.
Commit `91c1529d` explicitly sorts journal rows and gives the transaction envelope
its legacy field order. Both tests passed in the first rerun. That rerun hit
deadlines in the Automation authority, private KWallet, and slow sharing
checks during sustained shared CPU and I/O contention.
All three checks passed in the final run after the shared load dropped. That
run used one test thread and kept the assertions and timeouts intact.

## Reference and driver inputs

The machine's `/opt/AmpleFile` entry points named 0.5.0-1. The paired CLI
driver instead ran the verified 0.4.1-1 RPM extracted under `target/`. The
read comparison used a genuine release fixture produced by the packaged
desktop and CLI with a disposable Pi RPC fixture, a saved reply and a History
checkpoint. Separate disposable roots hosted the mutation, Chat and flags
journeys.

| Artifact | License | SHA-256 |
| --- | --- | --- |
| [AmpleFile 0.4.1-1 RPM](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/AmpleFile-0.4.1-1-linux-x86_64.rpm) | MIT | `8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c` |
| [Openbox 3.6.1-30.fc44](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `a929bae04b9aae5ee262f64329c12afda9a7629cddcb868d483b82d7907f72f8` |
| [Openbox libraries 3.6.1-30.fc44](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-libs-3.6.1-30.fc44.x86_64.rpm) | GPL-2.0-or-later | `4036e57e71b2e5ea2424f4c26d6ae3e5809d46a50f18050f945727680e768e32` |
| [imlib2 1.12.5-2.fc44](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/i/imlib2-1.12.5-2.fc44.x86_64.rpm) | Imlib2 | `a014abd7682ffa7d49d047b10537eff151ce1bb82db00662259845c84fecb42a` |
| [Tesseract 5.5.4-1.fc44](https://download-ib01.fedoraproject.org/pub/fedora/linux/updates/44/Everything/x86_64/Packages/t/tesseract-5.5.4-1.fc44.x86_64.rpm) | Apache-2.0 | `8b23290fbe9683dd87ec0239bfa5c4322081da4c52c64a6a4b31102db0b2e0c7` |
| [foot 1.26.1-1.fc44](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/f/foot-1.26.1-1.fc44.x86_64.rpm) | MIT and CC-BY-SA-4.0 | `9ad86a78e3b8bdeee4227f18c2d4c249366abfbb6810c9507f671bfce0eeebcd` |

The graphical driver used cached Fedora xdotool, libxdo and xwininfo RPMs
extracted into the lane's private tool directory.

## Paired CLI contracts

| Journey | Matched | Owner decisions | Differences |
| --- | ---: | ---: | ---: |
| Released-profile reads and refusals | 24 | 1 | 0 |
| File and Automation effects | 26 | 0 | 0 |
| Chat lifecycle | 7 | 7 | 0 |
| Flags, help and refusal text | 77 | 5 | 0 |

The driver ran both programs under Xvfb and a disposable D-Bus session using
the [paired contract runner](../contracts/README.md). The CLI binaries had
SHA-256 values `4b5a394780538508df733e8dc83711ee9d946cc8f74e6b337094f40a93aba7f3`
for the released CLI shim and
`2004d2d78e92e8f569ae7456da18918e2f66d24cf41e7a90ffbef9470fe514e9`
for the Rust CLI. The comparison applies the existing owner decisions and
the documented command-name, ID and timestamp normalizations.

```sh
GIO_USE_VFS=local bash target/lane-reference/paired.sh final-state
```

The wrapper invokes `target/debug/profile_journey` with each of
`release-contract`, `native-contract`, `release-mutate`, `native-mutate`,
`release-chats`, `native-chats` and `native-cli-flags`. It reuses the
isolated `release-cli-flags` result from the same RPM. It then invokes
`target/debug/compare_contracts` on each pair of JSON captures. All four
comparisons exited zero.

## Graphical sweeps

The final build used the development identity. The desktop SHA-256 was
`8da334ddeae748cdddc4dcc1e613d6f396162ad71be98c69a17f223cbcb46d59`, and the
Engine was `08184baddc3bd2785d2dd61298c00401db0763fac3d9fba6db101bf4c411eb42`.
The drivers ran serially in disposable sessions with `GVFS_DISABLE_FUSE=1`
and software Vulkan. The window sweep used a scratch copy of the repository's
driver pointed at this checkout and the extracted 0.4.1 package. Its journey
definitions and assertions were unchanged.

```sh
AMPLEFILE_ATSPI_STARTUP_ATTEMPTS=2 bash benchmarks/native/accessibility/run-parity.sh "$PWD/target/debug/amplefile-desktop" all
bash target/lane-window-journeys.sh 'window-*'
bash benchmarks/native/accessibility/run-parity.sh "$PWD/target/debug/amplefile-desktop" dialogs
bash benchmarks/native/accessibility/run-parity.sh "$PWD/target/debug/amplefile-desktop" settings-controls
bash target/lane-window-journeys.sh 'window-recorder'
```

In the earlier sweep at `4d1dfdd7`, the aggregate AT-SPI command passed 25 of
27 journeys, including Request Work,
which exercised the saved continuation. Dialogs missed the `Parity note.txt`
row in the aggregate run and passed its first isolated retry. Settings Controls
timed out waiting for an expanded command row in the aggregate and first
isolated run. Its second isolated run passed all checks, including expansion,
recorded command text and the settled Turn Steps group. Every AT-SPI journey
passed across the aggregate and targeted runs.

The window sweep at `4d1dfdd7` passed 45 of 46 journeys with zero blocked. The
recorder lost the AT-SPI action interface for Send Answer. The same failure
signature was recorded in the starting tree's
[recorder qualification](motion/window-qualification.md#focused-merge-recheck).
The dedicated questions and accessible-question recorder cases both passed.
The first isolated recorder retry passed all nine scenarios. All 46 window
journeys passed across the sweep and the recorder retry.

The earlier aggregate window receipts are under `target/j.dAzWB4`. The
focused recorder receipt is under `target/j.yHldX1/01/evidence`. The
four final contract reports are under
`target/lane-reference/pair-final-state-*/comparison.json`.

The final aggregate AT-SPI run passed 24 of 27 journeys, including Dialogs,
Settings Controls and Request Work. Notice Cards missed the empty Clipboard
notification, Folder Tabs missed keyboard focus on the tab strip, and Listing
Details timed out on caption clipping and Quit.
All three passed their first isolated retry, giving passing results for all
27 journeys on the final build.

```sh
bash benchmarks/native/accessibility/run-parity.sh "$PWD/target/debug/amplefile-desktop" notice-cards
bash benchmarks/native/accessibility/run-parity.sh "$PWD/target/debug/amplefile-desktop" folder-tabs
bash benchmarks/native/accessibility/run-parity.sh "$PWD/target/debug/amplefile-desktop" listing-details
```

The final aggregate window run passed 40 of 46 journeys with zero blocked.
File Navigation timed out on the new folder name, Pictures on the picture Chat,
File Undo on Rename, Chrome drag on the upload field, and Mutter on the Agent
popup pointer serial. The combined Recorder had the previously recorded
Send Answer interface failure. The dedicated question and picture recorder
journeys passed. The aggregate receipts are under `target/j.reMrm7`.

Pictures, Recorder, File Undo, Chrome drag and Mutter passed on their first
isolated retries. File Navigation passed on its third isolated retry. All
46 window journeys passed across the aggregate and targeted runs on the final
build.

```sh
bash target/lane-window-journeys.sh 'window-file-navigation'
bash target/lane-window-journeys.sh 'window-pictures'
bash target/lane-window-journeys.sh 'window-recorder'
bash target/lane-window-journeys.sh 'window-file-undo'
bash target/lane-window-journeys.sh 'window-drag-chrome'
bash target/lane-window-journeys.sh 'window-wayland-mutter'
```

The final File Navigation receipt is under `target/j.HS7eSk` and the final
Recorder receipt is under `target/j.boINDP/01/evidence`. The aggregate and
targeted logs are under `target/lane-final-*.log`.
The final process and mount audit found no remaining lane executables or
mounts. The lane's memory cgroup reported zero OOM kills.
