# Worker Chat window checks

The driver runs the 1280 × 800 file window against disposable profiles on private Xvfb and D-Bus sessions. It uses the installed Linux 0.4.1 release for visual reference. The native verification uses a local Pi protocol peer with controllable settlement and checks the resulting portable Chat and the prompt seen by the harness.

```sh
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-cli -p amplefile-host --bins
benchmarks/native/product-parity/worker-chat/run-isolated.sh release target/worker-chat-check
benchmarks/native/product-parity/worker-chat/run-isolated.sh native target/worker-chat-check
```

The fixtures sign into no provider. The native test exercises keyboard selection of an addressed Worker, a multiline send, steering into the same turn, editing and sending a queued follow-up, compaction with instructions, and restoring archived and snoozed Chats through the window. The driver prints assertion failures and writes a receipt with the executable and screenshot hashes when it completes.

## Verified findings

The [installed reference receipt](evidence/release.json) and [native receipt](evidence/native.json) include the executable hashes and the captures from the same window size. The native transcript and host checks report twelve successful journeys. The two capture sets show the [release Workers picker](evidence/release-workers.png), [native Workers picker](evidence/native-workers.png), [release archive banner](evidence/release-archived.png), and [native archive banner](evidence/native-archived.png).

| Status | Findings | Code commits | Evidence |
| --- | --- | --- | --- |
| Closed | FE-PANEL-027, 028, 029 | `68a267f6` | The X11 driver selects Research with Down and Tab. Its portable message carries the destination ID, and the harness sees the scoped handoff context. The Role changes while the menu is open. [Updated Role](evidence/native-roles-after.png) |
| Closed | FE-PANEL-030, 031, 032, 033, 034, 039 | `21a43a96`, `06d11a13` | The driver checks the saved same-turn marker, multiline send, queued send after settlement, Up Arrow edit, both Stop paths, and draft recovery after Quit. [Queued](evidence/native-queued.png) · [Held After Stop](evidence/native-held-after-stop.png) |
| Closed | FE-PANEL-037 | `5f409d97`, `06d11a13` | The harness settles into a durable person question. Ctrl+. stops the waiting request and the CLI reads the stopped state. [Waiting request](evidence/native-waiting-for-answer.png) |
| Closed | FE-PANEL-041, 042 | `dc7f10fe` | Both lifecycle states remain visible in the native sidebar. The driver clicks Restore and Resume Now and checks the corresponding portable events. [Archived](evidence/native-archived.png) · [Snoozed](evidence/native-snoozed.png) |
| Closed | FE-PANEL-044, FE-WIN-018, 019 | `5f409d97` | An open turn stays Working in the sidebar after visiting Research. The disclosure survives relaunch and displays an attention count. The empty session shows no Chats section after the tour is dismissed. [Background Working](evidence/native-working-in-background.png) · [Folded with attention](evidence/native-folded-with-attention.png) · [Empty sidebar](evidence/native-empty-sidebar.png) |
| Closed | FE-PANEL-038, 056 | `80d58c5b` | The driver checks the Pi compaction request and saved notice and confirms the slash text does not become a user message. The Engine protocol suite checks successful notices and preserved history across Pi, Codex, and Claude Code. |
| Closed | FE-PANEL-058, 060, 065, 071 | `7221e1b9`, `06d11a13` | The sandboxed peer produces a 401 failure, a settled tool trail with a command and edit, and a message with a file reference. [Sign-in recovery](evidence/native-failed-reply.png) · [Expanded steps](evidence/native-expanded-steps.png) · [Attachment chip](evidence/native-sent-attachment.png) · [Working…](evidence/native-queued.png) |

## Findings still open

The status **Partial** includes both paths with an implementation awaiting a full parity check and paths left for later work. The register keeps these findings open.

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

- `cargo fmt --all` completed. Changed sections and new modules were formatted, with unrelated baseline formatting kept out of the diff. A targeted `rustfmt --check` on the new Chat modules and `git diff --check` passed.
- `cargo check --workspace --all-targets --locked --offline -j 3` passed.
- `cargo test --locked --offline -j 3 -p amplefile-core -p amplefile-engine -p amplefile-host -p amplefile-desktop` passed 116 tests and 30 protocol checks, with 8 tests ignored by the suite.
- Both private Xvfb runs in the commands above completed. The installed release run supplies the visual comparison, and the native run checks the file and host effects. [Release receipt](evidence/release.json) · [Native receipt](evidence/native.json)
