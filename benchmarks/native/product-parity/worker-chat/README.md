# Worker Chat window checks

The driver runs the 1280 × 800 file window against disposable profiles on private Xvfb and D-Bus sessions. It uses XTest for input, ImageMagick for frame capture, and Pillow for region assertions. It uses the installed Linux 0.4.1 release for visual reference. The native verification uses a local Pi protocol peer with controllable settlement and checks the resulting portable Chat and the prompt seen by the harness.

```sh
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-cli -p amplefile-host --bins
benchmarks/native/product-parity/worker-chat/run-isolated.sh release target/worker-chat-review
benchmarks/native/product-parity/worker-chat/run-isolated.sh native target/worker-chat-review
```

The native journey controls the Pi peer and checks what the window paints, what the host accepts, what the harness receives, and what the Chat saves. It tests exact-once delivery in both the transcript and the harness trace. With the window still open, it also restarts the host and uses the new queue session to send a draft.

## Verified findings

The [2026-12-08 decisions evidence](../decisions/verification.md) records
the current Archive and sidebar-filter behavior. The earlier screenshots
capture the versions their receipts name.

The [reference receipt](evidence/review-release.json) and [native receipt](evidence/review-native.json) record the executables and results for this review. The [previous captures](evidence/) provide the original visual comparison.

| Status | Findings | Evidence |
| --- | --- | --- |
| Closed | FE-PANEL-027, 028, 029, 034 | Down and Tab select Research, Shift+Return creates a saved multiline message, and the receipt and harness agree on the destination. The Role purpose repaints while the picker stays open. Engine coverage verifies own-folder exclusion, unknown IDs, and the eight-Worker limit. |
| Closed | FE-PANEL-030, 031, 032, 033, 039 | The native driver switches away while the harness holds a steering acknowledgement, checks single delivery, and verifies the saved delivery marker. It checks the multiline queued bubble, Edit and Up Arrow, both Stop paths, draft recovery after Quit, and editing after a host restart. The host also covers concurrent admission, stale edits, failed admission, and Stop. |
| Closed | FE-PANEL-037, 038 | Ctrl+. settles a waiting person request. The fixture receives compaction instructions, and the slash command creates no user message. |
| Closed | FE-PANEL-041, 042 | The driver uses Archive, Restore to Active, and Make a Copy from the folder tab. The [Chats filter AT-SPI journey](../../accessibility/README.md) checks opening an archived Chat from the sidebar and restoring it from its banner. The copied Chat is renamed and deleted through the sidebar, including its saved composer draft. |
| Closed | FE-PANEL-044, 046, 050, FE-WIN-018, 019 | The background row paints its Working status while Research is frontmost. The folded heading paints an attention badge for a waiting question and drops it after settlement. The rows stay folded across Quit. The empty profile has no Chats heading. |
| Closed | FE-PANEL-058, 060, 065 | The 401 recovery card opens Settings. Expanding the saved work line paints the details and the portable trail carries the command and edit. The native driver drops a file into the Message Box and activates its named sent chip to open the containing folder. The released Worker CLI rejects `chat send --attach`. |
| Capture only | FE-PANEL-056, 071 | The compaction notice is saved and the running placeholder is visible. The window driver does not independently assert their exact rendered wording. |

## Findings from the earlier Worker Chat pass

