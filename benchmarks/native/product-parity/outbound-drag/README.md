# Outbound file dragging

**FE-WIN-110 is blocked in GPUI 0.2.2.** The file window uses GPUI’s in-app drag object. A Linux application outside AmpleFile receives no drag offer. The Linux 0.4.1 release hands every selected path to Electron’s `WebContents.startDrag` in `desktop/src/main.ts:1986`.

The locked Cargo source was inspected at `~/.cargo/registry/src/*/gpui-0.2.2`.

| Backend | Locked source | What GPUI does |
| --- | --- | --- |
| Shared | `src/elements/div.rs:2158`, `src/window.rs:3623` | `on_drag` sets `App::active_drag` for application elements; `FileDropEvent` brings incoming paths into that dispatch path. |
| X11 | `src/platform/linux/x11/client.rs:780`, `:1476`, `:2023` | Declares `XdndAware`, responds as a drop target, and converts another client’s `XdndSelection`. The separate clipboard owner has no XDND source state machine. |
| Wayland | `src/platform/linux/wayland/client.rs:833`, `:1875`, `:2051` | Receives drag data offers. Creates a data source for clipboard selection. There is no call to `wl_data_device.start_drag`, and the drag callback receives no originating pointer-button serial. |

## Smallest viable implementation

Expose an outbound file-drag operation in GPUI that accepts absolute source paths and starts against the current drag gesture. Keep the local `Dragged` behavior for transfers inside AmpleFile. Pass every selected path, including folders and symlinks, and encode it as a percent-escaped local file URI with CRLF separators. Advertise copy for external drops. A foreign client’s move response cannot authorize AmpleFile to erase an original.

- **X11.** Implement a source-side XDND v5 session. It owns `XdndSelection` separately from the system clipboard, grabs the pointer, identifies the target and any XDND proxy, sends Enter/Position/Leave/Drop, processes Status/Finished, and serves bounded URI data through SelectionRequest. Complete or cancel on refusal, Escape, lost grab, target destruction, and timeout. This could be implemented upstream with GPUI’s event loop or in a dedicated X11 connection using the source window XID, with an explicit handoff from GPUI’s local drag.
- **Wayland.** Issue `start_drag` on the client connection that owns the source `wl_surface`, using the pointer-press serial and its matching seat. Serve `text/uri-list` from a separate data source, handle send and cancellation/finish, and synchronize local drag cleanup with compositor ownership. If it lives beside `native/linux-wayland`, the protocol code must run in the desktop process against the GPUI display, or GPUI must expose an integration point there. An external helper on its own Wayland socket cannot use the source surface or its implicit pointer grab. The existing in-process borrowed-display clipboard code demonstrates the event-queue pattern. A drag also needs the source surface and the matching pressed-button serial.
- **Verification.** On Xvfb, drop a multi-selection containing a file with spaces, a folder, and a link into an independent XDND target and assert the full decoded list. Repeat with a refusing target and verify a new drag still works and the clipboard is unchanged. On a private Wayland compositor, run the equivalent test against a second client and verify cancellation on Escape and source-window close.

The GPUI API and backend implementations are a medium upstream change, roughly several hundred lines per backend plus two protocol fixtures. An X11-only product adapter would still leave Wayland blocked and require the full X11 source state machine. No GPUI source or dependency pin was changed in this lane.
