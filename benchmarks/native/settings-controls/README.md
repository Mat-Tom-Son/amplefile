# Linux Settings controls

This external test operates a real GPUI Settings window through AT-SPI and X11. It creates a disposable home, data directory, runtime directory and application profile, sets the default folder handler only in that profile, and independently reads back the files that the running app wrote. GTK reads the system clipboard to confirm Copy Skill exported the exact installed Skill. The retained debug executables are identified by SHA-256 in [linux.json](linux.json). The visual reference was the installed Linux RPM 0.4.1-1. The control audit also consulted the 0.4.0 source worktree.

Build the desktop, host and CLI, plus the `window-smoke` example used as the local harness fixture. Start a private D-Bus session and Xvfb with xdotool, AT-SPI, GTK 3, ImageMagick and the software Vulkan driver available. Pass the directory containing the three binaries, a new evidence directory, the fixture executable and xdotool’s absolute path.

```sh
mkdir -p /tmp/amplefile-settings-evidence
xvfb-run -a -s '-screen 0 1440x900x24' dbus-run-session -- python3 benchmarks/native/settings-controls/private.py \
    "$PWD/target/debug" /tmp/amplefile-settings-evidence "$PWD/target/debug/examples/window-smoke" "$(command -v xdotool)"
```

The core recovery test `reviewed_permanent_deletion_pins_one_payload_and_refuses_held_records` separately changes a payload between review and confirmation, substitutes a different record id, and exercises a held record. The host test `remove_only_matching_user_local_installation` checks that unrelated commands and locally edited Skills survive removal.

The File Manager check starts with a desktop entry named **Studio Files**. The native control and its screen-reader description name that app both before taking over and as the target of Turn Off. The fixture verifies that the original MIME associations return byte for byte. [Before and after](linux-folder-handler.json) · [Enabled setting](frames/folder-handler-enabled.png)

The Search check opens a real Connected Folder, changes its picture-reading preference through Customize, and verifies that the computer-wide switch hides its Info control. It also restores a malformed disposable registry and retries the read in the same Settings window.
