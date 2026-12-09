# Linux GPUI qualification

The GPUI patches carry the archive pin, upstream license and reproducible
diffs. [GPUI patch record](../../../vendor/gpui/PATCHES.md)

| Register | Observed behavior | Remaining coverage |
| --- | --- | --- |
| FE-WIN-110 | Xvfb delivered a file with a space and a hash, a folder and a symbolic link to a separate GTK client with Copy, Move and Link. Escape and refusal released the XDND selection. Nautilus copied a file into its displayed folder, and Chrome loaded a file in a local upload field. Headless Mutter and nested Niri delivered an escaped path to separate native Wayland GTK clients, with the GNOME files format offered. The nested Niri foot terminal received the escaped path in its PTY. | Core Wayland cannot negotiate Link. The tagged release's Electron backend maps Link to Copy on native Wayland. [Outbound drag contract](outbound-drag/README.md) |
| FE-PANEL-015 | Xvfb showed the drop overlay and staged references from a GTK source for a file, a plain-text link, and a URI-list link. Headless Mutter and nested Niri moved keyboard focus away from the floating Agent before the drag offer entered it. The Agent showed the overlay and staged links offered as `text/plain` and `text/uri-list` on both. | The floating Wayland Agent remains open across focus loss. The Wayland compositor continues to dismiss the anchored popup. |
| FE-WIN-083, FE-SET-159 | Xvfb verified View menu commands, row geometry, pointer hits and Actual Size. Mutter and Niri verified the Zoom In step and Actual Size through the exposed file row geometry. | The installed release uses the Electron menu roles. The tests exercise the first zoom step and its inverse. |
| FE-PANEL-001 | Xvfb checked the 400 × 560 floating Agent and Escape. Mutter and Niri configured a 400 × 560 xdg-shell popup at the requesting window corner and destroyed it on Escape. Moving the initial commit ahead of renderer setup resolved an opening serial rejection in Mutter. | The tray launch has no parent-owned Wayland input serial and uses the floating fallback. A tray anchor would need its own shell surface on compositors with layer-shell support. |
| FE-SET-071 | Mutter received the exported parent for both portal requests and `xdg_dialog_v1.set_modal` for the modal request. Niri kept the parent for both requests without the optional dialog global. Xvfb verified both portal options in the chooser AT-SPI walk. | The requesting process and compositor retain responsibility for filtering input on the parent. |

The independently driven headless Mutter terminal probe also confirmed the
escaped path at foot's PTY. The Ghostty and Sakura probes on Xvfb produced
an empty PTY line, so X11 terminal insertion remains unqualified.

Run the window journeys with the standard sweep.

```sh
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh 'window-*'
```

The initial aggregate recorded 28 passes, 14 failures and one dependency block.
All eight GPUI journeys passed. The `window-wayland-*` repeat passed after
adding the Mutter outbound gesture. The full sweep also reported an X11
window-manager prerequisite, inotify exhaustion, missing executables and
assertion failures in existing window journeys.
[Paired rerun of the 35 supplementary journeys](gpui-window-sweep.md)

Two aggregate AT-SPI runs each passed 26 of 27 walks. Chat Status Order
passed after adding the private `xdotool` build to `PATH`. Listing Details
missed its initial tree in that repeat and passed in both the first
aggregate and a focused recheck. Both aggregates exercised the two idle
caret checks.

## 100,000-file samples

The unpatched rebuild at `654f44ae` and the merged GPUI build ran in
separate private Xvfb sessions with software Vulkan, the same 100,000-file
fixture and a 20-second idle CPU sample from `/proc`. Scroll times are the
median wall-clock input-to-pixel change for eight wheel detents.

| Build | Desktop idle CPU | Engine idle CPU | Wheel median | Load average |
| --- | ---: | ---: | ---: | ---: |
| Unpatched rebuild | 0.50 s | 0.01 s | 134.99 ms | 25.93 |
| Merged GPUI build | 0.46 s | 0.01 s | 107.58 ms | 22.33 |

The merged build showed no regression in this pair, at a lower system
load. Two earlier measurements across intermediate GPUI builds showed
wheel medians of 121.39 ms and 200.53 ms at loads of 24.82 and 28.10.
The variability limits what this measurement says about performance.

Run the probe for each binary. `AMPLEFILE_WINDOW_FIXTURE` can point at an
existing fixture under `target/` to share the files across sessions.

```sh
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local /usr/bin/python3 benchmarks/native/journey-process.py \
    dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1440x900x24' \
    /usr/bin/python3 benchmarks/native/window/selection-rectangle.py \
    /path/to/amplefile-desktop list --wheel-only --idle-seconds 20
```

## Private sweep tooling

The Fedora environment lacked an `xdotool` executable. The second window
sweep used an uninstalled build inside `target/gpui-tools`. The build used
the installed X11 runtime and the Xinerama header from the source archive.
Both downloads are fixtures for the sweep.

| Source release | License | SHA-256 |
| --- | --- | --- |
| [xdotool 4.20251130.1](https://github.com/jordansissel/xdotool/releases/tag/v4.20251130.1) | BSD 3-Clause | `a9837efca5ceb2c04f1bd276985d93960c5ea11eed9725c517ae3ebc3fc6dca7` |
| [libXinerama 1.1.5](https://www.x.org/releases/individual/lib/libXinerama-1.1.5.tar.xz) | X11 license notices in COPYING | `5094d1f0fcc1828cb1696d0d39d9e866ae32520c54d01f618f1a3c1e30c2085c` |

The paired run used the signed Fedora 44 Openbox, `openbox-libs`,
`imlib2`, `xdotool` and `libxdo` RPMs recorded by the replay lane. The
executables and libraries were extracted under `target/gpui-paired/tools`.
The Openbox wrapper points `XDG_DATA_DIRS` at the extracted themes and
uses the extracted `rc.xml`. Tesseract used the machine's English model.
[Fedora X11 tools and checksums](live-agents/README.md#isolated-window-tools)

| Fedora 44 artifact | License | SHA-256 |
| --- | --- | --- |
| [tesseract 5.5.4-1](https://download-ib01.fedoraproject.org/pub/fedora/linux/updates/44/Everything/x86_64/Packages/t/tesseract-5.5.4-1.fc44.x86_64.rpm) | Apache-2.0 | `8b23290fbe9683dd87ec0239bfa5c4322081da4c52c64a6a4b31102db0b2e0c7` |
| [foot 1.26.1-1](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/f/foot-1.26.1-1.fc44.x86_64.rpm) | MIT and CC-BY-SA-4.0 | `9ad86a78e3b8bdeee4227f18c2d4c249366abfbb6810c9507f671bfce0eeebcd` |
| [sakura 3.8.9-3](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/s/sakura-3.8.9-3.fc44.x86_64.rpm) | GPL-2.0-only | `46a17b11c3a9f083ca95dd9966974829bfcbc099876a9a3cf34dc67678e24aea` |
