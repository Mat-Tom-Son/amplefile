# GNOME Wayland qualification

The comparison uses the installed Linux 0.4.1 release and the Rust preview
from the GPUI merge at `1be0b782`. GNOME Shell 50.6 ran under
`dbus-run-session` as a headless Wayland compositor with a 1280 × 800
virtual monitor. The session used a disposable HOME, XDG directories and
runtime directory, separate session and system buses, the installed GNOME
AppIndicator extension, AT-SPI, PipeWire 1.6.12, WirePlumber 0.5.19,
xdg-desktop-portal 1.22.1 and its GNOME 50.0 backend. The AppIndicator
extension and unsafe Shell mode were enabled only in the disposable
profile. Shell screenshots and compositor-injected pointer and keyboard
events stayed within that display.

The private system bus used the existing GDM and logind fixture, adapted
to the disposable runtime paths, and ran GNOME's shipped ScreenSaver
proxy. ScreenCast, RemoteDesktop, PipeWire and libei were live. The
fixture does not test physical sleep or login.
[GNOME login fixture](../../computer-control/gnome/session-services.py)

## BE-ENG-121

A fixture Worker and AmpleFile Agent called the scoped MCP server during
live, interactive sharing. Both discovered the monitor, obtained a PNG,
moved the pointer to (500, 160), got a successor PNG and received the
release's refusal when retrying with the previous state. The tool results
described a Shared screen, the input delivery and the image-relative
coordinates. The fixed root line uses `shared_screen` and instructs the
caller to observe the exact monitor ref. The structured ref and result
fields remain available to the harness.

The test `shared_screen_roots_use_the_released_monitor_annotation`
asserts the exact released line for an explicit shared-screen query and
in a list that also contains an application window.

## FE-SET-017

Settings showed the idle and requesting sentences before the GNOME
Remote Desktop chooser appeared. Selecting MetaVendor without Allow
Remote Interaction showed the capture-only guidance in both apps. The
Rust preview also granted input when interaction was allowed.

Before the lifetime fix, the preview showed Active briefly and returned
to Idle as the Start Sharing request thread exited. Linux's parent-death
signal follows that thread. After the fix, the real grant survived the
request and accepted a Worker and an AmpleFile Agent turn in sequence.
Settings showed **Worker is using your screen.** and **AmpleFile Agent is
using your screen.** during the respective turns and cleared each
sentence on settlement. A temporary pause of the fixture's own helper
made **Stopping sharing…** visible while the portal closed. Stop sharing
then restored the idle guidance.

The test `grant_survives_the_end_of_the_start_sharing_request` exercises
the real Linux parent-death signal. The Settings suite covers the
requesting, stopping and niri copy.

## FE-SET-072

GNOME's application tracker resolved the released chooser to
`amplefile-desktop.desktop` and the `amplefile-desktop` icon. The native
chooser resolved to `com.amplefile.desktop.rust-development.desktop` and
its packaged AmpleFile graphic in both a Wayland and an XWayland request.
The latter used GNOME's private Xwayland display, with the chooser backend
started under X11 and Files running as a second application. The chooser
was the sole AmpleFile window in the paired native switcher captures.
Both the app switcher and the overview showed the AmpleFile folder mark.
The development desktop entry and icon were staged under the disposable
XDG data directory. `accessibility-chooser` also passed under Xvfb.

## FE-WIN-110

Dragged the 19-byte `Transfer sample.txt` from the native file window into
Nautilus 50.4's empty destination in GNOME. The Wayland source negotiated
Copy and `text/uri-list`, then received `dnd_drop_performed` and
`dnd_finished`. The file in Nautilus matched the source bytes, and the
source path still existed. The separate Xvfb `window-drag-nautilus`
journey passed as well.

## FE-PANEL-001

GNOME AppIndicator displayed the release's tray menu on primary click.
The preview initially advertised an Activate method. It now publishes a
menu-only StatusNotifierItem, the same primary gesture as the release.
`window-tray` verifies that property over D-Bus and opens both the Agent
and the file manager from the menu.

Ctrl+J in a native file window produced a grabbed `xdg_popup` using a
serial from that window. Mutter configured a 400 × 560 popup at (868, 46)
relative to its parent and exposed no new toplevel. From the tray the
native fallback requested a 400 × 560 fixed toplevel. GNOME reported a
400 × 560 frame after GPUI accounted for its client-drawn shadow. Before
the fix GNOME saw 376 × 536 and no title. `window-agent-popover` passed on
Xvfb.

