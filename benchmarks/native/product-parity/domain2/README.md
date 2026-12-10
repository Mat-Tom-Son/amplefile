# Domain parity pass 2 against Linux 0.4.1

The [review follow-up](review.md) supersedes the first-pass evidence for private deletion recovery, newer manifests, and restore attribution.

The lane started from `717d7df1` with 96 open BE-DOM findings. It closes 28 against their register acceptance conditions. The other 68 remain open. No register findings are classified as partial or blocked. The broader Automation contract still has gaps described below. The register was left for the coordinator.

The installed Linux release and Rust preview ran at 1280 × 800 on isolated Xvfb displays with private D-Bus sessions. The release observations included Recently Deleted and Automations in Settings. The preview's X11 driver exercises the file window, Chat composer, Customize, Info, and Settings, then checks filesystem, CLI and receipt state. Worker and model traffic use private protocol peers. [Release Recently Deleted](release-recently-deleted.png) · [Preview Recently Deleted](recently-deleted.png) · [Previous domain pass](../domain/README.md)

## Closed findings

Every numeric ID in this report has the prefix `BE-DOM-`. Tests named below run in the crate suites unless a window action is named.

| ID | Commit | Acceptance evidence |
| --- | --- | --- |
| 034 | `fcbe6227` | Window action `rename` renames by CLI and F2 while the Worker runs. Both names pass through History and the final file retains its bytes. |
| 035 | `98b1ba07` | Window action `move` moves an ordinary file by CLI and drags a second file into the same Connected Folder's Inbox. Both file moves succeed while the Worker runs. The CLI reports its restore point. |
| 104 | `0b389be9` | Window action `answer` types an ordinary Chat message. The request id stays the same, the question becomes answered, and its continuation has a task id. |
| 005 | `6f6b2f63`, `e3c2c47a` | Window action `disconnect` removes the linked registration after its metadata directory disappears. The receipt succeeds, the notes survive, and metadata is left absent. The host test also preserves a different portable identity during Disconnect. |
| 006 | `d3c8d6ff`, `02a43583` | Window action `identity` reconnects the path through the CLI and opens the folder. The registered id and the other manifest data are preserved. The host test also verifies that a regular file edit refuses the replaced id before the explicit reconnect. |
| 007 | `d67d7e7f`, `02a43583` | Window action `identity` registers a version 2 manifest with a date-only timestamp. The core compatibility test also verifies a versionless manifest. Portable writes use the canonical version. The parser covers these release fixtures and common timestamp forms. V8's permissive free-form date parsing was outside the test matrix. |
| 008 | `11922460`, `48c5433a` | Window action `role` renames through Customize and inspects the portable manifest for the original `x` entry. |
| 014 | `85500d87`, `48c5433a` | A separate CLI action changes Purpose while Customize is open. Save displays the released field-specific refusal. [Role conflict](role-conflict.png) |
| 015 | `85500d87`, `48c5433a` | Clearing Produces in Customize removes that key from `role.json` and preserves the latest Purpose. |
| 039 | `43f3df28`, `11997d75` | Window action `recovery` deletes a covered folder and restores its file with Undo. The core journey also restores nested and empty folders. |
| 040 | `4e954c1d`, `11997d75` | A window delete of a mode 0600 file uses History and Undo restores its bytes. The core test covers modes 0600 and 0664, an extended attribute and an additional hard link. |
| 042 | `2855a572`, `11997d75` | Two window selections produce four per-row `files.delete` receipts. Each lookup reports its corresponding checkpoint or Recently Deleted entry. The outer batch receipt retains replay protection. |
| 067 | `30042c08` | `full_history_keeps_capturing_beside_an_oversized_gitignore` captures real files in a folder containing a 2 MiB rule file. |
| 070 | `c2b7b180` | `search_continues_only_with_its_unmodified_cursor_in_the_same_engine_session` paginates through the live host and rejects modified and pre-restart cursors with the release conflict. |
| 071 | `b8e9f768` | `plain_folder_search_skips_registered_children_state_and_generated_folders` asserts the nested Connected Folder id and path in the search result. The Standard Folder walk leaves its contents to its own scope. |
| 072 | `817b1342` | `standard_search_skips_large_and_known_binary_contents_but_finds_their_names` checks both refusal counts and the expected filename results. |
| 073 | `7e66f66f` | `standard_search_returns_the_first_matching_line_with_file_metadata` checks one result from three matching lines, including size and modified time. |
| 082 | `d740ecf4`, `1b44cb2a` | `smart_search_indexes_gitignored_files_but_skips_gitignored_directories` indexes a Git-ignored file and verifies that recall finds it. The separate Info context suite still excludes Git-ignored file excerpts. |
| 083 | `828c3918` | `oversized_and_linked_gitignore_hide_only_their_own_index_subtrees` indexes around both types of unreadable policy and reports incomplete coverage. |
| 112 | `2632198f` | `compaction_keeps_latest_requests_questions_and_rotated_release_history` drives both journals beyond 8 MiB and reopens the compacted and rotated generations. |
| 113 | `52828476` | `startup_settles_released_requests_and_allows_deleting_their_chats` starts a real host over release-format records. An ownerless working request settles interrupted, a recorded terminal outcome is retained, and the interrupted Chat can be deleted. |
| 047 | `4c7a5cfb` | `window_delete_records_one_recoverable_receipt_per_selected_row` checks the checkpoint and Recently Deleted detail strings plus the failed act's message through receipt lookup. |
| 048 | `285010d9` | `a_partial_checkpoint_names_the_actual_uncovered_paths` deletes a folder containing a sparse oversized file and a link and verifies each path and reason. |
| 051 | `d8b161f2`, `11997d75` | Window action `recovery` clicks Delete Now and verifies that the payload stays until confirmed. Confirmation produces one act. The core test checks selective erasure, repeated deletion and Held entries. |
| 052 | `4a3f2368` | `retention_holds_a_payload_past_the_release_walk_budget` creates 65,537 entries, expires the record and verifies the original payload survives with the Held reason. The direct Delete Now path tests the same bound. |
| 053 | `13f4549a` | The recovery boundary assertion measures exactly at 65,536 entries, then checks the approximate flag past that limit. |
| 054 | `b89d3323`, `4aded272`, `2752190d` | The host restores a symlink and the window journey restores an oversized regular file while a real Worker turn stays running. History restore and removal preserve their work fences. |
| 136 | `b7cd1c66` | Window action `templates` qualifies the existing model ranking path. The peer returns two templates in reverse catalog order. Info displays just those two and its first switch enables the corresponding durable declaration. [Recommendations](recommendations.png) |

