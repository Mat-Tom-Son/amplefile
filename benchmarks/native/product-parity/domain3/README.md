# Domain parity pass 3 against Linux 0.4.1

The lane started at `4520f3f0` with 67 open BE-DOM findings. [The inventory](inventory.md) lists each finding and its disposition. It includes 26 closed, two partial, four blocked on reader dependencies, and 35 still open. The register remains with the coordinator.

## Closed findings

Each numeric ID has the prefix `BE-DOM-`.

| ID | Commit | Regression evidence |
| --- | --- | --- |
| 009 | `1d8000d0` | `content_acts_update_both_folder_timestamps_and_most_recent_order` checks native host creation, CLI rename, matching registry and portable timestamps, sorting, an unrelated folder, and a refused create. The paired window driver also exercises the preview's F2 rename and compares both records. |
| 010 | `c6a25e21`, `ee12bffe` | `released_managed_root_through_symlinked_config_can_be_deleted_and_restored` preserves bytes, the stored lexical path and History through a full managed deletion and restore. The parent must resolve to the managed-content base. The nested-root and retargeted-ancestor fixtures verify refusal with the original content and registration intact. |
| 013, 032 | `77d3110d` | `newly_created_and_connected_folders_fill_the_starting_palette` checks mixed managed and linked registrations, saturates the released palette, preserves an explicit choice through a move, and keeps a future appearance store intact. The X11 driver also registers twelve folders and opens one in the window. |
| 017 | `6be70795` | `legacy_app_state_removed_intent_finishes_without_erasing_the_linked_folder` recovers a saved legacy intent and reconnects the same portable id. |
| 019 | `0ba85fb2` | `appearance_reads_release_banner_names_with_case_and_whitespace_normalized` reads the appearance file through the public API and checks a normalized and an unknown banner name. |
| 023 | `f0fb11ed`, `11dcdc74` | `index_watch_capacity_is_shared_and_rebalanced_between_folders` makes real nonrecursive watches and checks that joining and leaving folders redistribute the budget. The cap shares one eighth of the Linux limit, up to 8,192 watches for the index service including the profile watcher. Window and index subscriptions have separate owners. |
| 025 | `c5e07bc1` | `managed_removal_and_restore_keep_identity_chat_history_and_new_occupants` now checks the released nested-registration refusal and conflict category, then disconnects the child and verifies the parent's recovery. |
| 026 | `1e0c01ee` | The core compatibility suite asserts root, symlink, missing folder, duplicate portable identity, active removal and app-data refusal text. The duplicate fixture still checks that the originals remain byte-for-byte intact. |
| 031 | `85500d87`, `48c5433a` | Requalification of the earlier Role work. `role_editor_guards_changed_fields_and_clears_one_list_without_losing_other_edits` changes Purpose through a separate CLI action while the editor holds the original. A stale Purpose write refuses, and a different list edit preserves the newer Purpose. [Earlier X11 evidence](../domain2/README.md) |
| 043 | `df2508b7`, `57b46427` | The isolated release and preview windows copy the same ordinary project tree. Both retain exact harness and project settings and omit portable identity. Core exercises the same staged transfer plus the direct copy path. |
| 056 | `66851e40` | `transfer_review_accepts_five_thousand_items_and_refuses_larger_selections` checks the boundary with 5,000 real files. |
| 066 | `2e4703b1` | `second_full_capture_reads_no_bytes_and_changed_objects_are_verified` observes reads with inotify. It also verifies that a same-size damaged blob fails a normal read, that a subsequent capture repairs it, and that a same-size source rewrite with the original mtime still gets a new version. The preview uses its own disposable cache and a sequential uncached capture. |
| 074 | `645e3a7b`, `8ea1d5e5`, `e17e3233` | File reads queue after the walk, then commit per finished file. The tests verify that a stopped refresh keeps committed rows and that replacing the root between 250-chunk writes cannot publish the unfinished file. |
| 075 | `fe19a72b`, `645e3a7b`, `8ea1d5e5` | `poisoned_passage_is_confirmed_once_and_does_not_block_later_vectors` drives a local protocol helper. A later passage gets its vector and a second failure records the skipped passage. Exactly 400 candidates need no continuation. With 401, the continuation consumes the remaining item. |
| 076 | `62c949ec`, `240ee96f`, `b4593d2b` | `low_power_parks_pending_index_work_and_automatically_resumes_it` controls power readings at the platform boundary and checks real index state while parked and after resumption. The Linux host reads Power Profiles Daemon and discharging capacity. A live battery transition was outside the fixture. |
| 078 | `67dc5d92` | `harness_protocols` issues a Worker tree recall whose strongest group sorts after a weaker group by id. The strongest group appears first and the earlier nested Chat and sibling scope assertions still pass. |
| 087, 088 | `5b2c7635` | `connected_search_uses_released_page_budgets_and_validation_messages` checks defaults, maxima, 1,000 actual results, three distinct bounds, empty and oversized queries, and a cursor from a different selection. |
| 091 | `5b2c7635` | `search_visibly_counts_a_filename_that_cannot_be_encoded` finds its ordinary neighbor, counts one unreadable name and reports partial name and text coverage. |
| 092 | `5b2c7635` | `chat_search_reads_a_large_record_and_formats_a_bounded_excerpt` finds a real Chat record above the former 8 MiB limit and checks both excerpt ellipses. |
| 096 | `82bee4fa` | `chat_index_reuses_bounded_prefixes_and_reports_partial_coverage` indexes ordinary messages before a large transcript's byte bound, skips an oversized intervening record, and checks the 5,000-message limit on a second transcript. Partial coverage persists on refresh. |
| 097 | `82bee4fa` | `large_exports_search_the_prefix_but_keep_distinct_full_file_digests` checks two real 10 MiB exports with identical openings. Both are partially searchable and retain distinct full-file digests. |
| 098 | `82bee4fa` | `ranked_markdown_locations_name_the_enclosing_headings` finds hits in two sections, preserves the parent heading, and ignores a heading-like line in a fenced code block. |
| 101 | `dec4373c` | `old_or_unversioned_preferences_do_not_opt_in_a_folder` verifies that unversioned, older and newer preference files cannot enable indexing. |
| 127 | `901c1358` | `question_choices_refuse_duplicates_and_multiline_values_before_waiting` drives the real CLI against a running Worker. It checks arguments, error text and status, then records trimmed choices in a valid request. |

