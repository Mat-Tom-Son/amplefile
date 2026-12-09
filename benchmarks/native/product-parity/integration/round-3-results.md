# Round 3 Linux integration

**105 journeys · 96 pass · 7 fail · 2 blocked** on `9f35aad0960ff756e5b987896be945aed15fe517`.

The unfiltered serial sweep ran from 2026-12-08T16:46:04-05:00 through 2026-12-08T17:32:56-05:00. The runner exited `1` and recorded a complete result table. The tested tree includes `6132c33d1aa8c12b98b1c5e63dd4cc89e6d91a49` from `codex/rust-rebuild`. Panel3, Domain3 and Engine4 entered the integration branch in `d7de2d37`, Filewin2 in `ff59385b`, and Settings3 in `7852bde4`.

Managed X11 cases used the local EWMH fixture manager. The runner gave the cases disposable profiles and isolated displays and session buses. Use `benchmarks/native/run-all-journeys.sh --list` for the commands without executing the journeys. The [trimmed runner evidence](round-3-evidence.txt) retains the outcome of each case.

## Complete sweep

| Journey | Result | Tested commit | Finding or check |
| --- | --- | --- | --- |
| `window-smoke` | FAIL | `9f35aad0` | **Driver bug.** The driver submitted by keyboard before the Agent composer had enabled Send. It now checks the exact draft and waits for Send. Fix `32dcfdcc`. [window-smoke.rs:1271](../../../../crates/amplefile-desktop/examples/window-smoke.rs#L1271). |
| `window-folder-actions` | PASS | `9f35aad0` | Uses named sidebar rows and the toolbar Action. Verifies the pinned Name inside Customize and checks the prior disconnect, delete and restore protections (f5242409). |
| `window-file-navigation` | PASS | `9f35aad0` | The file-manager driver verified Paste Here and New Folder Here inside the clicked folder. See the interrupted follow-up below for a later failure. |
| `window-background-menu` | FAIL | `9f35aad0` | **Driver bug.** The driver opened the background menu as soon as the registry write completed. It now waits for the Connected Folder's Customize control before opening the menu. Fix `b4dc1665`. [background_menu.rs:161](../../../../crates/amplefile-desktop/examples/window-smoke/background_menu.rs#L161). |
| `window-open-with` | PASS | `9f35aad0` | The merged menu keeps application icons, focus return and accessible menu names (ff59385b). |
| `window-engine-crash` | PASS | `9f35aad0` |  |
| `window-trash` | PASS | `9f35aad0` | Selects real Trash rows, column headers and actions by role. Checks filtering, independent tabs, restoration, deletion and retry (b3cb4acb, 32a44129). |
| `window-child-chats` | PASS | `9f35aad0` | Opens the live nested Chat disclosures and rows, follows Back, and verifies each exact question continuation (6b517d2c). |
| `window-chat-focus` | PASS | `9f35aad0` |  |
| `window-still-running` | PASS | `9f35aad0` |  |
| `window-tray` | PASS | `9f35aad0` |  |
| `window-archives` | PASS | `9f35aad0` |  |
| `window-watch` | PASS | `9f35aad0` | Creates a real folder through the named background menu in the other window (fff22922). |
| `window-rich-links` | PASS | `9f35aad0` |  |
| `window-long-chat` | PASS | `9f35aad0` |  |
| `window-tour` | PASS | `9f35aad0` | Uses the settled Tour highlight, real readiness rows and Worker Model picker (ab3bc904, 3956d44b, 776ff8b2). |
| `window-setup` | PASS | `9f35aad0` | Identifies both windows by their accessible file lists and refreshes the second through File before accepting the offer (ca9f92ef, f22864e4). |
| `window-pictures` | PASS | `9f35aad0` | Waits for both real private Engines and verifies painted colors, altered-image rejection, exact PNG bytes, and selected URI (41e07be7, e5cf2236). |
| `window-attach` | PASS | `9f35aad0` |  |
| `window-questions` | PASS | `9f35aad0` | Checks the exact saved answer and inactive continuation before releasing the turn, then matches one successful continuation (5aaa6499). |
| `window-questions-accessible` | PASS | `9f35aad0` | Uses the focused AT-SPI input for a distinct exact answer and verifies one successful continuation (5aaa6499). |
| `window-reference` | PASS | `9f35aad0` |  |
| `engine-lifetime` | PASS | `9f35aad0` | Checks the retired run through its durable accepted and succeeded receipts (0e48f8ae). |
| `window-recorder` | PASS | `9f35aad0` | Records file-manager, Setup, questions and pictures. Verifies actual Settings tab focus before the arrow-key walk (3730c0e4). |
| `window-recorder-setup` | PASS | `9f35aad0` | Records Setup in the second accessible frame (ca9f92ef). |
| `window-recorder-questions` | PASS | `9f35aad0` | Records the saved-answer and continuation journey (5aaa6499). |
| `window-recorder-accessible-question` | FAIL | `9f35aad0` | **Driver bug.** The driver typed before focus settled in the second window. It now targets the active window, checks the complete answer and submits there. Fix `41b4c546`. [questions.rs:219](../../../../crates/amplefile-desktop/examples/window-smoke/questions.rs#L219). |
| `window-recorder-pictures` | PASS | `9f35aad0` | Records the real Engine-backed pictures and checks picture-specific file actions (41e07be7, e5cf2236). |
| `window-dialog-motion` | FAIL | `9f35aad0` | **Driver bug.** The title edit could submit an incorrect value. The driver now checks both the cleared entry and the exact replacement through AT-SPI before submitting. Fix `8d46f500, e6955115, f3a40ddb, 4c233a8a`. [dialog_motion.rs:69](../../../../benchmarks/native/window/src/dialog_motion.rs#L69). |
| `window-panel-motion` | PASS | `9f35aad0` | Measures the exact thumb travel from the accessible tab rail, progressive normal-motion frames, one reduced-motion jump, and zero settled repaints (0daad5be). |
| `window-pointer-feedback` | PASS | `9f35aad0` |  |
| `window-file-undo` | PASS | `9f35aad0` | Creates through the accessible file-list background menu and verifies the Undo/Redo sequence and changed-file refusal (cdfa5832). |
| `window-file-undo-burst` | PASS | `9f35aad0` | Exercises the same Undo and Redo assertions under the burst workload (cdfa5832). |
| `window-appearance` | PASS | `9f35aad0` | Selects Light from the painted Color Mode menu and checks both windows' pixels (2c1e98c6). |
| `accessibility-smoke` | PASS | `9f35aad0` | Focuses its own file window, uses picture-specific buttons, and sets the exact Comfortable option (2c538d6f, 41e07be7, 625a44c3). |
| `accessibility-window` | PASS | `9f35aad0` | Opens the file window after the real private Engine is ready, then checks the exact folder created through AT-SPI and the rest of the walk (1adc65f4). |
| `accessibility-dialogs` | PASS | `9f35aad0` | Re-resolves the chosen Go to Folder completion after keyboard selection and checks exact Restore and Undo bytes in both History surfaces (0fcbbe9f, e9baa2a7). |
| `accessibility-chooser` | PASS | `9f35aad0` | Verifies two fresh portal activations and each process exit using the process handle and D-Bus name (d10e6ba7). |
| `accessibility-chooser-keys` | PASS | `9f35aad0` |  |
| `accessibility-drives` | PASS | `9f35aad0` | Mounts the private drive, refuses eject during Worker activity, then ejects when the Worker finishes (d5f834e6). |
| `accessibility-settings-controls` | PASS | `9f35aad0` | Walks the component-owned Settings controls (d5f834e6). |
| `accessibility-request-work` | PASS | `9f35aad0` |  |
| `accessibility-domain-controls` | PASS | `9f35aad0` | Exercises the new in-window Role editor and the exact saved Purpose through AT-SPI (e17da942). |
| `accessibility-caret-idle` | PASS | `9f35aad0` |  |
| `accessibility-caret-idle-chooser` | PASS | `9f35aad0` |  |
| `panel-history` | PASS | `9f35aad0` | Uses the real comparison popup and scrolls the actual saved-text view to the final revision before exercising Restore and Undo (4523525a, d373e4da, 4bf62cb6, 62f65f80). |
| `panel-customize` | PASS | `9f35aad0` | Uses the in-window Appearance Options menu and verifies the exported proposal, import, and independent portal request handles (7478cac0). |
| `panel-inspector` | PASS | `9f35aad0` | Uses named sidebar places alongside the merged inspector checks (d7de2d37). |
| `panel-worker` | FAIL | `9f35aad0` | **Driver bug.** Fixture registration could run before the private Engine had published its CLI session. The driver now starts the Engine, waits for the session, and verifies registration before opening the window. Fix `924c253d`. [window.sh:67](../../../../benchmarks/native/product-parity/panel/window.sh#L67). |
| `panel-search` | PASS | `9f35aad0` | Panel3 Smart Search journey. |
| `panel-announcements` | PASS | `9f35aad0` | Panel3 Work announcement journey. |
| `panel-pictures` | PASS | `9f35aad0` | Panel3 generated picture journey. |
| `request-work` | PASS | `9f35aad0` |  |
| `request-work-no-ai` | PASS | `9f35aad0` |  |
| `request-work-question-card` | FAIL | `9f35aad0` | **Driver bug.** The driver depended on the window to start the private Engine within its startup wait. It now starts and observes the Engine before opening the window. Fix `2d348e7a`. [journey.py:95](../../../../benchmarks/native/product-parity/request-work/journey.py#L95). |
| `request-work-single-choice` | PASS | `9f35aad0` |  |
| `request-work-panel-history` | PASS | `9f35aad0` |  |
| `request-work-folder-size` | PASS | `9f35aad0` |  |
| `request-work-tour` | PASS | `9f35aad0` |  |
| `request-work-first-tour` | PASS | `9f35aad0` | Exercises the first-tour offer and physical folder controls (dfa67322). |
| `request-work-customize-model` | PASS | `9f35aad0` |  |
| `request-work-transcript-navigation` | PASS | `9f35aad0` |  |
| `request-work-steps` | PASS | `9f35aad0` |  |
| `request-work-interrupted-reply` | PASS | `9f35aad0` |  |
| `request-work-landing` | PASS | `9f35aad0` |  |
| `request-work-compaction` | PASS | `9f35aad0` |  |
| `settings-controls` | PASS | `9f35aad0` | Checks named Smart Search phases, handler descriptions, appearance menus, exact alternate shortcuts, and the retention reload and range error. Command Line actions expose their real busy state (7abeac75, 53f498b1, 20538b6b). |
| `automation-settings` | PASS | `9f35aad0` |  |
| `agent-native` | PASS | `9f35aad0` | Follows the accepted mention to the exact saved message and Worker ID, checks disabled Save and the reopened Agent and pending reference (ab076f3f, 6a8e94c2, 9f35aad0). |
| `worker-chat-native` | PASS | `9f35aad0` | Checks the expanded Panel3 Work trail, exact detail and persistent changes (f2560058). |
| `settings-native` | PASS | `9f35aad0` | Verifies tabs under Settings and uses the named conflict checkbox to copy all three items while preserving the exact originals (7881fa00, 7471a4a4, 0914cc2c, f9fd26f4, 7852bde4). |
| `agent-release` | PASS | `9f35aad0` |  |
| `worker-chat-release` | PASS | `9f35aad0` | The 0.4.1 reference rejects chat send --attach. The release driver exercises its supported real Worker workflow. |
| `settings-release` | PASS | `9f35aad0` |  |
| `settings-native-index` | PASS | `9f35aad0` |  |
| `settings-native-connect` | PASS | `9f35aad0` |  |
| `settings-native-device` | PASS | `9f35aad0` |  |
| `domain2-rename` | PASS | `9f35aad0` |  |
| `domain2-move` | PASS | `9f35aad0` |  |
| `domain2-answer` | PASS | `9f35aad0` |  |
| `domain2-identity` | PASS | `9f35aad0` |  |
| `domain2-disconnect` | PASS | `9f35aad0` |  |
| `domain2-role` | PASS | `9f35aad0` | Checks the in-window Role conflict and field-preserving retry on a short private AT-SPI socket (e17da942, 78ec64ea). |
| `domain2-recovery` | PASS | `9f35aad0` |  |
| `domain2-templates` | PASS | `9f35aad0` | Checks recommendation order and enables the first named Automation by AT-SPI (e17da942, 78ec64ea). |
| `domain3-release` | PASS | `9f35aad0` | Domain3 release-side copy journey. |
| `domain3-preview` | PASS | `9f35aad0` | Domain3 preview-side copy, accents and rename journey. |
| `launch-paths-native` | PASS | `9f35aad0` |  |
| `launch-paths-release` | PASS | `9f35aad0` |  |
| `terminal-window` | PASS | `9f35aad0` | Waits for the AT-SPI bus and checks the real File menu, quoted arguments and released spawn error (69b8c26b, 30362566). |
| `appimage-activation` | BLOCKED | `9f35aad0` | **Environment limit.** Needs an executable AppImage via AMPLEFILE_JOURNEY_APPIMAGE (BE-PLAT-089). [run-all-journeys.sh:109](../../../../benchmarks/native/run-all-journeys.sh#L109). |
| `clipboard-x11` | PASS | `9f35aad0` | Checks fresh Cut ownership and the exact URI, then pastes into the original Nautilus window (2a8864b8). |
| `clipboard-wayland` | BLOCKED | `9f35aad0` | **Environment limit.** Needs the wtype input tool. [run-all-journeys.sh:91](../../../../benchmarks/native/run-all-journeys.sh#L91). |
| `cli-contract` | FAIL | `9f35aad0` | **Environment limit.** The 0.4.1 reference missed the 10-second pickup deadline for a read-only context request. The comparator now retries that specific released timeout and compares the resulting response exactly. Fix `4dfd63db`. [contracts.rs:58](../../../../benchmarks/native/window/src/bin/profile_journey/contracts.rs#L58). |
| `cli-mutate` | PASS | `9f35aad0` | 26 matched against Linux 0.4.1 and zero differed. |
| `cli-chats` | PASS | `9f35aad0` | 15 matched against Linux 0.4.1 and zero differed. |
| `cli-cli-flags` | PASS | `9f35aad0` | 58 matched against Linux 0.4.1 and zero differed. |
| `profile-upgrade` | PASS | `9f35aad0` |  |
| `native-installed-smoke` | PASS | `9f35aad0` |  |
| `pi-native-tools` | PASS | `9f35aad0` |  |
| `computer-control-x11` | PASS | `9f35aad0` |  |
| `worker-permissions` | PASS | `9f35aad0` | Requires the Worker to finish in full-access mode without a permission card. |
| `engine4-tool-contract` | PASS | `9f35aad0` | Checks the exact Instructions append and job_start tool contract after the Engine publishes its CLI session (6966a655). |
| `linux-wayland` | PASS | `9f35aad0` | 29 library tests and one integration test passed. One library test was ignored. |
| `harness_protocols` | PASS | `9f35aad0` | The complete custom Engine protocol harness returned successfully. |

## Interrupted follow-up

The next serial sweep started at 2026-12-08T17:47:07-05:00 on `4c233a8a2e72eaa028d94284832d103ec7a08473` and reached Settings Controls (journey 67 of 105) before the cap. It emitted no final result table. The two failures visible in the saved output are listed here with their own revision.

| Journey | Result | Tested commit | Finding and status |
| --- | --- | --- | --- |
| `window-file-navigation` | FAIL | `4c233a8a` | **Driver bug.** Paste Here copied the fixture, but the click and immediate typing sequence for New Folder Here produced no child folder. `975538b4` uses the named folder and menu items and checks the exact focused name before submission. The workspace check passed after this change. Journey verification is pending. [file_navigation.rs:484](../../../../crates/amplefile-desktop/examples/window-smoke/file_navigation.rs#L484). |
| `accessibility-dialogs` | FAIL | `4c233a8a` | **Driver bug.** The Go to Folder walk dereferenced a retired AT-SPI node while checking that Settings was absent. Retry the full tree snapshot for that assertion when the bridge reports Unknown object. The assertion and its deadline still need to be exercised. [parity.py:905](../../../../benchmarks/native/accessibility/parity.py#L905), [parity.py:69](../../../../benchmarks/native/accessibility/parity.py#L69). |

## Integration status

- **Closed in focused runs:** the seven complete-sweep failures have focused pass evidence after their fixes. The separate CLI read-contract run matched 25 checks with zero differences. The three CLI comparisons completed in the full sweep matched 99 checks with zero differences.
- **Passed in the complete sweep:** History comparison and Restore/Undo (FE-PANEL-087–090), in-window Customize (FE-PANEL-125), Tour (FE-PANEL-136), the retention notice and validation cases (FE-SET-005 and FE-SET-042), transfer-conflict behavior and accessibility (FE-SET-047 and FE-SET-122), and Role conflict handling (BE-DOM-031). The Instructions persistence walk (FE-PANEL-120) and recorded exact answer (FE-PANEL-075) passed in the focused reruns.
- **Partial:** file-row New Folder Here (FE-WIN-038) has a committed driver change and awaits journey verification. The interrupted accessibility-dialogs run still exposes the stale-node race. The fixes after the complete sweep have no full serial result.
- **Blocked:** AppImage activation (BE-PLAT-089) and Wayland clipboard need the dependencies listed in the table.

## Handoff checks

- `cargo check --workspace --all-targets --locked --offline -j 3` passed. It reported the existing unused `uri_list` method in an example and a future-compatibility warning for `proc-macro-error2`.
- `cargo fmt --all -- --check` flagged five files inherited from the merged upstream. The `rustfmt --edition 2024 --config skip_children=true --check crates/amplefile-desktop/examples/window-smoke/file_navigation.rs` check passed for the changed driver. The workspace format differences are listed in the evidence.
- `git diff --check 6132c33d..HEAD`, shell syntax checks and ShellCheck passed. The table and runner inventory matched all 105 names in order.
- The complete affected-crate test suites and benchmark crate tests remain pending at handoff. The full sweep includes the recorded `harness_protocols` and `linux-wayland` results above.
