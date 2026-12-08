# Linux AmpleFile Agent parity

The reference is the installed linux-0.4.1 RPM. The driver opens each app in a private Xvfb display and D-Bus session with disposable profiles. Both popovers measure 400 × 560 and sit 46 pixels below the invoking window's top edge. Ctrl+J toggles the surface, Escape dismisses it, and transferring focus to the file manager closes it. The native window advertises the X11 skip-taskbar and skip-pager hints. [Released Popover](release-popover.png) · [Native Popover](native-popover.png)

The native journey invokes the saved Chats controls through AT-SPI. It searches two known titles, opens a match, renames it, checks its Recently Deleted record and restores the same transcript using the CLI. The driver verifies a per-Chat draft across dismissal, then uses a real Xdnd file reference and a clipboard URL. A private Pi protocol peer receives the Agent message with the addressed Worker id and accepts a live steer. The recorded request copies a file and runs a delegated Worker. The background strip returns to that running Chat, and stopping it leaves the popover receipt and both work trails. A second disposable profile starts the desktop with its Engine absent, makes the test Engine available, and uses **Try Again** to recover. [Saved Chats](native-chats.png) · [Worker Mention](native-worker-mention.png) · [Work Trail](native-work-trail.png) · [Checks](checks.json)

The private StatusNotifier watcher exercises tray registration, reactivation after the last window, menu activation and Quit. A held Pi fixture turn changes the tooltip to “AmpleFile — working on a task” and settling it restores “AmpleFile”. Linux RPMs use the system package manager for updates, so the release's RPM tray menu has **AmpleFile Agent**, **Open AmpleFile**, a separator and **Quit AmpleFile**. The preview uses that order.

Wayland gives GPUI a compositor-placed toplevel. The StatusNotifier interface exposes activation and menu actions and omits the icon rectangle and Wayland parent surface. X11 uses the invoking window or the pointer and the available work area. GPUI 0.2.2 translates Linux drops to local paths and filters out non-file URLs. A platform drop event carrying text or URI data would allow browser link drags. The composer already stages a lone pasted HTTP or HTTPS URL.

## Run the checks

```sh
cargo build -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --examples --locked --offline -j 3
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET XDG_SESSION_TYPE=x11 VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' python3 benchmarks/native/product-parity/agent/run.py native target/agent-parity
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET XDG_SESSION_TYPE=x11 dbus-run-session -- xvfb-run -a -s '-screen 0 1280x900x24' python3 benchmarks/native/product-parity/agent/run.py release target/agent-parity
```

The native driver uses the system GTK 3 and AT-SPI introspection bindings. The tray scenario is `window-smoke --tray-display <evidence-folder>` under the same isolation, with `xdotool` or an XTest adapter for its keyboard and pointer input.
