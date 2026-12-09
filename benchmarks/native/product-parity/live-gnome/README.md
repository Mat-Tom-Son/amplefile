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
sentence on settlement. Stop sharing restored the idle guidance.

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
