# Domain parity against Linux 0.4.1

The lane started with 129 open BE-DOM findings. The installed release and the native preview ran on private 1280 × 800 Xvfb displays with separate D-Bus sessions and disposable profiles. The native window driver enabled AT-SPI, pressed Settings controls and checked CLI or filesystem state. No production profiles or provider accounts were used. Harness journeys use local protocol peers.

The corrupted Automation store disables Automations and leaves the file manager available. Both windows show the same refusal text. The release adds an Electron IPC prefix and keeps Limits visible. The preview shows the refusal and Try Again. The CLI carries the same text with a different error code. The proposal journey verified a 2 MiB proposal before any authority was created, then turned on a folder trigger and an interval in Settings. The missing-folder problem, watch state and next scheduled time are visible in the captures. [Release error](release-damaged.png) · [Preview error](native-damaged.png) · [Proposals](native-proposals.png) · [Folder watch](native-watch.png) · [Next interval](native-interval.png)

## Closed

All numeric IDs below have the prefix `BE-DOM-`.

| ID | Commit | Regression evidence |
| --- | --- | --- |
| 002 | `d2910695` | `connect_replaces_invalid_metadata_without_touching_content` connects a folder containing a broken manifest and checks both the replacement manifest and unchanged user bytes. |
| 003 | `6871f760` | `host_actions_repair_registered_manifest_and_keep_the_portable_id` repairs the registered id through repeated Window and CLI host actions. A private window launch on a registered folder with no manifest verifies the file is recreated with the same id and the folder bytes are preserved. |
| 004 | `c93e8295` | `startup_recovers_a_released_managed_folder_claim` starts the host against a released pending claim, verifies intact recovery and checks that a newer occupant survives. |
| 036 | `14c6e752`, `8b16499c` | The host restores a released-style Agent Chat with exact bytes and collision refusal. Xvfb Settings restores that released payload and the Agent displays its message. The real Chats menu moves another disposable transcript into Recently Deleted with the exact bytes and `agent.chat.delete` reason. [Restore](native-agent-restore.png) · [Menu](native-agent-menu.png) · [After Delete](native-agent-deleted.png) |
| 064 | `f4bb2207` | `history_retention_loses_only_unreferenced_objects` captures distinct full versions, checks the default and configured bounds, and distinguishes shared objects from expired objects. |
| 065 | `9788f068` | `turn_checkpoints_keep_ordinary_versions_when_names_cannot_be_restored` captures ordinary versions with unrepresentable neighbor names and checks that those names are skipped. |
| 103 | `d822090c` | `harness_protocols` leaves the real Worker request waiting, settles the Automation with the needs-an-answer detail and skips subsequent steps. |
| 105 | `34980cba`, `f7737cb`, `3723e44`, `d158035`, `0e85289` | The protocol journey settles a failed turn followed by a successful answer and keeps an earlier report readable before and after restart. The retention fixture also opens historical rows without turns. |
| 106 | `55506a0c` | `skip_watch_rebaselines_after_sleep_and_a_failed_scan` exercises real arrivals before, during and after simulated sleep and a temporarily unavailable watched directory. |
| 107 | `9525dc8f` | `harness_protocols` inspects the prompt on the provider wire and the saved human-visible message. |
| 108 | `cbcc8962` | `damaged_automation_authority_leaves_the_host_available` verifies a real file act and the exact Automation refusal. Try Again repeats that refusal in the Xvfb window. |
| 110 | `b126447e` | `harness_protocols` reads the durable request for both Worker and Agent steps. |
| 114 | `a162ac20` | `suspension_interrupts_active_runs_and_resumes_each_due_slot_once` holds real work, simulates the sleep/wake transitions, verifies blocked admission and admits one missed slot. Physical suspend was outside this run. |
| 115 | `73b892b3` | The Engine checks the `asleep` receipt and the protocol journey checks `off` on disk after an opt-in watch is turned back on. |
| 116 | `7117f274` | `interval_run_takes_an_owed_folder_baseline_before_copying` reopens a profile and runs an overdue interval before the first watch scan. Only the arrival while closed is owed to the watch. |
| 117 | `eb078e5b` | The protocol peer edits the live source between steps. The destination receives the verified post-turn History bytes. A matching skipped capture fails before publication. |
| 118 | `dcf0e42d` | The Automation protocol journey checks the before/after checkpoint ids, labels and count against the Worker's real History. |
| 119 | `b1894a49` | The journey disconnects a pinned provider before Run Now. Its first Files step leaves the source and destination untouched. |
| 120 | `301b5004` | The journey refuses a past and an eleven-year-ahead one-time declaration when turning them on. |
| 121 | `d592691c` | A second manual run gets its own skipped receipt while the first run stays active. Replaying the second request returns the same receipt. |
| 122 | `c1b1b57f` | The failing three-step journey checks the two skipped hop receipts and the exact cause. |
| 123 | `6c1e27c2` | `journal_rotates_after_a_large_active_run_settles` grows a real journal past 16 MiB and checks both the active run and retained terminal receipt. |
| 125 | `90081500` | Engine watch tests and the native Settings journey check live `fileWatch` and `nextScheduledAt` through the CLI and in the window. |
| 126 | `27411ed2` | `proposals_report_missing_folders_and_expired_times_and_keep_large_messages` covers the bounds and exact refusal. The window renders the 2 MiB proposal under Ready to Turn On and the missing-folder reason beside the invalid proposal. |
| 130 | `9c31b0df` | The Automation contract refuses a changed-files placeholder when the trigger is an interval. |
| 131 | `0e4739c5` | The Automation contract holds a real Chat turn and checks its id in the terminal Stop receipt. |
| 132 | `e4a28f9f` | A real Worker reports partial while held. The run settles partial, and its hop and Settings history retain the summary. |
| 133 | `24771d7f` | The protocol journey verifies saved watch snapshots survive disable and are removed when a watch is retired. |
| 134 | `a162ac20`, `4bd70fa`, `3723e44` | The restart test writes an actual past interval anchor, reopens the service and checks the exact missed slot with cause `resume`. |
| 135 | `dd665bf2` | The Automation contract checks the exact completed one-time refusal and the off and suspended variants. |

