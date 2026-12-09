# Window journey synchronization

The diagnostics started from rebuild `7d83b884`. Product changes cover
file-list selection dragging and the first frame of a dialog entrance.

| Journey | Failure observed | Driver check |
| --- | --- | --- |
| File Navigation | OCR could miss or add punctuation to short sidebar labels. The sweep also missed the tab menu’s first command while reading adjacent commands. | Find the exact sidebar buttons and contextual Close Tab menu item through AT-SPI. Send the original pointer gestures to the measured bounds. The search case checks its scoped entry and persisted active folder before Return. |
| Rich Links | The failed tree listed Plan Notes.md as a Chat control, while the file list still showed the previous folder. The last successful captures were from before the panel resize. A diagnostic drag saved the correct width only on release. | Release the pointer before waiting for both the saved width and the new accessible divider position. Click the link at its current bounds. Wait for the exact selected List Item inside the destination listing and for the same full location in the saved tab. |
| Dialog Motion | A supporting-window lookup could return BadWindow while the private window manager was changing. The driver could also start from a mapped black window or sample after input dispatch. With independent sampling and a painted menu, the first visible ordinary Delete Chat frame was already settled at 320 ms. The product had started the clock on a fully transparent draw. | Observe first paint, the listed fixture row, the painted menu item and stable pixels before input. Sample the RGB strip on a separate X11 connection before releasing the pressed menu command. The product paints an intermediate state in its first ordinary draw and the settled state in its first reduced-motion draw. The sampled-clock check and the window pilot cover both. |
| Folder Activity | The registry showed the application with no frame children. A direct D-Bus GetChildren returned an empty array and the X11 patch was all black. Moving the pointer produced both the first paint and the expected tree in the original process. | Focus the mapped window, drive foreground motion until the first paint and wait for the unread dot color. The aggregate runner starts one session per walk. |
| Listing Details | The walk also encountered black mapped windows. One loaded attempt reached the correct descending Size order and ended with only the first row selected. The file list installed its drag handlers in the frame after mouse-down, leaving a gap in which the motion could be lost. | Keep the drag handlers mounted while the file list accepts a selection rectangle. Send the press and the one motion without a sleep. Require both exact rows to be selected and the “2 Items Selected” heading to appear. Wait for the measured size, both unselected caption lines and the reused thumbnail timestamp. |

The same first-paint gate covers other journeys that saw a mapped black
surface during the sweep. The Claude fixture answers the Engine's
canonical-path version probe and stays at its release gate until the
driver advances the turn or the session supervisor stops it.
The recorder uses the exact accessible folder and tab names when it
restores overlapping windows. The Child Chat journey resolves the named
action again if D-Bus reports that its former object disappeared before
dispatch.
The notice-stack walk pauses the first card and copies the selected file's
path through AT-SPI. The separate expiry walk still checks hover pause and
automatic dismissal. The released Eject fixture uses a short private
temporary directory for Chromium's SingletonSocket.
The Panel Motion pilot also samples during input dispatch. Its pixel
travel, frame count, elapsed time and idle-paint checks are unchanged.

## Reproduction

