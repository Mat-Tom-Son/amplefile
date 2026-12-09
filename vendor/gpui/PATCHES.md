# GPUI patch set

This tree retains the contents of the crates.io archive `gpui-0.2.2.crate`,
including its Apache 2.0 license. The archive SHA-256 is
`979b45cfa6ec723b6f42330915a1b3769b930d02b2d505f9697f8ca602bee707`.
Cargo records upstream commit `69e2130295c2649963eb639fc70b4f2ee8ea1624`
and marks its publication checkout as dirty.

1. [Native file drag sources](patches/01-native-file-drag.patch) offer local
   paths to other applications on X11 and Wayland. The protocol state and
   icon resources follow the initiating pointer gesture and have no effect
   on the clipboard. The application can retain its typed in-window drag.
2. [External text drops](patches/02-text-drops.patch) preserve URI lists and
   plain text that contain no local file paths. Both Linux backends feed
   the payload into the normal drop event lifecycle.
3. [Window content scale](patches/03-content-scale.patch) combines zoom
   with display scale for layout and painting. Pointer coordinates and IME
   geometry convert at the platform boundary.
4. [Anchored popups](patches/04-anchored-popups.patch) open a Wayland
   xdg_popup relative to the window that received the gesture. Windows
   opened without an eligible gesture use the existing floating role.
5. [Wayland dialog hints](patches/05-wayland-dialogs.patch) expose compositor
   modality for toplevels. The patch uses the workspace’s already-locked
   `wayland-protocols` 0.32.13 to access xdg-dialog-v1.
6. [Prompt popup commit](patches/06-popup-initial-commit.patch) lets the
   compositor validate the input serial before allocating the renderer.

Run `python3 scripts/check-gpui-vendor.py` from the repository root. It
checks the cached archive checksum, reapplies the recorded patches, and
verifies every file. It also accepts a path to the original archive.
