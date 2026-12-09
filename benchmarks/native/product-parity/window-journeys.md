# Supplementary window journeys

The qualification starts at the merged rebuild `9ca38e07`. The window and
pilot changes are in the journey drivers and their fixtures. The aggregate
command is `benchmarks/native/run-all-journeys.sh 'window-*'`.

## Regression history

- **Saved answers.** The integration side at `4c233a8a` still had a text
  label. Panel4 merge `10ae4493` introduced the block quote in
  `af6f53dd`. Integration picked it up at `106e2295` and landed the
  driver with its old Label lookup at `8c40027e`. The 0.4.1
  `web-local/src/components/chat/WorkRequest.tsx` renders the saved answer
  as a block quote. The current driver checks that exact role and answer,
  the disabled continuation during active work and one durable
  continuation after release. Both direct drivers and the three recorder
  variants cover the same change.
- **Dialog Motion.** The old journey passed on the `4c233a8a` build.
  Settings5 `2111c2cd` added a closing backdrop fade in `4fae6f51`.
  The old driver failed on that merge because it expected a single
  painted jump on ordinary-motion Cancel. Filewin5 `5936ec1a`
  introduced `1c0d7dad`, which exposed a second stale assertion about a
  subfolder in the native title. In an isolated installed 0.4.1 session,
  opening Oak displayed its marker file and kept the Connected Folder's
  Window Trial title. The pilot checks the exact input replacement,
  the opened folder's unique file and both motion settings.
- **Pointer Feedback.** The old journey passed on `4c233a8a`,
  `2111c2cd` and `d297adba`. Filewin5 `5936ec1a` added
  the selection rectangle. The old gesture crossed the rectangle
  threshold in the blank part of a List row. The released
  `useFileSelection.ts` uses the same four-pixel threshold.
  A private release run showed rectangle selection from row whitespace.
  The pilot presses on the measured row, releases just outside it with
  less than four pixels of movement and checks the original row pixels
  and the arrow, resize and text cursors.
- **Panel Motion.** A historical rebuild reproduced the old missed click
  on `4c233a8a` and `8c40027e`. The `2111c2cd` run reproduced it
  in reduced motion. The History tab received focus on mouse-down while
  the Info page remained rendered after the driver immediately moved the
  pointer off the tab. The installed release switched to History when the
  click was released over the tab. The driver now observes History focus before
  release and checks the same progressive travel, immediate reduced-motion
  travel and zero idle frames. The historical runs show a timing failure
  that was already possible at the reported passing revision.
- **Trash.** The focus-return check also failed on the old `4c233a8a`
  and `8c40027e` builds. The one-node Quit predicate was already in
  `365365a7`, before the reported integration pass. Engine5 `d297adba`
  reproduced the Quit timeout. On the merged rebuild the desktop had
  exited and the private tree contained only
  the root plus `xdg-desktop-portal-gtk`. The repaired driver checks
  that the specific AmpleFile bus connection leaves the tree, then
  checks the restored query and selection. It waits for the applicable
  focus and tab state before sending shortcuts. The installed 0.4.1
  fixture opened Trash in the same file window.

The affected checks cover FE-WIN-017, FE-WIN-030, FE-WIN-075, FE-WIN-094,
FE-WIN-109, FE-PANEL-047, FE-PANEL-075, FE-PANEL-077, FE-SET-104,
FE-SET-140 and FE-SET-142.

## Remaining observation