## Automations contract

All Automation register entries were already closed at the start. The earlier [domain pass](../domain/README.md) and [domain2 pass](../domain2/README.md#automation-contract) contain isolated Settings and protocol evidence. This pass reviewed the triggers and executor against the release source and `docs/automations.md`.

| Clause | Behavior and qualification |
| --- | --- |
| Inert declarations and authority | Proposals remain inert, and only explicit enablement binds the canonical digest. The declaration parser checks versions, trigger fields, file scopes and placeholder contexts. The queue checks the digest and grant again before launch. Tests cover release digest vectors, corrupt authority and revoked queue entries. |
| Manual, interval and one-time schedules | Manual runs leave cadence and one-time claims alone. Intervals use the latest missed slot and deterministic stagger. One-time `run` and `skip` use the recorded occurrence and its exact slot. An overlap records a skip and leaves the one-time slot pending until the manual run settles. Restart and queue tests exercise these paths. |
| Folder-change admission | The observer compares bounded path and stat metadata. It checks watch scope, recursion and extensions. The watch tests cover live debounce, first looks, skipped baselines after gaps, and opted-in catch-up from saved snapshots. |
| Changes during another run | The observer compares after active runs drain, applies file-placement and removal attribution, and permits one coalesced follow-up. Existing protocol peers cover renames, arrivals, aborted runs and separately scoped output. The saved snapshot and running marker preserve catch-up state across gaps. |
| Limits and sleep | Folder observation, proposal size, declaration bounds, step order and the shared capacity are enforced by the Engine. The production scheduler has 64 slots. The queue suite exercises FIFO at capacity one. Modeled sleep and wake settle active work, cancel waiting admissions and preserve eligible missed occurrences. Physical suspend, manual clock shifts and hardware battery events were outside qualification. |
| Steps, Stop and recovery | The Engine runs ordered typed steps with journal-first admission and per-hop receipts. Model readiness is checked before step one. Existing protocol tests cover History-backed handoffs, active Stop, skipped subsequent hops, partial results and interrupted restart. |
| Registration and removal | A referenced folder's removal suspends the declaration. The host now records the same portable id returning after Connect or managed recovery. The protocol journey verifies a single lifecycle receipt on repeated registration and keeps Run Now refused while suspended. Settings still uses its original suspension wording after re-registration. [Engine projection](../../../../crates/amplefile-engine/src/automations.rs#L1763) · [Settings wording](../../../../crates/amplefile-desktop/src/settings_automation_detail.rs#L243) |
| Live status and receipts | The Engine cache holds running and the latest 500 settled runs. Older retained records remain available through the journal and protect against repeat admission. JSON lists the latest 500 newest first. The human-readable list prints the latest 50 oldest first. Tests exercise journal rotation, eviction, replay protection, Settings summaries and startup recovery. `2bcbed16`, `662a5c23` |
| Kernel integration | The experimental `automation_run` task kind is still absent. The preview has a separate Automation owner for admission and Stop, so its runs have no corresponding experimental kernel task projection. The smallest next step is to adapt the existing run lifecycle at admission and settlement without creating another scheduler. [Engine run ownership](../../../../crates/amplefile-engine/src/automations.rs) |

Full Automation parity remains open on the experimental kernel projection, the re-registration wording in Settings, and qualification of physical lifecycle cases.

## Remaining work

- **012 is partial.** Reconnecting the written path keeps its released registration and History key when the resolved folder has the matching portable identity. The compatibility journey retargets the alias and confirms that Connect leaves both folders and the registry intact. `d502c846`. A newly linked root through an ancestor symlink still stores its physical spelling. Several file and Worker paths inspect `ConnectedFolder.root` as a physical boundary. A complete change needs a shared physical ownership check and a separate persisted lexical path. [Connect](../../../../crates/amplefile-core/src/connect.rs)
- **094 is partial.** Ranked results and Everywhere report the active refresh lease. Queued or due refreshes still need a projection from the index service. [Ranking](../../../../crates/amplefile-core/src/checkpoint/smart_search/rank.rs)
- **079, 080, 081 and 095 are blocked on packaged readers.** The current native reader has no reviewed, bundled decoder for binary Word and PowerPoint, Apple's iWork formats, AVIF, or the fallback PaddleOCR label pass. The offline lane has no approved dependency or model lane for them. Add a compatible bounded decoder or packaged helper and qualify it against a released corpus before enabling those formats. [Document formats](../../../../crates/amplefile-core/src/checkpoint/smart_search/reader/mod.rs)
- **041, 046 and 050 stay open.** Source-side releases in a window transfer still use a batch receipt. Cross-device placement must keep its destination and verify the original before a separate receipt either releases it or moves it whole into Recently Deleted. The staged transfer already owns identity and restart handling. [Transfers](../../../../crates/amplefile-core/src/checkpoint/entries/conflicts.rs) · [Host transfer](../../../../crates/amplefile-host/src/window.rs)
- **016 and 022 stay open.** The machine-local ignore loader still uses Gitignore matching. A write endpoint should share one released matching policy with History, live search, indexing and restore. [Ignore loader](../../../../crates/amplefile-core/src/checkpoint.rs)
- **068 and 069 stay open.** Worker capture warnings currently reach stderr and a full restore still stages within the content scope. [Before-turn capture](../../../../crates/amplefile-engine/src/store.rs) · [Full restore](../../../../crates/amplefile-core/src/checkpoint/restore.rs)
- **077 stays open.** Agent Chat recall still scans transcripts. The Agent still needs its own machine-local index and refresh hooks. [Agent recall](../../../../crates/amplefile-engine/src/recall.rs)
- The release selects the pasted row. At the end of the paired copy, the preview showed the new row without selection and the open folder's Info summary still showed zero items. The file-window lane owns that presentation. [Window transfer completion](../../../../crates/amplefile-desktop/src/transfers.rs#L152)

The [inventory](inventory.md) lists the other open register entries by area.

## Scope and checks

Core, domain Engine and domain host modules own the behavior changes. Outside those modules, the desktop only delegates accent lookup to the shared palette, the platform supplies Linux power state, and the CLI adds a process-level test. No controls were added. The earlier direct-copy test now asserts the released contents under `.pi` and still checks links, omitted identity, and rename undo.

Formatting was applied to touched regions in `f8f56ad6`. The workspace check, all six complete crate test suites, and the window build passed. The Engine's custom runner completed 33 protocol journeys. The existing ignored cases remain, and Cargo reported the existing `proc-macro-error2` future-incompatibility notice. The commands used disposable HOME, XDG and TMPDIR paths, the linker symlink in the lane's LIBRARY_PATH, and one Cargo operation at a time.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --no-fail-fast --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-desktop -p amplefile-cli -p amplefile-platform
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
git diff --check 4520f3f0..HEAD
```

The window driver uses a fresh profile and Xvfb display at 1280 × 800 inside a private D-Bus session. It starts and stops both applications in their own process groups. Run each mode against a separate scratch folder.

```sh
mkdir -p target/domain3-check
for mode in release preview; do
    run=$(mktemp -d "$PWD/target/domain3-check/$mode-XXXXXX")
    bash benchmarks/native/product-parity/domain3/run-window.sh "$run" "$mode" target/debug
done
```

[Window evidence](window-results.json) records the passing paired copy, preview accents and F2 rename. The existing domain2 `role` and `recovery` X11 scenarios also passed on the final preview binaries.

```sh
for action in role recovery; do
    run=$(mktemp -d "$PWD/target/domain3-check/$action-XXXXXX")
    bash benchmarks/native/product-parity/domain2/run-window.sh "$run" target/debug "$action"
done
```

The standalone `window-smoke --folder-actions-display` driver timed out waiting for its first window because its lookup calls `xdotool`, which is absent on this machine. The released-root managed deletion and restoration ran through the full core fixture, the cross-volume managed suite passed, and the X11 recovery journey covered ordinary Recently Deleted. [Driver dependency](../../../../crates/amplefile-desktop/examples/window-smoke.rs#L179)

## Review verification

The Settings2 merge is `645e3a7b`. The later merge `0bea9d41` brings in
`codex/rust-rebuild` at `a74819f5`, including the live progress comparisons
from Panel3. The review added no desktop code. The CLI changes are limited to
the Automation receipt display and its process test.

The tagged indexer checks the folder, compares pending and missing rows in
groups of 2,000, commits each completed file, and writes long file content in
groups of 250 chunks. The merged implementation follows these boundaries
and checks the pinned folder before every slice commits. Lexical results
commit before the helper prepares Meaning. The Settings2 progress test keeps
its assertions and also checks that Reading Chats can see the committed
file. The 400-passage embedding budget requests a follow-up only when more
eligible passages remain. A failed passage gets its confirming attempt on a
later pass.

The release's receipt projection returns rows newest first. Its tagged act
facade reverses the array. The review specifies newest-first JSON and an
oldest-first human listing of the latest 50. The CLI test exercises that
contract with 503 receipts across two journal files.

Formatting of the touched regions, the workspace check, all seven complete
affected crate suites, the window build and the diff check passed. The Engine
ran 53 unit tests successfully and completed all 33 custom protocol journeys.
Its five existing ignored tests remained ignored. The isolated release
Settings observation completed. The isolated native Settings run showed file
reading in progress, an estimate during Meaning and Search Is Up to Date
after completion. The Panel Search run exercised the accessible Info tile,
Pause, Resume and Technical Details.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test --no-fail-fast --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-desktop -p amplefile-cli -p amplefile-platform -p amplefile-clipboard
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
bash benchmarks/native/product-parity/settings/run.sh release
bash benchmarks/native/product-parity/settings/run.sh native-index
bash benchmarks/native/product-parity/panel/verify.sh search
git diff --check 15c8e376..HEAD
```