Use a private X11 session, Openbox, lavapipe, Xdotool and Tesseract as listed
in the [eject-loop qualification](eject-loop/README.md#window-sweep-tools).
The run used those six cached Fedora RPMs with their recorded SHA-256
digests. They were extracted into the disposable tool directory. Run
Openbox with the extracted `etc/xdg/openbox/rc.xml` and add the extracted
`usr/share` to its `XDG_DATA_DIRS`.

```sh
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
export MESA_VK_WSI_PRESENT_MODE=immediate LP_NUM_THREADS=2 OMP_THREAD_LIMIT=1
export GIO_USE_VFS=local GVFS_DISABLE_FUSE=1 ATSPI_DBUS_IMPLEMENTATION=dbus-daemon
export AMPLEFILE_WINDOW_CPU_SAMPLER="$PWD/target/debug/profile_journey"
benchmarks/native/run-all-journeys.sh 'window-*'
benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop all
```

Raw run output and concurrent Cargo observations are under
`target/journey-flakes/`.

One aggregate passed all 27 walks while the `leftovers` lane was building.
A later aggregate failed after D-Bus and the desktop reported inotify
initialization errors. The full window attempt reached the recorder after
26 passes and hit the same error. The machine's shared
`fs.inotify.max_user_instances` was 128. The runner left that setting
alone and stopped overlapping diagnostic sessions. The following AT-SPI
aggregate with local GIO passed all 27 walks in one session each.

The next attempt ran both suites concurrently while the Identity, Live
GNOME and Motion lanes compiled. The one-minute load average reached
39.54 and system I/O stalls affected all non-idle tasks for over 40% of
the sampled 10-second window. The recorder journal showed exactly one
continuation accepted and still running at the driver deadline. Several
other walks timed out starting or quitting a desktop or running a CLI
command. The recorder now records the Engine's turn statuses on timeout.

| Run | Result | Log under `target/journey-flakes/` |
| --- | --- | --- |
| AT-SPI 1–3 | 27/27 each, with one session per walk. These preceded the selection-drag product change. | `streak-atspi-{1,2,3}.log` |
| AT-SPI 4 | 15/27, including Folder Activity. Listing Details exposed the drag issue in a live window. | `streak-atspi-4.log` |
| Window sweep with three other builds | 29/37. File Navigation and Rich Links passed. Dialog Motion, Panel Motion, four recorder modes and both Undo journeys failed. | `streak-window-1.log` |
| Focused Folder Activity and Listing Details | Five consecutive single-session passes per walk before the drag change and the heavily loaded attempt. | `fixed-{folder-activity,listing-details}-{1..5}.log` |

The build monitor records timestamps, load averages and the lanes with
active Cargo and compiler processes in `build-load.log`. The window
runner kept the seven executables identified by `window-bundle.sha256`
fixed for the 29/37 attempt.

The prompt-drag check failed on the saved previous desktop with
“1 of 7 selected” and the “Sized” heading. It passed with the rebuilt
desktop and unchanged test input. See `fast-drag-reproduced.log`,
`before-drag.sha256` and `fast-drag-after-product-fix.log`.
Panel Motion passed with independent sampling while the Motion lane
compiled. The final focused Dialog Motion run passed with the first-draw
change, including all light, dark and Reduce Motion combinations. See
`focused-panel-after-pressure.log` and
`focused-dialog-visible-entrance.log`.

The final binaries passed five consecutive window sweeps without retries.
Before the Chats Filter fixture change, the first three AT-SPI aggregates
also passed without retries.

| Run | UTC interval | Passed | Concurrent lane compilers |
| --- | --- | --- | --- |
| Window 1 | 08:57:48–09:14:55 | 37/37 | Live GNOME, Motion |
| AT-SPI 1 | 09:14:55–09:23:15 | 27/27 | Identity, Live GNOME, Motion |
| Window 2 | 09:23:15–09:40:16 | 37/37 | Identity, Live GNOME, Motion |
| AT-SPI 2 | 09:40:16–09:49:38 | 27/27 | Live GNOME, Motion |
| Window 3 | 09:49:38–10:04:57 | 37/37 | Live GNOME, Motion, readers2, takeover |
| AT-SPI 3 | 10:04:57–10:12:51 | 27/27 | Motion, readers2, takeover |
| Window 4 | 10:12:51–10:29:40 | 37/37 | Motion, readers2, takeover |
| Window 5 | 10:43:06–10:56:43 | 37/37 | takeover |

See `serial-window-{1..5}.log`, `serial-atspi-{1..3}.log`, `serial-timing.log`
and `serial-build-load.log`.

The fourth AT-SPI aggregate passed 26/27 and exposed a Chats Filter setup failure.
The desktop reported that its Engine had not published a session by its
startup deadline. The file window's tree contained the file listing but
the Chats panel was absent. That walk now starts its fixture with the
existing Engine supervisor and waits for the real session before opening
the first window or relaunching it. The archive, filter and relaunch
assertions are unchanged. The focused run passed with the readiness gate
in place. See `serial-atspi-4.log`, `focused-chats-engine-ready.log` and
commit `4694599d`.

| AT-SPI after the readiness change | UTC interval | Passed | Concurrent lane compilers |
| --- | --- | --- | --- |
| 1 | 10:56:43–11:04:01 | 27/27 | Motion, takeover |
| 2 | 11:04:01–11:11:03 | 27/27 | takeover |
| 3 | 11:11:03–11:17:58 | 27/27 | takeover |
| 4 | 11:17:58–11:24:57 | 27/27 | takeover |
| 5 | 11:24:57–11:31:33 | 27/27 | Motion, takeover |

All five aggregates exited zero and used one session per walk. All ten
final run intervals overlap a measured compiler or linker process from
another lane. The final logs are `serial-window-N.log` and
`engine-ready-atspi-N.log`. See `qualification-results.log` for the
verified results and `serial-build-load.log` for the process samples.

The affected register checks include FE-WIN-010, FE-WIN-013, FE-WIN-027,
FE-WIN-030, FE-WIN-038, FE-WIN-039, FE-WIN-062, FE-WIN-075, FE-WIN-109,
FE-WIN-117, FE-SET-104 and FE-SET-141.

## Final checks

- `cargo fmt --all` and `git diff --check` passed.
- `cargo check --workspace --all-targets --locked --offline -j 3` passed.
- `cargo test -p amplefile-desktop --locked --offline -j 2 --no-fail-fast`
  ran with a disposable profile, Xvfb and D-Bus. It passed 105 tests with
  one existing timing benchmark ignored. The dialog first-draw regression
  passed.
- `cargo test --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 2`
  passed. The standalone pilot has three test targets with no unit tests.
  Its behavior is checked through the actual windows.
- `sha256sum -c target/journey-flakes/latest-window-bundle.sha256` passed
  after the tests. All seven qualification binaries retained their hashes.
- The optional whole-pilot rustfmt check reported pre-existing formatting
  differences in `src/display.rs` around `idle_frames` and
  `src/bin/profile_journey/engine/screen.rs` around line 150. The same
  differences are present at the starting revision.

## Merge qualification

Merge `eea88a04` brings in rebuild `7fae869f`. The X11 driver keeps the
first-paint gate and the merged AT-SPI dialog checks wait for the expanded
entry and its completion relation together. Dialog Motion settles the
sampled pixels before each action and reads frames during input dispatch.
Rich Links exercises both the pointer resize and the divider's Home key
before activating the exact accessible link. The two desktop changes
retain selection-drag capture and the first visible dialog frame.

The window sweep has 46 journeys, including the incoming zoom, outbound
drags, Agent popover, Mutter and Niri drops, and a native Wayland terminal
drop. Each X11 drag journey starts one fixture session.

The Chrome preflight exposed a Chromium singleton socket path that was
too long. Commit `f18f533a` gives that socket a short private temporary
path while keeping the browser profile under the evidence directory.
The upload check then passed. Commit `39205262` uses fixed-width X11
pixel chunks for the first-paint probe.

The complete workspace suite needs a shallow, real `TMPDIR` under
`target/`. A deeply nested temporary path overflowed the platform test's
Unix socket address. A symlink shortened the address but invalidated
attachment and file identity fixtures that check the actual ancestors.

The terminal fixture used private extractions of Fedora 44 Foot packages.
Both RPMs declare MIT AND CC-BY-SA-4.0. Xdotool, Tesseract and Openbox came
from the cached packages in the reproduction section above.

| Fedora package | SHA-256 |
| --- | --- |
| [foot 1.27.0-1.fc44](https://dl.fedoraproject.org/pub/fedora/linux/updates/44/Everything/x86_64/Packages/f/foot-1.27.0-1.fc44.x86_64.rpm) | `72a73c1a5241765b7a7944ffe676626db8d7848cfa983e2e10f46ef8bb03d019` |
| [foot-terminfo 1.27.0-1.fc44](https://dl.fedoraproject.org/pub/fedora/linux/updates/44/Everything/x86_64/Packages/f/foot-terminfo-1.27.0-1.fc44.x86_64.rpm) | `88781140111345114bff5af5783d471ff02d458510371eed201f10ac569121e3` |

The merged-tree Cargo checks passed:

- `cargo fmt --all --check`
- `cargo check --workspace --all-targets --locked --offline -j 3`
- `cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings`
- `cargo test --workspace --locked --offline -j 2 --no-fail-fast`
  through the journey supervisor with private D-Bus, Xvfb and XDG paths.
  The run included `harness_protocols`.

The logs and executable hashes are under `target/journey-merge/`.

The first two merged window sweeps passed 46/46. The third passed 45/46
and exposed a
Chat Focus driver race after the panel returned to History. The fixture's
second reply was recorded, and the exact Chat row was present with its
accessible New Reply suffix. The driver expected the name without the
suffix. Commit `1a8fe7ee` resolves both exact names for that Chat in the
active window, then performs the same action and checks the same turns.

The earlier second AT-SPI aggregate timed out waiting for Stop to settle
a copy. Its desktop was stuck in the kernel's Btrfs
`wait_current_trans` wait and could not finish Quit. The filesystem wait
cleared and the remaining walks resumed. That aggregate is retained as a
failed run.

The first full sweep with the Chat Focus fix passed 46/46. The next
sweep exposed Folder Actions' missing first-paint gate when its first
sidebar context menu did not open. Commit `f27692ce` waits for Studio to
paint, uses the exact sidebar button in the active window for its
pointer target, and waits for the menu before activating the pinned
Folder action.

The next instrumented sweep passed Folder Actions and Chat Focus and
finished at 42/46. It exposed additional driver failures under load:

- Transfer Jobs finished without placing the parcel, but OCR missed the
  briefly visible cancellation notice. OCR on the focused run's captured
  notice read `stopped.`, including the period that the old exact token
  check rejected. The driver locates the progress
  strip and enabled Stop button through AT-SPI, clicks the control and
  checks the exact visible notification. It still checks strip alignment,
  the item name in the captured footer and the source and destination.
- The native Eject fixture had mapped its window, but AT-SPI showed only
  the application root. The fixture now waits for first paint before
  inspecting the drive buttons. Its focused run passed both eject checks
  and confirmed the synthetic loop detached.
- The reference capture produced the expected dimensions, then timed out
  waiting for Quit. Its driver waits for painted pixels before capture
  and focuses the window again immediately before the Quit shortcut.
- The recorder reached Go to Folder but never observed the exact typed
  absolute fixture path. Its driver uses the focused control's AT-SPI
  editable text interface for complete fixture values, then checks the
  value before pressing Return. The same run still types a relative
  prefix and checks the completion with Down and Tab. The first focused
  run then found the correct selected file persisted in `tabs.json` but
  timed out reading the previously acquired row. The driver now queries
  the current active listing for the exact selected row and waits for the
  Rename field to take focus. The full recorder passed the next focused
  run.

Transfer Jobs and the reference capture passed their focused runs as
well. The focused logs are under `target/journey-merge/settled-transfer/`.

The next sweep's File Navigation capture showed the workspace context
menu. OCR read `Remove trom Sidebar`, so the command was never sent.
Commit `835f233e` waits for the saved tab selection, finds the exact
context menu command through AT-SPI and clicks its bounds. It also
reads the exact removal notice and the Connected Folder menu commands.
The focused File Navigation journey passed.

Before the panel motion change below, the merged accessibility driver
passed three consecutive aggregates.
No walk restarted in a fresh session. The desktop, Engine, CLI and
CPU sampler retained the same hashes across the three runs. The window
smoke example was rebuilt for its driver changes during this series.
The aggregate does not invoke that executable.

| AT-SPI aggregate | UTC interval | Passed | Other lane compilers sampled |
| --- | --- | --- | --- |
| 1 | 14:34:49–14:43:54 | 27/27 | None sampled |
| 2 | 14:43:54–14:51:53 | 27/27 | Motion Chat, Motion Dialogs, Motion Window |
| 3 | 14:51:53–15:02:05 | 27/27 | Motion Chat, Motion Dialogs, Motion Window |

Aggregate output is in `target/journey-merge/final-streak/atspi-{1,2,3}.log`.

The first sweep after the sidebar fix timed out before Window Smoke's
first-row paint marker. The product had created the file window and
saved its tabs. The driver had sent just one pointer motion to the
newly mapped window. Commit `b0c36642` waits for the painted X11 frame
before reading the marker or starting further actions. The same gate
covers File Window and precedes the marker in the reference capture.
All three focused runs passed. The interrupted sweep's log retains
the startup failure and the subsequent File Navigation pass.

The next sweep passed 45/46. Panel Motion counted one repaint during its
idle sample. A focused probe showed that the driver's direct pointer
sequence could leave History selected when it started the idle timer.
The pilot now observes History loading, waits for the Info press to take
focus and checks that Info is selected before parking the pointer. It
checks the loaded Info controls and painted thumb before beginning the
same 1,600 ms grace interval and zero-frame sample.

The denser probe also recorded a normal-motion thumb moving from pixel
3 to 114 before its first visibly changed sample. The longest gap
between pixel reads was 32 ms. The renderer used wall-clock elapsed
time after a delayed draw and skipped intermediate positions. The thumb
now advances its clock by at most one-third of the duration per draw. A
simulated delayed frame checks this in `motion.rs`. The full pixel trace
and zero-frame check passed three consecutive focused runs with the
product change. Logs are under `target/journey-merge/panel-confirmed/`.

The first aggregate with the new desktop passed. The next caught two
driver races. In Chooser, the hidden row disappeared before the two rows
under the sort check were available. Commit `01eb5b00` checks hidden-row
absence, both visible rows and their order in the same table snapshot.
Chat Status Order observed the question's turn still marked Working.
Commit `a1ed96e7` waits for the Engine to report that exact turn is
waiting on a runtime answer before checking the same three sidebar
groups. Both focused walks passed. Their output is under
`target/journey-merge/merged-chooser/`.

The first full sweep with the panel timing fix passed 46/46. During the
second sweep, Open With saw a mapped file window with an accessibility
tree containing only the application root. Commit `9640b2d5` waits for
first paint there and at the corresponding mapped-window boundaries in
Background Menu, File Navigation, Long Chat, Still Running, Trash and
Tray. All seven focused journeys passed. The interrupted sweep retains
the Open With failure. The focused logs are under
`target/journey-merge/paint-audit/`.

The complete workspace test suite passed after the panel change and the
paint audit. Libtest reported 633 passed, zero failed and 20 ignored by
default. The custom harness reported 34 passes. The delayed panel draw
check passed, as did workspace formatting, all-target checking and
strict Clippy. The test run preserved the desktop, Engine and sampler
hashes used by the journey runs.

The final AT-SPI driver and updated desktop passed three consecutive
aggregates. Each walk ran once. Compile samples from the other lanes
were recorded during each run. Output is in
`target/journey-merge/merged-chooser/atspi-{1,2,3}.log`.

| AT-SPI aggregate | UTC interval | Passed | Other lane compilers sampled |
| --- | --- | --- | --- |
| 1 | 16:01:07–16:09:32 | 27/27 | Motion Window |
| 2 | 16:09:32–16:18:05 | 27/27 | Motion Chat, Motion Window |
| 3 | 16:18:05–16:27:29 | 27/27 | Motion Chat, Motion Window |

## Follow-up merge

Commit `160f3458` merges rebuild `b801c6eb`. It retains the existing
file-window paint waits, drag capture, and panel timing. The dialog
entrance uses the incoming first-frame clock and motion profiles. Its
first draw still shows an intermediate position with ordinary motion.
Chrome drag keeps its short private socket path and evidence on disk.
The accessibility runner keeps the optional startup budget with one
attempt by default. The completed AT-SPI results above stand.

The incoming Dialog Motion warm-up could compare dismissal pixels with
a capture taken while the file window was still settling. Commit
`eec1e18e` samples an empty part of the file list for backdrop color,
settles the baseline and waits for the file list to return on Escape.
The measured opening and closing frame assertions still ran in all four
appearance and Reduce Motion combinations. Panel Motion and Chrome drag
also passed their focused runs. The follow-up logs are under
`target/journey-merge/b801c6eb/`.

The complete merged workspace suite reported 644 libtest passes, zero
failures, 21 tests ignored by default, and 34 custom-harness passes.
Workspace formatting, the all-target check and strict Clippy passed.

The sweep interrupted at Panel Motion was discarded. Its replacement
missed the AI Models focus and selection after a second Down key. Commit
`d219f3e9` sends distinct, modifier-cleared X11 key strokes and records
the actual selected and focused nodes on failure. Both focused Window
Smoke runs and the following full sweep passed.

The next sweep reached Trash Put Back while the preceding deletion was
still settling in the window. The budget row remained in Trash and the
Show action never appeared. Commit `827f8900` waits for the reduced
listing, the selected budget row and the enabled Put Back control. It
keeps the Show action, navigation and restored-file assertions. The
focused Trash journey passed. Both changes touched only the driver.

The first full sweep with the Trash fix passed 46/46. During the second,
`/opt/AmpleFile/amplefile-desktop` resolved to the newly installed Rust
0.5.0 package. The reference Eject fixture saw its native accessibility
tree and timed out waiting for the Electron busy-volume notice. Commit
`3a2c42ec` accepts a pinned 0.4.1 executable for the window comparisons.
The focused reference fixture passed with the privately extracted RPM.
The exact published artifact was 0.4.1-1, MIT with bundled notices,
SHA-256 `8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c`.
[Published RPM](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/AmpleFile-0.4.1-1-linux-x86_64.rpm)

With the pinned reference, sweeps one and two passed 46/46. Sweep three
counted four X11 damage events in Panel Motion's idle sample. The last
pointer motion had been sent after the driver acknowledged Info
selection. Commit `1b6195c0` parks the pointer first and uses the
focused History tab's Left key to return to Info. It observes Info
selection, focus and paint before sampling. The duration and zero-frame
assertion are unchanged. The modified journey passed three focused runs
with zero frames in both motion modes. The late frames in the full sweep
were not attributed to a specific renderer or background event.

| Window series | UTC interval | Passed | Other lane compilers sampled |
| --- | --- | --- | --- |
| Pinned reference 1 | 20:46:08–21:01:49 | 46/46 | None sampled |
| Pinned reference 2 | 21:01:49–21:18:30 | 46/46 | Design System, Motion Window, Visual Harness |
| Pinned reference 3 | 21:18:30–21:38:43 | 45/46 | Design System, Motion Window |
| Panel input ordering 1 | 21:38:45–21:54:38 | 46/46 | Design System |

The latest full sweep had zero failures, blocks and fresh-session
retries. Both Panel Motion idle samples contained zero frames. The
candidate bundle and pinned reference executable retained their hashes.
The time budget allowed one completed sweep after the final driver fix.
Two more consecutive passes are pending. The next sweep was stopped at
startup and its private processes and mounts were checked. The logs are
under `target/journey-merge/b801c6eb/{release-pinned,panel-input-order}/`.
