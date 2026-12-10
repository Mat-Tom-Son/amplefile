# Domain parity pass 4 against Linux 0.4.1

The starting branch was `fecbcefb`. This pass read the open and partial BE-DOM
findings, the domain3 inventory, the merged follow-ups and the tagged source.
The register remains with the coordinator. See the [observed window results](window-results.json).

```python
from itertools import groupby
import json

rows = json.load(open("benchmarks/native/parity-register/register.json"))["findings"]
rows = (row for row in rows if row["slice"] == "BE-DOM" and row.get("status") in {"open", "partial"})
for area, group in groupby(sorted(rows, key=lambda row: (row["area"], row["severity"], row["id"])), key=lambda row: row["area"]):
    print(area, ", ".join(f'{row["id"]} ({row["severity"]})' for row in group))
```

There were 37 open findings and no open P1 entries. The prior inventory
marked 012 and 094 partial. The four packaged reader findings remain blocked.

## Closed

All numeric identifiers here have the prefix `BE-DOM-`.

| ID | Commit | Evidence |
| --- | --- | --- |
| 016 | `e3e80f2b` | The real Engine process accepts an ignore and an unignore act, saves a versioned rule file in the owning profile, records a receipt, and hides and restores the file in search. The accepted act uses `FolderAct::SetIgnored`. The window has no new ignore controls. |
| 020 | `282caf3c` | CLI process tests assert the named flag, byte-preserved Role, error category and exit status. Core checks field-specific purpose, entry and list bounds including UTF-16 length. |
| 021 | `f15989b6` | Malformed JSON, bad fields, older and newer versions, oversized metadata and a symbolic link stay intact. The CLI checks the newer-version conflict and its exact text. |
| 022 | `b53508eb` | Real live and ranked results test the leading slash, literal brackets and the 500-rule limit. The table also checks normalization, descendant matching and precedence. |
| 044 | `d2461fc3`, `8e697027` | The Linux plain-rename fallback claims files and folders and detects an occupied or retargeted name. The test injects a destination swap inside the real claim and exercises filesystem effects. The paired X11 preview ran the normal atomic rename path. |
| 046 | `7d32ba7b`, `8e697027` | A real cross-volume Cut with a 100 MiB-plus file lands a copy, places the original in Recently Deleted, reports the entry and restores the original in full. |
| 060 | `7d32ba7b` | The preview preserves an original when its cross-volume copy lacks hard-link identity or other verified metadata. The documented deviation is backed by the real hard-link test in `transfer.rs`. |
| 068 | `02d4a08d` | The Worker protocol journey observes oversized-file counts before and after the turn and a checkpoint storage failure on the live turn. The private X11 window exposes both notices through AT-SPI. |
| 069 | `4d8c66c8` | Inotify observes the same-mount stage under machine-local History and verifies that the Connected Folder never acquires a stage. The preview documents the in-folder stage across mounts to preserve rename-based rollback. |
| 077 | `5cedbf9b` | Real Agent transcripts update through the Smart Search service. The core journey checks the active request cutoff, separation from Worker Chats, deletion, and erasure by the master switch. The product tool fixture calls Agent recall through a running Agent. Agent meaning uses the shared embedding pipeline. The Agent journey exercised Words with the local fixture. |
| 086 | `1c6e1c1c` | History names unchanged turns, later edits and previously online-only originals separately. The test reads the safety checkpoint’s label and verifies the retained files. |
| 090 | `17f6ce33` | Bounded search pages wait for full log validation. Live and ranked search find a text log with a sparse NUL and leave a binary log with late NULs out. |
| 099 | `87483b02` | A real walk visits a tree with 50,001 files and reports `walk.stoppedBy: "files"`. The fixture seeds the cache from an unchanged hard-linked file to avoid redundant durable writes. |
| 102 | `7cfc5b8b` | The ranked call on an opted-out Connected Folder returns the exact disabled-folder message. The master switch test verifies its separate Settings message. |

## Merge review

The review merged `codex/rust-rebuild` at `f706f7dc` in `a2d7adea`.

