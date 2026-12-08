# Domain parity against Linux 0.4.1

The lane started with 129 open BE-DOM findings. Of that set, 33 are verified closed, three are partial, and 93 remain open. The merged register already marks 036 closed. The installed release and native preview ran on private 1280 × 800 Xvfb displays with separate D-Bus sessions and disposable profiles. The native window driver enabled AT-SPI, pressed Settings controls and checked CLI or filesystem state. Harness journeys use local protocol peers.

The corrupted Automation store leaves the file manager available. Settings shows the authority error in a card, with Try Again and Limits. The CLI returns `unavailable` and a receipt for the same error text. The release adds an Electron IPC prefix. The proposal journey verified a 2 MiB proposal before any authority was created, then turned on a folder trigger and an interval in Settings. [Release error](release-damaged.png) · [Preview error](review-damaged-native.png) · [Preview Limits](review-damaged-limits.png) · [Proposals](native-proposals.png) · [Folder watch](native-watch.png) · [Next interval](native-interval.png)

## Merge review

Merge `d8f6743` integrates `codex/rust-rebuild` at `ee8830e7`. The conflict resolutions preserve the Settings lane’s typed theme roles, shared Automation inspector and per-folder Smart Search detail. The merged Engine keeps its released turn context and adds the title and unattended instructions in that context for Automation steps. The domain watch projections, precise model refusals and stopped-task receipt evidence also survive. The Agent lane’s popover and history own deletion and draft cleanup. Its host route uses the shared, directory-pinned recovery implementation.

Conflicts also touched core exports and recovery, desktop Agent and file views, Engine collaboration, and the protocol fixture. Core exports include Search attention and History handoffs. The host preserves the Agent lane's separate settlement path and deduplicates the delete command. Protocol fixtures check the released context, durable occurrence claims, and the domain's exact one-time completion refusal.

Merge `7274a01` integrates the CLI lane through `3baf025d`. The host conflict resolution keeps login-environment discovery, the private Engine endpoint, and scheduler continuity after the last window closes. Domain folder reservations and recovery remain on the shared host paths.

The protocol fixture's unpinned Automation discovers local AI agent apps. A scripted Claude executable that waits eight seconds reproduced the five-second panic while the fixture's Codex peer was ready. The earlier upstream Stop fixture only ran direct Worker and Agent turns. Commit `5b72c08` enables only the scripted Codex provider in the disposable fixture profile, keeping normal unpinned model selection in the Automation journey. The same slow executable on `PATH` then passed the full protocol fixture.

## Closed

All numeric IDs below have the prefix `BE-DOM-`.

