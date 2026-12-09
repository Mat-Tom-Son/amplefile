# Linux AmpleFile Agent parity

The reference is the installed linux-0.4.1 RPM. The driver opens each app in a private Xvfb display and D-Bus session with disposable profiles. Both popovers measure 400 × 560 and sit 46 pixels below the invoking window's top edge. Ctrl+J toggles the surface, Escape dismisses it, and transferring focus to the file manager closes it. The native window advertises the X11 skip-taskbar and skip-pager hints. [Released Popover](release-popover.png) · [Native Popover](native-popover.png)

The native journey drives the saved Chats list through AT-SPI. It reads both the search and half-typed rename after dismissing and verifies the persisted rename, Recently Deleted and restore with their receipts. Rows show Draft and Needs Your Answer. The test reads the restored composer's contents and uses a real Xdnd file plus a clipboard URL. The menu and drop overlay screenshots show the first View item, its separator and both lines of drop copy. [Saved Chats](native-chats.png) · [View Menu](native-view-menu.png) · [Drop Overlay](native-drop-overlay.png)

The driver pauses the disposable Engine before submitting. It checks that Ctrl+N leaves the current Chat selected, dismisses the popover before the Engine accepts the message, then reopens to an empty composer and one saved user message. With a reference chip staged, Return keeps the text in the composer. Removing the chip lets the same text steer. The driver checks the placement and delegated Worker rows in order and opens a running Chat from the background strip. It also exits the popover-only process with work in progress, lets the Pi fixture finish, and reopens to a saved reply without a background notice. The host tests verify recovery after a refused send and reject deletion of a Chat with a durable unanswered question. [Background Work](native-background-work.png) · [Work Trail](native-work-trail.png) · [Checks](checks.json)

The private StatusNotifier watcher exercises tray registration, reactivation after the last window, menu activation and Quit. A held Pi fixture turn changes the tooltip to “AmpleFile — working on a task” and settling it restores “AmpleFile”. Linux RPMs use the system package manager for updates, so the release's RPM tray menu has **AmpleFile Agent**, **Open AmpleFile**, a separator and **Quit AmpleFile**. The preview uses that order.

Wayland gives GPUI a compositor-placed toplevel. A private headless Mutter trace shows the Agent requesting a 400 × 560 minimum size and the preview application ID. Wayland placement and taskbar treatment remain compositor decisions. The StatusNotifier interface exposes activation and menu actions and omits the icon rectangle and Wayland parent surface. X11 places the popover below the invoking window's title bar or beside the tray pointer. With neither anchor it uses the work-area corner nearest the reserved panel. The geometry test covers top, bottom, left and right panels.

The Xdnd fixture stages a file and a folder, reads the drop overlay's AT-SPI
status and removes both chips. GPUI 0.2.2 gives both Linux backends local
paths from `text/uri-list` and discards non-file URLs during conversion.
Wayland still needs a live file and folder drop check. Browser link drags
need a platform drop event carrying URI or text data. The composer stages
a lone pasted HTTP or HTTPS URL.

## Run the checks

```sh
cargo build -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --examples --locked --offline -j 3
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET XDG_SESSION_TYPE=x11 VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' python3 benchmarks/native/product-parity/agent/run.py native target/agent-parity
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET XDG_SESSION_TYPE=x11 dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' python3 benchmarks/native/product-parity/agent/run.py release target/agent-parity
```

The native driver uses the system GTK 3 and AT-SPI introspection bindings to check the File and View commands and activate **Toggle AmpleFile Agent**. Supply `--through-drops` for the geometry, draft and drop journey alone, or `--ocr /path/to/tesseract` for the painted View menu and drop overlay assertions. The tray scenario is `window-smoke --tray-display <evidence-folder>` under the same isolation, with `xdotool` or an XTest adapter for its keyboard and pointer input.

The `window-smoke --still-running-display <evidence-folder>` journey checks the file-window notification with a private D-Bus Notifications service and real screenshot OCR.