## Partial

| ID | Commit | Evidence and remaining work |
| --- | --- | --- |
| 034 | `50555337` | A live Worker journey renames via the CLI and the host's Window action and verifies both restore points. The actual X11 rename gesture is unverified. [Host journey](../../../../crates/amplefile-host/tests/desktop_session.rs#L1561) |
| 035 | `01740016`, `17f81ca` | The same journey moves within a Connected Folder via both host paths. The transfer test also verifies a same-folder merge, targeted restore and the outbound reservation. The actual X11 drag is unverified. [Transfer test](../../../../crates/amplefile-core/tests/transfer.rs#L251) |
| 104 | `346f8f40` | The protocol fixture replies through the ordinary message path and checks the request id, continuation task, separately scoped Chat and replay. The actual window text-entry journey is unverified. [Protocol fixture](../../../../crates/amplefile-engine/tests/harness_protocols.rs#L1342) |
| 124 | `1ae278d2` | A real registry disconnect for an idle referenced folder stops the active run in another folder and records suspension. The settled-deletion reservation still refuses removal of a folder with unfinished request work. The two behaviors need an explicit disconnect-versus-delete decision for the broader reproduction. [Folder removal](../../../../crates/amplefile-engine/src/automations.rs#L1460) |
| 129 | `526af426` | The detector covers a renamed and edited file and a replacement at a name vacated by a move to another visible watched path. Identity across a departure outside the watched set and every same-path replacement is still unverified. [Watch comparison](../../../../crates/amplefile-engine/src/automation_watch.rs#L173) |

## Open findings

These items remain open for a later pass. Their IDs are grouped by register area. No implementation was attempted for these IDs in this pass.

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
| Automations | 136, 139 |
| Jobs | 138 |

The scheduler still coalesces missed interval slots and checks admission capacity without a durable FIFO or deterministic launch stagger. The declaration digest still uses Rust's JSON formatting and ASCII ordering. Matching the released digest needs release vectors for JS number encoding and locale collation, then a released-store load check. Managed recovery covers a surviving release claim. A release payload that was already published with no remaining claim needs separate matching. [Scheduler](../../../../crates/amplefile-engine/src/automations.rs#L1294) · [Declaration digest](../../../../crates/amplefile-engine/src/automation_declaration.rs#L405) · [Managed claim recovery](../../../../crates/amplefile-core/src/managed_recovery/released.rs)

## Scope

Changes outside the owned domain modules are limited to desktop adapters for opening a registered folder, displaying Automation details, and deleting or restoring Agent Chats. The register was left for the coordinator. The manifest test's malformed-manifest refusal was replaced with a repair check, while its pending-removal assertions remain. Transfer and request tests now preserve the released same-folder and latest-turn behavior and keep their prior restore and retention assertions.

## Final checks

The commands ran with private HOME and XDG paths and the lane's existing library path. The workspace check and the four touched crates' suites passed. Cargo reported its existing future-incompatibility notice for `proc-macro-error2`. The suite retains its environment-specific ignored tests.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --no-fail-fast --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-desktop
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
git diff --check 9591f1b0
```

The formatting commit is `8c5e205`. Repository-wide formatting output outside the scoped changes was restored. The final window captures use the isolated driver with Xvfb, a private D-Bus session, lavapipe and AT-SPI. The release image is reduced to 960 pixels wide for this record.
