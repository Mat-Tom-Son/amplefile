# Linux GPUI qualification

The GPUI patches carry the archive pin, upstream license and reproducible
diffs. [GPUI patch record](../../../vendor/gpui/PATCHES.md)

| Register | Observed behavior | Remaining coverage |
| --- | --- | --- |
| FE-WIN-110 | Xvfb delivered a file with a space and a hash, a folder and a symbolic link to a separate GTK client with Copy, Move and Link. Escape and refusal released the XDND selection. Nested Niri delivered an escaped path to a separate native Wayland GTK client and advertised the GNOME files format. | Core Wayland supplies Copy, Move and Ask. It has no Link value. Nautilus copied a file into its displayed folder on Xvfb, and Chrome loaded the dropped file in a local upload field. Terminal coverage remains open. |
| FE-PANEL-015 | Xvfb staged reference chips from GTK sources that offered either plain text or a URI list. | A Niri run with an independent Wayland drag source dismissed the floating Agent on keyboard focus loss before the offer reached it. The receiving backend is patched but the Agent’s external-drop behavior remains open on Wayland. |
| FE-WIN-083, FE-SET-159 | Xvfb verified View menu commands, row geometry, pointer hits and Actual Size. Mutter and Niri verified the Zoom In step and Actual Size through the exposed file row geometry. | The installed release uses the Electron menu roles. The tests exercise the first zoom step and its inverse. |
| FE-PANEL-001 | Mutter and Niri configured a 400 × 560 xdg-shell popup at the requesting window corner and destroyed it on Escape. | The tray launch has no parent-owned Wayland input serial and uses the floating fallback. Moving the initial commit ahead of renderer setup resolved an opening serial rejection in Mutter. |
| FE-SET-071 | Mutter received the exported parent for both portal requests and `xdg_dialog_v1.set_modal` for the modal request. Niri kept the parent for both requests without the optional dialog global. Xvfb verified both portal options in the chooser AT-SPI walk. | The requesting process and compositor retain responsibility for filtering input on the parent. |

The three window families are driven with the standard sweep:

```sh
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh 'window-*'
```

## 100,000-file samples

Two private Xvfb sessions used software Vulkan, the same fixture and a
20-second idle interval. The comparison begins with the first native drag
build and ends with the build containing link drops, zoom, popups and
dialog hints. The baseline already includes the drag patch.
Times are wall-clock input-to-pixel change for eight wheel detents. The
different machine loads and concurrent builds leave the scroll regression
check inconclusive.

| Build | Desktop idle CPU | Engine idle CPU | Wheel median | Load average |
| --- | ---: | ---: | ---: | ---: |
| Initial native drag | 0.38 s | 0.02 s | 121.39 ms | 24.82 |
| Through Wayland dialog hints | 0.27 s | 0.02 s | 200.53 ms | 28.10 |

## Private sweep tooling

The Fedora environment lacked an `xdotool` executable. The second window
sweep used an uninstalled build inside `target/gpui-tools`. The build used
the installed X11 runtime and the Xinerama header from the source archive.
Both downloads are fixtures for the sweep.

| Source release | License | SHA-256 |
| --- | --- | --- |
| [xdotool 4.20251130.1](https://github.com/jordansissel/xdotool/releases/tag/v4.20251130.1) | BSD 3-Clause | `a9837efca5ceb2c04f1bd276985d93960c5ea11eed9725c517ae3ebc3fc6dca7` |
| [libXinerama 1.1.5](https://www.x.org/releases/individual/lib/libXinerama-1.1.5.tar.xz) | X11 license notices in COPYING | `5094d1f0fcc1828cb1696d0d39d9e866ae32520c54d01f618f1a3c1e30c2085c` |