| ID | Commit | Regression evidence |
| --- | --- | --- |
| 002 | `d2910695`, `8688df0` | `connect_replaces_invalid_metadata_without_touching_content` connects a folder containing a broken manifest and checks both the replacement manifest and unchanged user bytes. The permission fixture also verifies that unreadable bytes and their portable id survive a refused connection. |
| 003 | `6871f760`, `8688df0` | `host_actions_repair_registered_manifest_and_keep_the_portable_id` repairs the registered id through repeated Window and CLI host actions. A private window launch on a registered folder with no manifest verifies the file is recreated with the same id and the folder bytes are preserved. |
| 004 | `c93e8295` | `startup_recovers_a_released_managed_folder_claim` starts the host against a released pending claim, verifies intact recovery and checks that a newer occupant survives. |
| 036 | `14c6e752`, `8b16499c`, `a795fbb` | The host restores a released-style Agent Chat with exact bytes, collision refusal and a path-free Chat result. Xvfb Settings restores that released payload and the Agent displays its message. The real Chats menu moves another disposable transcript into Recently Deleted with the exact bytes and `agent.chat.delete` reason. [Restore](native-agent-restore.png) · [Menu](native-agent-menu.png) · [After Delete](native-agent-deleted.png) |
| 064 | `f4bb2207`, `fd1ceff`, `8ff1641`, `a511f12` | `history_retention_loses_only_unreferenced_objects` captures distinct full versions, checks the default and configured bounds, and distinguishes shared objects from expired objects. History prunes beyond the retention window while a retained unreadable manifest suspends the object sweep. Collection resumes when that manifest ages out. Readable damaged manifests protect named hashes, and a failed delete preserves older History. |
| 065 | `9788f068` | `turn_checkpoints_keep_ordinary_versions_when_names_cannot_be_restored` captures ordinary versions with unrepresentable neighbor names and checks that those names are skipped. |
| 103 | `d822090c` | `harness_protocols` leaves the real Worker request waiting, settles the Automation with the needs-an-answer detail and skips subsequent steps. |
| 105 | `34980cba`, `f7737cb`, `3723e44`, `d158035`, `0e85289` | The protocol journey settles a failed turn followed by a successful answer and keeps an earlier report readable before and after restart. The retention fixture also opens historical rows without turns. |
| 106 | `55506a0c` | `skip_watch_rebaselines_after_sleep_and_a_failed_scan` exercises real arrivals before, during and after simulated sleep and a temporarily unavailable watched directory. |
| 107 | `9525dc8f` | `harness_protocols` inspects the prompt on the provider wire and the saved human-visible message. |
| 108 | `cbcc8962`, `fb985809` | `damaged_automation_authority_leaves_the_host_available` verifies a real file act and the exact Automation refusal. The Xvfb window keeps Limits available after Try Again, and the real CLI returns `unavailable` with a receipt. |
| 110 | `b126447e` | `harness_protocols` reads the durable request for both Worker and Agent steps. |
| 114 | `a162ac20`, `1a2699a` | `suspension_interrupts_active_runs_and_resumes_each_due_slot_once` holds real work, simulates a missed logind wake notification, verifies blocked admission and admits one missed slot via the clock. Physical suspend was outside this run. |
| 115 | `73b892b3` | The Engine checks the `asleep` receipt and the protocol journey checks `off` on disk after an opt-in watch is turned back on. |
| 116 | `7117f274`, `e3ec06e` | `interval_run_takes_an_owed_folder_baseline_before_copying` reopens a profile and runs an overdue interval before the first watch scan. Only the arrival while closed is owed to the watch. A blocked real registry read leaves Settings responsive and a concurrent disable prevents the stale scan from reviving its watch. |
| 117 | `eb078e5b`, `2304ae4`, `64bb874` | The protocol peer edits the live source between steps. The destination receives the verified post-turn History bytes. A matching skipped file or a non-UTF-8 directory that could contain one fails before publication. The created-files declaration covers the entire Connected Folder and accepts extension filters. The same regression test confirms a separate explicit source path copies its bytes despite the checkpoint gap. |
| 118 | `dcf0e42d` | The Automation protocol journey checks the before/after checkpoint ids, labels and count against the Worker's real History. |
| 119 | `b1894a49` | The journey disconnects a pinned provider before Run Now. Its first Files step leaves the source and destination untouched. |
| 120 | `301b5004` | The journey refuses a past and an eleven-year-ahead one-time declaration when turning them on. |
| 121 | `d592691c` | A second manual run gets its own skipped receipt while the first run stays active. Replaying the second request returns the same receipt. |
| 122 | `c1b1b57f` | The failing three-step journey checks the two skipped hop receipts and the exact cause. |
| 123 | `6c1e27c2`, `9e2e722` | `journal_rotates_after_a_large_active_run_settles` grows a real journal past 16 MiB and checks the retained terminal receipt and a single scan across the subsequent burst of appends. |
| 124 | `1ae278d2`, `975dbb2`, `ed151f0`, `d93f954`, `9c5ef4ad`, `1170fbee` | Removal reserves the affected folder before stopping and waiting for its Automation. The real Files-hop test holds a copy in History, asks to remove either endpoint, and verifies admission refusal, byte preservation and suspension. Tick reconciliation shares the same reservation. The host also refuses a disconnect while a separate Worker request is running. |
| 125 | `90081500` | Engine watch tests and the native Settings journey check live `fileWatch` and `nextScheduledAt` through the CLI and in the window. |
| 126 | `27411ed2` | `proposals_report_missing_folders_and_expired_times_and_keep_large_messages` covers the bounds and exact refusal. The window renders the 2 MiB proposal under Ready to Turn On and the missing-folder reason beside the invalid proposal. |
| 129 | `526af426`, `0efb8d5`, `d56d834` | Move, rename and delete verbs record vacated identities for their run. The protocol journey moves a watched file outside its watch and verifies that the new occupant triggers one follow-up. `admitting_another_run_does_not_forget_a_placement` admits a separate real Files run during attribution and checks that only the unrecorded arrival reaches the follow-up receipt. |
| 130 | `9c31b0df` | The Automation contract refuses a changed-files placeholder when the trigger is an interval. |
| 131 | `0e4739c5`, `c018798`, `5b72c08` | The Automation contract holds a real Chat turn and checks its id in the terminal Stop receipt. A real slow Computer Control helper leaves status and admission responsive while Stop drains. The unpinned Automation Chat in the helper fixture uses a private provider catalog. |
| 132 | `e4a28f9f` | A real Worker reports partial while held. The run settles partial, and its hop and Settings history retain the summary. |
| 133 | `24771d7f`, `ed151f0` | The protocol journey verifies saved watch snapshots survive disable and are removed when a watch is retired. Both explicit removal and scheduler reconciliation settle suspension even when a snapshot cannot be deleted. |
| 134 | `a162ac20`, `4bd70fa`, `3723e44`, `b6a39af`, `c09e144` | The restart test writes an actual past interval anchor, reopens the service and checks the exact missed slot with cause `resume`. Two overdue intervals launch in the release’s deterministic stagger order. The protocol test reopens an accepted one-time slot with no durable claim and verifies it settles interrupted with no hop receipts. |
| 135 | `dd665bf2` | The Automation contract checks the exact completed one-time refusal and the off and suspended variants. |
| 139 | `a8bbefc` | Golden SHA-256 vectors from the release cover case, punctuation and numeric values. A store written by the installed 0.4.1 app loads and copies a real file under its original declaration digest. |

## Partial

