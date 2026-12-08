# Linux last-window notice

The Xvfb driver registers a private `org.freedesktop.Notifications` service without a StatusNotifier watcher. It checks the full notification text and empty actions array. Closing the first of two file windows is silent. Opening and dismissing Settings on the last file window is also silent. Closing the last file window during a Worker turn keeps the Engine active, sends one notice, and records `trayNoticeShown` without disturbing unrelated preferences. The same Engine finishes that turn and stays available after settlement. Reopening and closing the same profile is silent, and explicit Quit on a fresh profile is also silent.

The existing `--tray-display` scenario passed separately with a private StatusNotifier watcher. It checked registration, Agent activation before and after the last file window closed, and explicit Quit.

Use the [Open With driver build and Xvfb setup](../open-with/README.md). Pass `--still-running-display "$scratch"` or, with a fresh scratch directory, `--tray-display "$scratch"` to `window-smoke`. Each scenario owns its service on the private session bus.
