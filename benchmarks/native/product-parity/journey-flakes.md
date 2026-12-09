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