This table records that pass. The [panel3 disposition](../panel/README.md#panel3-disposition) records the subsequent Chat, Work, and announcement checks.

| Status | Findings | Remaining work |
| --- | --- | --- |
| Partial | FE-PANEL-073 | The waiting-request capture verifies Stop and the checklist. Result-file handling, cross-Worker detail, and explicit continuation with saved results still need a window journey. [Work progress](../../../../crates/amplefile-desktop/src/chat_work.rs#L20) |
| Partial | FE-WIN-017, FE-PANEL-047, 048, 049, 051 | Background Working, the disclosure, and the action affordance are visible. The full New Reply ordering, pointer hold, action menu and status tooltip need a dedicated journey. The title menu still lacks status words. [Sidebar status](../../../../crates/amplefile-desktop/src/sidebar_chats.rs#L86) · [Title menu](../../../../crates/amplefile-desktop/src/child_chats.rs#L282) |
| Partial | FE-PANEL-040, 052, 053, 054, 055 | No-ready-AI opens AI Providers with the draft intact. The release's setup presentation and harness mark still differ. The Context control shares adapter support, formats token counts and has tooltips. ACP compaction and the popover's tooltip states need adapter and window coverage. [Chat header](../../../../crates/amplefile-desktop/src/chat_views.rs#L343) · [Context control](../../../../crates/amplefile-desktop/src/models/composer.rs#L494) |
| Partial | FE-PANEL-035, 036, 059, 072, 085 | Waiting work shows Draft for Next Message and the Stop state. Quit recovery, transient retry, tooltip timing, and sending during the initial Chat read need separate journeys. [Delivery controls](../../../../crates/amplefile-desktop/src/chat_delivery.rs#L361) · [Recovery card](../../../../crates/amplefile-desktop/src/chat_interruptions.rs#L199) · [Initial read](../../../../crates/amplefile-desktop/src/chat_updates.rs#L38) |
| Partial | FE-PANEL-061, 062, 063, 064 | A settled reply folds and expands its persisted tool trail. Path-specific verbs, full command and diff coverage across harnesses, reasoning timing, and the separate Saved/Edited file list remain open. [Work steps](../../../../crates/amplefile-desktop/src/chat_steps.rs#L177) |
| Partial | FE-PANEL-057, 067, 066, 068, 069, 070, 083, 084 | Portable continuation notes, Latest, copy feedback, and empty and unavailable states are implemented. Suggested follow-ups, Turn Summary, native continuation events, and long-Chat paging still differ. The documented transcript navigation keys stay available. [Transcript rendering](../../../../crates/amplefile-desktop/src/chat_views.rs#L4) · [Transcript data](../../../../crates/amplefile-desktop/src/transcript.rs#L57) |
| Partial | FE-PANEL-074, 075, 076, 077 | The current question cards still need the release's field details, recorded answer states, instant selection, answer drafts and follow-on count. [Durable questions](../../../../crates/amplefile-desktop/src/person_questions.rs#L142) · [Harness questions](../../../../crates/amplefile-desktop/src/interactions.rs#L75) |
| Partial | FE-PANEL-079, 080, 081 | Generated image Copy and Try Again remain open. Parent and native Child Chats still need in-trail rows. [Generated images](../../../../crates/amplefile-desktop/src/chat_pictures.rs#L171) · [Child step rendering](../../../../crates/amplefile-desktop/src/views.rs#L1337) |
| Blocked | FE-PANEL-078 | The window publishes polite AccessKit status nodes. This private session could not activate the accessibility bus, so the spoken wording and one-announcement behavior remain unverified. [Status node](../../../../crates/amplefile-desktop/src/accessibility.rs#L969) |
| Blocked | FE-PANEL-082, 086 | Composer drop and opening a generated picture on click are native behaviors. The owner rules require a decision before removing them for parity. [Drop handler](../../../../crates/amplefile-desktop/src/attachments.rs#L22) · [Open picture](../../../../crates/amplefile-desktop/src/chat_pictures.rs#L171) |

## Final verification

- `cargo fmt --all` and `git diff --check` passed for the touched changes. The lane keeps unrelated baseline formatting out of its diff.
- `cargo check --workspace --all-targets --locked --offline -j 3` passed with the inherited `LIBRARY_PATH`.
- `TMPDIR="$PWD/target/chat-test-tmp" cargo test --locked --offline -j 3 -p amplefile-engine -p amplefile-host -p amplefile-desktop` passed with the same library path. The standalone host queue tests drive the real host and Pi protocol peer.
- Both private Xvfb commands above completed. The release run provides three visual reference frames. The native run records 27 checks, including one portable message and one harness prompt for the queued follow-up.
