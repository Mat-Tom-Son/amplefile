# Linux screen reader and History

The Rust probe starts the actual GPUI executable, the accessibility registry and an isolated D-Bus session under Xvfb. It verifies the OS-reported list-item role, sends AT-SPI focus and activation actions, and reads the selected file size through the inspector. It then activates a saved version in History, compares the file bytes, activates Undo Restore, and compares the restored bytes. It also opens Search and discovers the search field through AT-SPI. In the separate Settings window it selects Comfortable text, verifies the preference on disk, applies Paper, undoes the preset and checks the saved text size, opens AI Models and locates the model-search field. The receipt identifies the desktop executable. [Linux receipt](linux.json)

The text entry probe waits until AT-SPI reports Focused on each requested field. It types distinct values in Search and the Worker composer, copies both over the X11 clipboard, and checks them again after alternating focus. The Worker Send action appears for its populated draft. [Native entry controls](entry-controls.json)

Build the window, Engine and probe together. The executable needs its normal Vulkan driver. On a Fedora headless machine, choose the lavapipe ICD. The receipt path must be new.

```sh
cargo build --locked -p amplefile-desktop --bin amplefile-desktop --example accessibility_smoke \
  -p amplefile-host --bin amplefile-engine
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  xvfb-run -a -s '-screen 0 1440x900x24' \
  target/debug/examples/accessibility_smoke target/debug/amplefile-desktop /tmp/amplefile-atspi.json
```

Additional dialogs, long Chats and macOS VoiceOver have separate acceptance criteria.