The recorder's final `tray-agent.png` contains one color. The driver
captures the Agent after it maps. Its StatusNotifier activation,
working-state tooltip, reopened windows and Quit checks passed.
[Tray capture](../../../crates/amplefile-desktop/examples/window-smoke/tray.rs#L211)

## Aggregate results

| Journey | Aggregate | Fresh passes | Cause | Fix or qualification | Commit |
| --- | --- | --- | --- | --- | --- |
| `window-smoke` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-folder-actions` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-file-navigation` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-file-window` | PASS | — | Unlisted driver used plain-folder titles and OCR for counts | Require a Full Screen window manager and check process identity and exact accessible counts | `e7c435ea` |
| `window-transfer-jobs` | PASS | — | Unlisted driver used plain-folder titles and sampled Cut before it settled | Add the case and wait for the exact clipboard payload and painted row | `e7c435ea`, `c9bd9db4` |
| `window-background-menu` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-open-with` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-engine-crash` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-trash` | PASS | 3/3 | GTK portal remained on the private bus. Tab and modal input raced focus | Check the desktop connection, modal focus and saved active tab | `add50c08`, `69b994e5`, `ae14268b` |
| `window-child-chats` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-chat-focus` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-still-running` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-tray` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-archives` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-watch` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-rich-links` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-long-chat` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-tour` | PASS | — | A mapped window could still be awaiting its first paint | Activate the fixture process's window and send pointer motion before reading controls | `0a9b063e` |
| `window-setup` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-pictures` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-attach` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-questions` | PASS | 3/3 | Saved answer changed from a label to a block quote | Check the exact quote, the disabled action and one continuation | `a81e6547` |
| `window-questions-accessible` | PASS | 3/3 | Saved answer changed from a label to a block quote | Check the exact quote, the disabled action and one continuation | `a81e6547` |
| `window-reference` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-recorder` | PASS | 3/3 | Saved answer changed from a label to a block quote | Check the exact quote, the disabled action and one continuation | `a81e6547` |
| `window-recorder-setup` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-recorder-questions` | PASS | 3/3 | Saved answer changed from a label to a block quote | Check the exact quote, the disabled action and one continuation | `a81e6547` |
| `window-recorder-accessible-question` | PASS | 3/3 | Saved answer changed from a label to a block quote | Check the exact quote, the disabled action and one continuation | `a81e6547` |
| `window-recorder-pictures` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-dialog-motion` | PASS | 3/3 | Ordinary-motion backdrop gained a fade. The title followed the Connected Folder | Check the fade, immediate reduced-motion close and destination marker | `e67ca469` |
| `window-panel-motion` | PASS | 3/3 | Driver moved the pointer off History before the click settled | Confirm focus before releasing over History. Check travel and idle paint | `cd88ad75` |
| `window-pointer-feedback` | PASS | 3/3 | Old cancellation gesture started a selection rectangle | Release outside the accessible row below the drag threshold | `688e212d` |
| `window-file-undo` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-file-undo-burst` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |
| `window-appearance` | PASS | — | Baseline pass | Requalified in the sweep | `9ca38e07` |

## Final checks

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | Pass |
| `cargo check --workspace --all-targets --locked --offline -j 2` | Pass |
| `cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings` | Pass |
| `cargo test --workspace --locked --offline -j 2 --no-fail-fast` | Pass in private Xvfb and D-Bus. Includes `harness_protocols`. |
| `cargo clippy --manifest-path benchmarks/native/window/Cargo.toml --all-targets --locked --offline -j 2 -- -D warnings` | Pass |
| `cargo test --manifest-path benchmarks/native/window/Cargo.toml --locked --offline -j 2` | Pass |
| `benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all` | 27 walks passed with `AMPLEFILE_WINDOW_CPU_SAMPLER` set to the built `profile_journey`. |
| `benchmarks/native/run-all-journeys.sh accessibility-smoke` | Pass |
| `rg -F 'amplefile-rust-lanes/window-journeys' /proc/mounts` | Zero matches after shutdown |

The checks used the lane's cached X11 tools, Openbox and lavapipe.
Isolated sessions disabled GVFS FUSE and used the local GIO backend.
The private AT-SPI launcher used dbus-daemon. Native X11 journeys used
`MESA_VK_WSI_PRESENT_MODE=immediate`.

Raw sweep output, fixture logs, archived-build results, binary hashes
and fresh-session logs are under `target/window-journey-evidence/`.
One recorder attempt overlapped an example rebuild and rejected the
bundle hash change. The accessible recorder streak was restarted with
a fixed bundle.
