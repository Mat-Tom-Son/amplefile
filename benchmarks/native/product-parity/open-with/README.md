# Linux Open With

The window smoke starts the GPUI file manager in a private XDG tree. It confirms that the file menu performs no discovery before **Open With** is chosen, then opens that chooser and checks that the marked default comes first, and captures the two themed SVG icons. Selecting the second desktop entry starts its fixture executable with the PDF. A private D-Bus FileChooser then replies to **Other Application…** with a different desktop entry and that executable receives the same PDF. Reopening reuses the MIME cache, and editing a desktop entry invalidates it. The platform test exercises XDG precedence, MIME inheritance, duplicate names, icon inheritance, and delivery of a single selected file, including filenames with spaces or an initial hyphen.

```sh
cargo test --locked --offline -j 3 -p amplefile-platform --test open_with
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host
cargo build --locked --offline -j 3 -p amplefile-desktop --example window-smoke
scratch=$(mktemp -d "$PWD/target/open-with.XXXXXX")
mkdir -m 700 "$scratch/runtime"
env -u WAYLAND_DISPLAY HOME="$scratch" XDG_RUNTIME_DIR="$scratch/runtime" \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  xvfb-run -a -s '-screen 0 1440x900x24' dbus-run-session -- \
  target/debug/examples/window-smoke --open-with-display "$scratch"
```

The driver uses XTest input and Tesseract through the same command interfaces as the other window smoke scenarios.

The retained Linux 0.4.1 captures show the file menu and its separate Open With chooser in an isolated X11 session. The main release and rebuild windows were both 1280×800. The platform fixture also exercises the argv fallback without gio and verifies the released refusal when neither terminal launcher is installed.
