# Linux Automation Settings

The driver operates the actual file-manager window, Settings and AmpleFile Agent through AT-SPI and keyboard input. It registers disposable folders through the CLI, enables two proposals through Settings and checks the copied file bytes and durable records independently. A local Claude protocol fixture holds the Worker until the driver releases it, so the running step can be observed before it settles. All file, XDG and application state lives under a temporary home and profile.

The seven checks, the three run outcomes, the copied file digest and the SHA-256 hashes of the tested debug executables are in [linux.json](linux.json). The retained frames show [folder filtering](frames/folder-filter.png), the [unsent multiline draft](frames/unsent-draft.png), the [running Worker after a completed copy](frames/running.png) and the [settled run](frames/settled.png). During two idle refresh intervals the act journal stayed the same size. A further run started through the external CLI appeared on the open Settings page and settled without manual refresh.

Build the native desktop, host, CLI, and desktop's window-smoke example. The external driver needs Xvfb, D-Bus, AT-SPI 2, GTK 3 Python bindings, ImageMagick, xdotool, and a software Vulkan driver. Supply a new evidence directory for each run.

```sh
cargo build --locked -p amplefile-desktop -p amplefile-host -p amplefile-cli
cargo build --locked -p amplefile-desktop --example window-smoke
evidence=$(mktemp -d)
env -u WAYLAND_DISPLAY xvfb-run -a -s '-noreset -screen 0 1440x900x24' dbus-run-session -- \
  /usr/bin/python3 benchmarks/native/automation-settings/private.py \
  "$PWD/target/debug" "$evidence" "$PWD/target/debug/examples/window-smoke" "$(command -v xdotool)"
```

The focused Rust tests exercise selection with shared Connected Folder identities, desktop-only access to the read projection, and grouping an accepted step and its partial completion under one run. The visual and behavior reference was the installed Linux 0.4.1-1 Settings page and the Linux 0.4.0 Automations and popover source. This run exercised the native application locally with a protocol fixture.
