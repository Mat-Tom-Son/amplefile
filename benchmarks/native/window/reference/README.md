# Reference window

[Native window at 1776 × 1113](native.png)

The native GPUI app rendered this screenshot on a private X11 display at 125% scale. The isolated profile contains the 19 visible names, file sizes and dates from the supplied AmpleFile screenshot, two registered Connected Folders and three portable Chats. The actual app reads those files, stored folder colors, Chat records and the host’s Weekly Tidy-Up declaration. The fixture has no model credentials. Its UI shows the model chooser.

The release screenshot includes the desktop window manager’s frame. This capture includes the native Linux client menu and window controls. It exercises a browser-free toolbar, an explicit attachment control and a separate AmpleFile Agent entry. The prompt suggestions are produced locally from the fixture contents.

From the workspace root, build the three native binaries and the window smoke example, then run the capture on Linux with Xvfb, xdotool, ImageMagick and a Vulkan renderer available.

```sh
cargo build --locked -p amplefile-desktop -p amplefile-host -p amplefile-cli --bins --example window-smoke
target/debug/examples/window-smoke --reference /tmp/amplefile-native-reference.png
```
