# Outbound file dragging

FE-WIN-110 uses native drag sources in the vendored GPUI 0.2.2. The file
list offers the full selection, including folders and symbolic links, and
uses the 32 px icon from 0.4.1. The platform owns the gesture while
AmpleFile retains its typed transfer payload for drops in its windows.

- X11 offers URI-list and GNOME files data through XDND, independent of
  the clipboard. The recipient can choose Copy, Move or Link.
- Wayland offers the same file paths through a seat's data device, with a
  separate drag icon surface. Core Wayland has Copy, Move and Ask action
  values. It has no Link action value.
- The receiving application performs the accepted file operation. A
  source-side completion does not delete any file.

The [GPUI patch record](../../../../vendor/gpui/PATCHES.md) describes the
source and the drift check. The real-window GTK peer can be driven with:

```sh
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh window-drag-outbound
```

The X11 journey checks URI escaping by dragging a multi-selection that
contains a filename with a space and a hash, a folder and a symbolic link.
It checks completion for Copy, Move and Link and verifies the originals
stay available after cancellation and refusal.