| ID | Commit | Evidence and remaining work |
| --- | --- | --- |
| 034 | `50555337` | A live Worker journey renames via the CLI and the host's Window action and verifies both restore points. The actual X11 rename gesture is unverified. [Host journey](../../../../crates/amplefile-host/tests/desktop_session.rs#L1576) |
| 035 | `01740016`, `17f81ca` | The same journey moves within a Connected Folder via both host paths. The transfer test also verifies a same-folder merge, targeted restore and the outbound reservation. The actual X11 drag is unverified. [Transfer test](../../../../crates/amplefile-core/tests/transfer.rs#L251) |
| 104 | `346f8f40` | The protocol fixture replies through the ordinary message path and checks the request id, continuation task, separately scoped Chat and replay. The actual window text-entry journey is unverified. [Protocol fixture](../../../../crates/amplefile-engine/tests/harness_protocols.rs#L1709) |

## Open findings

The remaining open findings are grouped by register area.

| Area | IDs |
| --- | --- |
| Connected Folder registry | 005, 009, 012, 017, 026 |
| Connected Folder identity | 006, 007, 008, 028 |
| Managed Connected Folder deletion | 010 |
| Connected Folder appearance store | 013, 019, 032 |
| Role | 014, 015, 020, 021, 031 |
| Ignore rules | 016, 022 |
| Connected Folder watch | 023 |
| Nesting | 024, 025, 027 |
| Path policy and file visibility | 029, 030 |
| Recently Deleted | 039, 040, 048, 051, 052, 053, 054 |
| Act ledger and receipts | 041, 042, 047, 050 |
| File operations | 043, 046, 049, 056, 060, 062 |
| Exclusive rename and settled deletion | 044, 055 |
| System Trash | 057, 058, 059 |
| Extended attributes and archives | 061, 063 |
| History capture, checkpoints, restoration and turn undo | 066, 067, 068, 069, 084, 085, 086 |
| Search, Standard Folder search and Chat search | 070, 071, 072, 073, 087, 088, 089, 090, 091, 092 |
| Smart Search indexing, embedder and scheduling | 074, 075, 076, 099 |
| Recall | 077, 078, 093, 102 |
| Smart Search extraction, OCR and policy | 079, 080, 081, 082, 083, 095, 097 |
| Smart Search ranking, Chats, chunking, window and preferences | 094, 096, 098, 100, 101 |
| Requests | 112, 113, 127, 128 |
| Automations | 136 |
| Jobs | 138 |

Scheduled catch-ups use the release’s deterministic delay and readiness order. At capacity, an eligible scheduled run waits for the next poll and a manual run can still refuse. The shared FIFO for queued manual and automatic admissions is still open. Managed recovery covers a surviving release claim. A release payload that was already published with no remaining claim needs separate matching. [Manual admission](../../../../crates/amplefile-engine/src/automations.rs#L688) · [Scheduled admission](../../../../crates/amplefile-engine/src/automations.rs#L1376) · [Managed claim recovery](../../../../crates/amplefile-core/src/managed_recovery/released.rs)

## Scope

Changes outside the owned domain modules are limited to desktop adapters for opening a registered folder, displaying Automation details, and deleting or restoring Agent Chats. The register was left for the coordinator. The manifest test's malformed-manifest refusal was replaced with a repair check, while its pending-removal assertions remain. Transfer and request tests now preserve the released same-folder and latest-turn behavior and keep their prior restore and retention assertions.

## Final checks

The commands ran with private HOME and XDG paths and the lane's existing library path. The workspace check and the core, Engine, host, desktop and CLI test suites passed. Cargo reported its existing future-incompatibility notice for `proc-macro-error2`. The suite retains its environment-specific ignored tests.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --no-fail-fast --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-desktop -p amplefile-cli
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
git diff --check ee8830e7..HEAD
```

The formatting commits are `8c5e205` and `3ac4d462`. Repository-wide formatting output outside the scoped changes was restored. The final window captures use the isolated driver with Xvfb, a private D-Bus session, lavapipe and AT-SPI. The release image is reduced to 960 pixels wide for this record.

The follow-up review passed the workspace check and the complete Engine, core, desktop, host, CLI and platform test suites after the CLI-lane merge. The filtered protocol command reproduced the pre-fix panic with a slow probe on `PATH` and passed after the fixture isolated its provider catalog. The rebuilt preview also passed the damaged-store Settings and CLI journey in a private Xvfb and D-Bus session.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --locked --offline -j 2 -p amplefile-engine --test harness_protocols
cargo test --locked --offline -j 3 -p amplefile-core --test history
cargo test --locked --offline -j 3 -p amplefile-engine --lib admitting_another_run_does_not_forget_a_placement
cargo test --locked --offline -j 3 -p amplefile-engine
cargo test --no-fail-fast --locked --offline -j 3 -p amplefile-core -p amplefile-desktop -p amplefile-host -p amplefile-cli -p amplefile-platform
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins
git diff --check 3baf025d..HEAD
```

Commit `1aa47aa` formats the Agent adapter and the Automation turn-context signature and call. Unrelated workspace formatting remains outside the lane.