## Automation contract

The shared capacity fix has no separate register ID. Commit `cebe5b1f` gives timed, watch and manual admissions one FIFO and pins each waiting admission to the reviewed declaration and grant. Launch writes its accepted receipt before claiming a scheduled slot or executing a step. A capacity-one test holds a real Files hop in History, queues an interval and then Run Now, and checks their execution order. It also disables a waiting declaration before a slot frees and checks for a skipped result and no file effect. The normal service uses 64 slots. Commit `fb5ce9fd` verifies overlapping slot receipts and both missed one-time policies while the FIFO is full.

| Contract clause | Evidence and remaining work |
| --- | --- |
| Declarations, grants and lifecycle | The first pass verifies exact grants and normalized digests, proposal validation, missing-folder suspension, deletion reservations, and store-damage isolation. This pass rechecks grant and provider readiness when a queued admission reaches the head. `harness_protocols` and the Engine suite reran these paths. |
| Intervals and `ifMissed` | The Engine suite covers durable cadence, deterministic stagger, a one-time claim after a crash, and missed-slot behavior. A recurring slot overlapping its own active run writes a skipped result and advances cadence. An overlapping one-time slot writes a separate skip receipt and launches after the manual copy settles. |
| Folder changes and follow-up | The Engine and protocol fixtures cover extension filters, top-level observation, baselines, rename attribution, catch-up after Turn Off, and one follow-up for unreported changes. The new FIFO test drives a timed occurrence and Run Now. The watch trigger uses the same admission function. |
| Bounds, sleep and Quit | Tests cover the shared slot bound, skipped hop receipts, request placeholders and the modeled logind suspension/catch-up flow. A queued one-time slot using `run` survives sleep and is admitted once on wake. A queued slot using `skip` records the skipped run and completed Automation. Run Now during suspension records a skipped result. Physical suspend/wake and system clock changes were outside the observation session. |
| Ordered effects and receipts | Protocol journeys verify History-backed Files copies, causal receipt data, stopping live hops, skipped later hops after a failure, and partial results. The experimental `automation_run` kernel task described in the release is absent from the preview. The preview also populates its run status index from the journal on startup. The release limits live status to the current app session. The installed release also differed from the preview on receipt order in the paired CLI journey. [Run index initialization](../../../../crates/amplefile-engine/src/automations.rs#L225) |

## Remaining findings and review notes

[Inventory by area and severity](inventory.md) lists every initially open finding and its disposition. The partial and blocked register lists are both empty.

- **041** — The window issues a transfer-level receipt. Release parity needs per-row `files.delete` calls and receipts for the source side of outbound moves, including failures. [Window transfer](../../../../crates/amplefile-host/src/window.rs#L234)
- **012** and **026** — The connect entry still gates the path through its current resolver and has outstanding refusal text. [Connect](../../../../crates/amplefile-core/src/connect.rs#L133)
- **016** and **022** — The shared ignore loader still uses Gitignore rules. The release's act and matching forms need their own targeted contract coverage. [Ignore loader](../../../../crates/amplefile-core/src/checkpoint.rs#L644)
- **074** — Index progress and the final write batch still need a restart contract for partial first-scan durability. [Index synchronization](../../../../crates/amplefile-core/src/checkpoint/smart_search/sync.rs)
- The Standard Folder result now carries encountered Connected Folders. The window still has its separate All Connected Folders search route. [Window search](../../../../crates/amplefile-desktop/src/search.rs)
- The recovery confirmation uses the stock prompt. Its fixed-width body can truncate the text shown in the native window.

The old `reviewed_permanent_deletion_pins_one_payload_and_refuses_held_records` test was replaced because it required a second review-token act. The replacement checks that direct Delete Now erases only the selected entry, rejects a second erasure of the same id, and preserves Held payloads. The mixed-kind Replace fixture now includes a link so its Recently Deleted assertion exercises an actual capture gap. The Related test uses a Git-ignored directory to keep checking index policy under the release's directory-only Git ignore behavior. The suspension contract now expects a receipted skipped Run Now from the product entry point.

Production changes outside the domain crates are limited to the desktop's existing input and action paths for Role, ordinary Chat replies, and Recently Deleted. The CLI crate ran in verification and has no source changes in this lane.

## Reproduction

The workspace check and window build succeeded. The five complete crate suites reported 284 passing tests, 11 ignored, and zero failures. The Engine's separate harness protocol runner passed. All eight X11 journeys passed against the final binaries. Cargo reported the existing future-incompatibility notice for `proc-macro-error2`.

Run Cargo with the cached toolchain and a disposable profile. On this Fedora lane, `target/lane-tools/lib` supplies the existing linker symlink for `libxkbcommon-x11`. Formatting was applied to the edited regions to keep unrelated baseline formatting out of the lane.

```bash
mkdir -p target/domain2-check
run=$(mktemp -d "$PWD/target/domain2-check/cargo-XXXXXX")
mkdir -p "$run"/{home,config,data,cache,tmp,profile}
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$run/home" XDG_CONFIG_HOME="$run/config" XDG_DATA_HOME="$run/data"
export XDG_CACHE_HOME="$run/cache" TMPDIR="$run/tmp" AMPLEFILE_DESKTOP_STATE_DIR="$run/profile"
export LIBRARY_PATH="$PWD/target/lane-tools/lib"
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --no-fail-fast --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-desktop -p amplefile-cli
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
git diff --check 717d7df1..HEAD
```

Run window scenarios sequentially so the disposable Xvfb sessions receive separate displays.

```bash
mkdir -p target/domain2-check
for action in rename move answer identity disconnect role recovery templates; do
    run=$(mktemp -d "$PWD/target/domain2-check/$action-XXXXXX")
    bash benchmarks/native/product-parity/domain2/run-window.sh "$run" target/debug "$action"
done
```

The release observation used the existing Settings driver.

```bash
run=$(mktemp -d "$PWD/target/domain2-check/release-XXXXXX")
mkdir -p "$run"/{home,config,data,cache,runtime,profile}
chmod 700 "$run/runtime"
export HOME="$run/home" XDG_CONFIG_HOME="$run/config" XDG_DATA_HOME="$run/data"
export XDG_CACHE_HOME="$run/cache" XDG_RUNTIME_DIR="$run/runtime"
export AMPLEFILE_DESKTOP_STATE_DIR="$run/profile" PYTHONDONTWRITEBYTECODE=1
unset WAYLAND_DISPLAY WAYLAND_SOCKET
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' \
    /usr/bin/python3 benchmarks/native/product-parity/settings/window.py "$run" release "$PWD"
```

### Paired CLI file and Automation effects

The installed RPM was `amplefile-desktop-0.4.1-1.x86_64`. The stock `release-mutate` run reached a successful Files delivery, then stopped at the driver's newest-first check for Automation receipts. A scratch copy of the driver logged that same predicate and continued. It reported false for the release and true for the preview. The unmodified comparator matched all 26 CLI envelopes, field shapes and exit results from that diagnostic pair. The stock driver's receipt order assertion remains a qualification difference. [Comparison](paired-effects-comparison.json) · [Driver check](../../window/src/bin/profile_journey/mutations.rs#L252)

```bash
cargo build --locked --offline -j 3 --manifest-path benchmarks/native/Cargo.toml --target-dir target --bin compare_contracts
cargo build --locked --offline -j 3 --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --bin profile_journey
```

Use separate disposable profile roots with an empty `Linux test folder` and a `fixture.json` containing `{"schema":"amplefile.linux-installed-fixture.v1","complete":true}`. Give each run the same private session setup as the release observation, with separate HOME and XDG directories. The driver creates its working files and two registrations through the installed CLI.

```bash
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' target/debug/profile_journey \
    release-mutate /opt/AmpleFile/amplefile-desktop /opt/AmpleFile/bin/amplefile "$release_profile" "$run/release.json"
dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' target/debug/profile_journey \
    native-mutate "$PWD/target/debug/amplefile-desktop" "$PWD/target/debug/amplefile" "$native_profile" "$run/native.json"
target/debug/compare_contracts "$run/release.json" "$run/native.json" "$run/comparison.json"
```
