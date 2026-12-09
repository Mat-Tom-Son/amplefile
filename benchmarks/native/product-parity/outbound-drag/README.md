# Outbound file dragging

FE-WIN-110 uses native drag sources in the vendored GPUI 0.2.2. The file
list offers the full selection, including folders and symbolic links, and
uses the 32 px icon from 0.4.1. The platform owns the gesture while
AmpleFile retains its typed transfer payload for drops in its windows.

- X11 offers URI-list and GNOME files data through XDND, independent of
  the clipboard. The recipient can choose Copy or Link.
- Wayland offers the same file paths through a seat's data device, with a
  separate drag icon surface. The Rust source offers Copy. Core
  Wayland has Copy, Move and Ask action values. A native target cannot
  negotiate a Link action through this protocol. [Core Wayland actions](https://raw.githubusercontent.com/wayland-mirror/wayland/main/protocol/wayland.xml)
- Both offers preserve the original file, including in Connected Folders.
  The receiving application performs the accepted Copy or Link operation.

The [GPUI patch record](../../../../vendor/gpui/PATCHES.md) describes the
source and the drift check. The real-window GTK peer can be driven with:

```sh
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh window-drag-outbound
```

The X11 journey checks URI escaping by dragging a multi-selection that
contains a filename with a space and a hash, a folder and a symbolic link.
The GTK checks cover Copy, Link, refusal, and cancellation by Escape or
another pointer button. A separate XDND peer withholds status until the
latest queued pointer position can be delivered. The Nautilus journey
checks that Shift-drag copies a file and leaves its Connected Folder
original intact.

The tagged 0.4.1 release calls Electron 43.9.1 `startDrag` for these
same paths. Electron asks for Copy and Link. Its pinned Chromium Wayland
backend maps outgoing Link to Copy, so the released native Wayland drag
offers Copy on the wire. X11 can carry the distinct Link action.
[Electron's drag source](https://github.com/electron/electron/blob/v43.9.1/shell/browser/ui/drag_util_views.cc#L39-L43)
· [Chromium's Wayland mapping](https://github.com/chromium/chromium/blob/150.0.7871.250/ui/ozone/platform/wayland/host/wayland_data_drag_controller.cc#L103-L115)

The release's `linuxX11RelaunchArguments` selects X11 when an X display is
available and the person has not explicitly selected a platform. On a Wayland
desktop with XWayland, that lets the release use XDND Link with X11 peers.
Its native Wayland path still uses the Copy mapping above.

`window-drag-terminal` uses a real foot terminal under nested Niri. It
reads the dropped text from the terminal's PTY and checks that it resolves
to the original path with a space and a hash. The terminal's shell reads
the input as data.
