# GPUI supplementary window comparison

The base is `654f44ae`. The candidate contains the GPUI patches and
`d0793535`. Both builds used the same supplementary journey runner from
`654f44ae`, with all 35 assertions and fixture retries intact. The runner,
window drivers, and AT-SPI utilities are identical at `22f45fad` and
`654f44ae`. The window pilot and recorder binaries also had matching
SHA-256 checksums across the two builds.
[Original window qualification](window-journeys.md)

The base was built from a Git archive in `target/`. The two executable
bundles ran at the same `target/debug` path, base first and then tip. The
runner made fresh profiles, Xvfb displays, and D-Bus sessions. It used
lavapipe with `MESA_VK_WSI_PRESENT_MODE=immediate`, the dbus-daemon AT-SPI
launcher, local GIO, and `GVFS_DISABLE_FUSE=1`. `PATH` supplied the
private Fedora `xdotool` and Tesseract executables. `AMPLEFILE_PILOT_OPENBOX`
pointed at the extracted Openbox launcher. Its theme directory and
configuration both came from the same RPM bundle.
[Tool provenance](gpui-linux.md#private-sweep-tooling)

```sh
PATH="$PWD/target/gpui-paired/tools/bin:$PATH" \
AMPLEFILE_PILOT_OPENBOX="$PWD/target/gpui-paired/tools/bin/openbox" \
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local ATSPI_DBUS_IMPLEMENTATION=dbus-daemon \
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
MESA_VK_WSI_PRESENT_MODE=immediate benchmarks/native/run-all-journeys.sh 'window-*'
```

The paired runner used the archived copy of that command for both sides,
so the GPUI-specific journeys ran separately. Raw results and executable
hashes are in `target/gpui-paired/`.

The base ran from 05:10:11 to 05:28:01 UTC on December 9, 2026. The
tip started at 05:28:01. The first setup attempt exposed an Openbox theme
lookup error. The recorded pair used the launcher with the extracted theme
directory and verified `_NET_WM_STATE_FULLSCREEN` before starting.

The base passed 32 of 35 journeys. Rich Links missed the selected
`Plan Notes.md` file in the accessibility tree. The full recorder's Watch
segment missed the initial desktop tree. File Undo lost its private X
connection during an `xdotool` command. The Full Screen and themed PDF
application-cache checks passed on the base with the private tools.

The tip finished at 05:46:51 UTC with **35 passed, 0 failed, and 0
blocked**. All 32 base passes also passed on the tip. Rich Links, the
full recorder and File Undo passed on the tip after failing on the base.
The matched setup passed the Full Screen and themed PDF cache checks on
both builds. Neither sweep logged inotify exhaustion.

## Results by journey

| Supplementary journey | Base `654f44ae` | GPUI tip |
| --- | --- | --- |
| `window-smoke` | PASS | PASS |
| `window-folder-actions` | PASS | PASS |
| `window-file-navigation` | PASS | PASS |
| `window-file-window` | PASS | PASS |
| `window-transfer-jobs` | PASS | PASS |
| `window-background-menu` | PASS | PASS |
| `window-open-with` | PASS | PASS |
| `window-engine-crash` | PASS | PASS |
| `window-trash` | PASS | PASS |
| `window-child-chats` | PASS | PASS |
| `window-chat-focus` | PASS | PASS |
| `window-still-running` | PASS | PASS |
| `window-tray` | PASS | PASS |
| `window-archives` | PASS | PASS |
| `window-watch` | PASS | PASS |
| `window-rich-links` | FAIL (1) | PASS |
| `window-long-chat` | PASS | PASS |
| `window-tour` | PASS | PASS |
| `window-setup` | PASS | PASS |
| `window-pictures` | PASS | PASS |
| `window-attach` | PASS | PASS |
| `window-questions` | PASS | PASS |
| `window-questions-accessible` | PASS | PASS |
| `window-reference` | PASS | PASS |
| `window-recorder` | FAIL (1) | PASS |
| `window-recorder-setup` | PASS | PASS |
| `window-recorder-questions` | PASS | PASS |
| `window-recorder-accessible-question` | PASS | PASS |
| `window-recorder-pictures` | PASS | PASS |
| `window-dialog-motion` | PASS | PASS |
| `window-panel-motion` | PASS | PASS |
| `window-pointer-feedback` | PASS | PASS |
| `window-file-undo` | FAIL (1) | PASS |
| `window-file-undo-burst` | PASS | PASS |
| `window-appearance` | PASS | PASS |