The tray fallback stays partial. The AppIndicator menu selection carries
no usable Wayland surface or parent-owned seat serial for a grabbed popup
at the tray. GNOME treats both released and native tray windows as normal
switcher entries. The released frame appeared at (440, 136) and dismissed
on focus loss. GNOME placed the native frame at (440, 136) in the final
run and at (440, 101) after a different sequence of window placements.
A Shell-hosted popup protocol supplying the tray anchor would be needed
to place the tray Agent there and keep it out of the switcher.

In a follow-up run, a click in GNOME Files sent keyboard leave and
destroyed the native Agent toplevel 509 ms later. After reopening from
the tray, dragging `Nautilus import.txt` into the Agent sent an offer
152 ms after keyboard leave. The Agent remained unfocused, displayed
**Drop to Add**, and received the drop 3.6 seconds after the offer
entered. The unfocused window closed when the drop completed. Reopening
it from the tray showed the staged file. GNOME Shell screenshots and the
Wayland trace captured both gestures. The Wayland window journey also
covers clicking away and holding an external offer over the Agent past
the grace period.

## FE-PANEL-015

With a normal file window open, Mutter initially sent incoming Wayland
offers to the most recently registered `wl_data_device`. The file
clipboard had registered that device and destroyed each drag offer.
AmpleFile now publishes and reads file clipboard MIME types through GPUI's
existing seat data device.

With the Agent opened from AppIndicator, an independent GTK client
dragged a local file, a plain-text HTTPS link and a URI-list HTTPS link.
The Agent showed **Drop to Add** before each release and then kept the
three references in the draft. The source took keyboard focus before the
offer reached the Agent. The final protocol trace contained one
`get_data_device` and three delivered drops. The independent Wayland
window journey now asserts one device on the real file window and
checks the three formats.

A native Copy pasted the expected bytes into GNOME Files and retained the
original. A Cut in Files pasted into AmpleFile and moved the original bytes.
The native source advertised the GNOME copied-files format, the URI list
and the KDE cut marker over the same seat device. A native Cut and Paste
between two disposable folders retained the selected file identity.

## Fixture downloads

The packages were extracted into the lane scratch directory.

| Source | License | SHA-256 |
| --- | --- | --- |
| [python-dbusmock 0.38.0](https://files.pythonhosted.org/packages/6e/ed/b5675c28dfd250c907fdeb16ae80d98214c7ca47de1a7ea54fb451d8848d/python_dbusmock-0.38.0.tar.gz) | LGPL-3.0-or-later | `ac25017dc67df1eb9b954c733484552f1bde0c13d456d380d14c277caee2cf2e` |
| [Fedora xdotool 3.20211022.1-10](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/x/xdotool-3.20211022.1-10.fc44.x86_64.rpm) | BSD-3-Clause | `3929732cd97c4ee487fba43b8b9b1a3d0a7c5a7d873db5d6eedfc60b6811fe07` |
| [Fedora libxdo 3.20211022.1-10](https://download-ib01.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/l/libxdo-3.20211022.1-10.fc44.x86_64.rpm) | BSD-3-Clause | `9b29cf648aee5ec31350fb416d1df37d2af55ef63bf77a72097befaa542ca324` |

## Repeating the checks

Use `gnome-shell --headless --wayland --virtual-monitor 1280x800` within
the private session. Set `GVFS_DISABLE_FUSE=1` and give Shell and the
portal services the same disposable runtime. Compare the two app builds
using ordinary folders. For the chooser, route FileChooser to each app's
backend in the private portal preferences, issue OpenFile, and compare
GNOME's app switcher and overview while the chooser is open. Stage the
native package's desktop entry and icon in the private XDG data directory.
With Wayland protocol logging enabled, start a normal file window before
opening the Agent from the tray. The drag fixture can export a file,
plain-text URL or URI-list URL. Drag from its window to the Agent and
check the overlay before releasing. [GTK drag fixture](../../window/linux-drag/fixture.py)

```sh
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh 'window-wayland-*'
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh window-tray
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh window-agent-popover
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh window-drag-links
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh window-drag-nautilus
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh accessibility-chooser
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local benchmarks/native/run-all-journeys.sh settings-controls
```