| Review item | Status | Evidence |
| --- | --- | --- |
| BE-DOM-069 | Closed in `88ef1cba` | A subprocess exits immediately after full restore withdraws a live file. The fixture runs startup recovery, direct Disconnect, cross-volume startup recovery, and a failed archive followed by retry. It reconnects and restores the Recently Deleted bundle, comparing the original bytes and saved path and checking that the later occupant survives. |
| Occupied index content key | Closed in `3c4efb8a` | Two consecutive refreshes keep the occupied key’s existing chunks, record `unreadable` with `content-key-collision` on the affected file, and return ranked hits for the original and another file. |
| BE-DOM-044 | Implementation complete in `bb7c7c4d`; mounted NFS qualification pending | The fallback runs only on a single Linux NFS mount after the atomic flag is rejected. The subprocess fixture exercises real file and folder claims and verifies startup removes unchanged empty claims while preserving edited, replaced, filled and unrecorded entries. No NFS volume was mounted for an end-to-end test. [Linux NFS rename implementation](https://github.com/torvalds/linux/blob/master/fs/nfs/dir.c#L2601-L2613) |
| BE-DOM-077 | Closed in `a83842b3` | In `linux-0.4.1`, `src/local/index/preferences.ts` defaults the Agent scope to on, and `src/local/api/recall.ts` creates the index on the first `my-chats` recall. Startup, settled turns and Chat changes schedule refreshes after the index exists. The Rust tests check a fresh profile with no opted-in Connected Folders, the global switch, Chat changes through the real background service, and exclusion of the current Chat or request. |

The isolated 1280 × 800 restore interruption journey verified the Engine
startup entry, Disconnect and reconnect, the note in Settings, and
byte-for-byte recovery through the window’s **Restore** button. It also
verified that a later occupant at the original path kept its bytes. The
existing recovery driver passed two History restores, four row receipts,
restore during a running Worker, and **Delete Now**.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --locked --offline -j 3 --all-targets -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -p amplefile-platform -p amplefile-clipboard -p amplefile-computer -- -D warnings
cargo test --locked --offline -j 3 -p amplefile-core -p amplefile-host -p amplefile-engine -p amplefile-cli
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli
bash benchmarks/native/product-parity/domain4/history-window.sh "$work" target/debug --restore-interruption "$core_test_binary"
bash benchmarks/native/product-parity/domain2/run-window.sh "$recovery" target/debug recovery
```

For the two window drivers, use separate fresh directories under `target/`
for `work` and `recovery`. Use the `target/debug/deps/amplefile_core-…`
library test executable from Cargo’s test output for `core_test_binary`.
The complete suites passed 289 tests and 34 custom harness journeys.
Cargo reported 12 configured ignores and a future-incompatibility notice
for the existing `proc-macro-error2` dependency. Strict backend Clippy
passed. Formatting changes from the merge in unrelated desktop files were
left out of the review.

## Partial and remaining

| ID | Work remaining |
| --- | --- |
| 012 | The prior reconnect fixture covers the written path of an existing 0.4.1 registration. A fresh registration through a symlinked ancestor still stores its physical spelling. Source and destination owners need the physical path while portable state keys and names need the written path. [Connect](../../../../crates/amplefile-core/src/connect.rs#L161) |
| 041, 050 | A cross-volume Connected Folder Cut now releases its source through the delete path after publication. It still uses the batch receipt. Item-level departures, window reads and plain-folder receipt exclusions need changes spanning transfer execution and host admission. [Window transfer](../../../../crates/amplefile-host/src/window.rs#L254) |
| 094 | The active refresh lease is visible and covered by the existing Smart Search integration suite. Queued and due work still need to be projected by the index service. [Ranked coverage](../../../../crates/amplefile-core/src/checkpoint/smart_search/rank.rs) |
| 100 | The starting branch already requests eight Best Matches in the file window. The existing combined search window evidence covers the heading and grouping. This pass leaves the exact window count pending a focused visual qualification. [Window ranked request](../../../../crates/amplefile-desktop/src/search.rs#L952) |
| 024, 027, 028, 029, 030 | Nested refusal wording and route, portable modes, reserved or unencodable root paths, and staging name visibility still differ. [Connect](../../../../crates/amplefile-core/src/connect.rs#L161) · [Visibility](../../../../crates/amplefile-core/src/folder.rs#L53) |
| 049, 055, 057, 058, 059, 061, 063 | Batch-delete restore points, act-specific settled refusals, Trash re-listing and item capabilities, legacy Trash directory modes, copy attributes, and the Compress item bound remain. [Recovery](../../../../crates/amplefile-core/src/checkpoint/recovery.rs) · [Window actions](../../../../crates/amplefile-host/src/window.rs#L254) · [Archives](../../../../crates/amplefile-core/src/checkpoint/entries/conflicts/archive.rs) |
| 084, 085 | Restore preview and detailed restoration refusal strings remain. Preview needs to reuse the restore plan with a read-only capture. [Restore](../../../../crates/amplefile-core/src/checkpoint/restore.rs) |
| 089, 093, 128, 138 | Standard Folder search budgets and ordering, Worker recall coverage text, request limit wording and job journal compaction and attribution remain. [Search](../../../../crates/amplefile-core/src/checkpoint/search.rs) · [Recall](../../../../crates/amplefile-engine/src/recall.rs#L68) · [Requests](../../../../crates/amplefile-engine/src/requests.rs#L785) · [Jobs](../../../../crates/amplefile-engine/src/jobs.rs#L330) |

**Blocked 079, 080, 081 and 095.** Binary Word and PowerPoint, iWork, the AVIF
reader and fallback label OCR still require qualifying packaged readers.

## Automations and follow-ups

| Contract | Current evidence and remaining qualification |
| --- | --- |
| Declarations and authority | Existing digest vectors and protocol journeys cover inert proposals, exact enablement, revocation, pinned model preflight and the ordered hops. The release parses declared source paths before the copy hop checks the actual basename. This pass matches the copy hop’s refusal text without invalidating a saved grant. Unpinned steps already bypass admission discovery and resolve their ordinary model at execution. |
| Schedules and missed slots | The trigger suite covers run-now, intervals, exact one-time slots, stagger, skipped overlaps and restart. Interval catch-up collapses to the latest eligible slot. One-time run and skip apply to the recorded exact occurrence. A queued or interrupted one-time occurrence keeps its recorded identity. |
| Folder-change triggers | Snapshot fixtures cover path and stat-only watches, debounce, cooldown, skip baselines and one catch-up from a saved snapshot. Declarations enforce 1 to 3,600 seconds of debounce, up to 10,080 minutes of cooldown and up to 256 extensions. |
| Changes during runs | The protocol fixture covers one coalesced follow-up, rename and output provenance, and changes made outside the run lineage. Startup and resume tests exercise the saved snapshot and running marker. |
| Limits, sleep and wake | The Engine admits up to 64 runs. Folder watches bound files, visited entries and depth. FIFO and overlap are qualified at capacity one. Linux listens for logind PrepareForSleep and has a suspend-inclusive-clock fallback. Modeled sleep and wake cover queued and active work. Physical suspend and manual clock changes remain unqualified. |
| Storage and privacy | Declarations, grants, cadence and receipts live in the profile. Chat steps write their declared, expanded messages to the destination Chat. The ordered handoff tests use saved file bytes and record each hop. |
| Engine and Settings projections | The experimental kernel `automation_run` projection and Settings’ re-registration wording remain. The preview’s human-readable receipts intentionally show the latest 50 in append order. |

The starting branch already persists evidence of partial cross-volume
removal, retries published managed transfers after repeated failures, and
performs duplicate verification outside its application locks. The existing
managed recovery tests exercise all three. Host receipt target normalization
and UUID version and variant validation were also present at the start.

This pass moved Computer Control sharing cleanup outside both folder-removal
guards, reduced embedding to one ownership and preference recheck per commit,
and guarded existing chunks against content-key collisions. The job
continuation fixture gives its shell the same deadline as the delivery wait.
The first-index memory and query-volume follow-up and additional
Computer Control revocation journeys remain.

The desktop edits are limited to rendering and updating History notices. The
CLI edits are limited to Role argument validation and its process test. Cargo
already locked the regex version reused by the ignore matcher.

## Window evidence

The existing domain3 paired drivers passed on private X11 desktops at
1280 × 800. Both applications copied the ordinary project settings and excluded
portable identity. The native file window also passed its portable timestamp
and F2 rename checks. The History driver observed both released notices on the
running Worker Chat. The existing recovery driver restored two History points,
observed four row receipts, restored while a Worker ran, and completed Delete
Now. The existing Role pointer fixture timed out opening Customize. The
real host editor conflict and the CLI Role contracts passed.

```sh
for mode in release preview; do
    run=$(mktemp -d "$PWD/target/domain4-check/$mode-XXXXXX")
    bash benchmarks/native/product-parity/domain3/run-window.sh "$run" "$mode" target/debug
done
run=$(mktemp -d "$PWD/target/domain4-check/history-window-XXXXXX")
bash benchmarks/native/product-parity/domain4/history-window.sh "$run" target/debug
```

The ignore matcher uses Rust Unicode scalar characters for `?`. The release's
JavaScript expression counts UTF-16 code units, which can differ for an
astral character. [Ignore matcher](../../../../crates/amplefile-core/src/checkpoint/ignore_rules.rs#L53)

Model-pin checks can still wait on the full harness catalog while the
Automation state is locked. The unpinned case already exits before that
check. [Model preflight](../../../../crates/amplefile-engine/src/automations.rs#L488)

## Verification commands

Cargo used a disposable Home, XDG and temporary directory, the cached
toolchain, and the lane’s existing linker library path. The workspace check
reports the existing `proc-macro-error2` future-incompatibility advisory. All five complete crate test suites passed, including 34 reports from the
Engine’s custom protocol runner. Strict Clippy passed for Core, Engine, Host
and CLI. The desktop binary Clippy run completed with existing warnings. The
all-target strict Clippy run including the desktop encounters pre-existing
warnings and the non-octal permission lint in the window-smoke example.
[Window-smoke lint location](../../../../crates/amplefile-desktop/examples/window-smoke/file_navigation.rs#L531)
[Existing update warning](../../../../crates/amplefile-desktop/src/chat_updates.rs#L123)

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --all-targets --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-desktop -p amplefile-cli -- -D warnings
cargo test --no-fail-fast --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-desktop -p amplefile-cli
cargo clippy --all-targets --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-cli -- -D warnings
cargo clippy --locked --offline -j 3 -p amplefile-desktop --bin amplefile-desktop
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
git diff --check fecbcefb..HEAD
```
