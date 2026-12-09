# Build and install the Linux preview

The Rust preview uses GPUI, the AmpleFile Engine and a local shell CLI. Its package is `amplefile-native-local`, its app id is `com.amplefile.desktop.rust-development`, and its normal profile is `AmpleFile Rust Development` under `XDG_CONFIG_HOME` or `~/.config`. The installed CLI is `/usr/bin/amplefile-native`. The Linux release keeps its own package, desktop id, settings, credential entries and command.

## Build

Use Git, Cargo, an edition-2024 Rust toolchain that can build the locked dependencies, and a C toolchain. On Fedora install development libraries for Fontconfig, FreeType, xkbcommon, xkbcommon-x11, Xcursor, Xfixes and Xrandr. The desktop needs a working Vulkan stack and a Wayland or X11 session. See the [native build commands](native-rust.md#build-a-complete-local-fedora-bundle) to include the helpers and pinned model for OCR and Smart Search.

```sh
cargo build --locked --workspace -j 3
cargo check --workspace --all-targets --locked --offline -j 3
```

For testing, set `AMPLEFILE_DESKTOP_STATE_DIR` to your disposable profile. The preview also accepts `AMPLEFILE_STATE_DIR` as a fallback for the desktop and Engine when the desktop-specific variable is unset. `AMPLEFILE_CLI_STATE_DIR` selects a profile for the CLI alone. Use an isolated home, XDG directories and session bus for integration changes. [Contributing](../CONTRIBUTING.md#first-run)

GPUI prefers native Wayland when `WAYLAND_DISPLAY` is set. The released Linux app uses X11, including XWayland on a Wayland desktop. Native Wayland leaves window placement and activation to the compositor. Saved dimensions and tabs can restore, while the compositor decides the position and whether an activation raises the window. Computer Control on Wayland uses a shared screen grant. X11 has its own window observation and input path. For a private comparison using X11, unset `WAYLAND_DISPLAY` and use the isolated `DISPLAY` supplied by Xvfb. [Linux Computer Control](native-rust.md#computer-control-on-linux)

## Package and install

The local package tools take a bundle produced by `local_candidate`. `local_rpm` writes the Fedora RPM. `local_linux_package` creates a DEB or AppImage using the tools documented with the package checks. Pass the Linux 0.4.1 Engine directory to `local_candidate` so it stages the
pinned Node and npm distribution with its licenses. Assembly also collects
the locked Rust dependency notices from Cargo's offline cache. Keep a local
build's complete bundle and companion helpers together. The RPM and DEB declare a Mesa Vulkan driver for software rendering, XDG Desktop Portal and libsecret. GNOME Keyring is a recommended Secret Service implementation. The packages recommend Tesseract and English language data for offline OCR. The document reader can still index supported embedded text without OCR. [Build and package verification](../benchmarks/native/packages/README.md)

On the target DEB distribution, build the Rust binaries and run the DEB
builder there so `dpkg-shlibdeps` can resolve their ABI requirements from
that distribution's package database. The DEB owns its executable
`/usr/bin/amplefile-native` script. It forwards arguments to the preview CLI.

Inspect each package with `verify-linux.py` before using it. From a clean
checkout at the bundle's recorded revision, assemble an offline handoff
with `packaging/native/record-linux-release.py BUNDLE NEW_DIRECTORY ARTIFACT...`.
It verifies each installer and writes the source archive, build and source
records, and `SHA256SUMS`. Run `sha256sum -c SHA256SUMS` inside that directory.

Install a local RPM on a machine or package-test root you intend to use for the preview. On a Fedora desktop, open **AmpleFile Rust Development** from the launcher. Launch an AppImage from a stable path and use **Settings → Command Line** to add its preview command to Terminal. The chooser registers the stable AppImage launcher for later activation. Settings → File Manager offers the preview's desktop integrations. Package installation leaves existing folder defaults and the released launcher in place.

When a system package replaces the running preview, **Settings → About** and
the sidebar offer **Restart to Update**. This also applies to a replacement
with the same version or an older version. The confirmation names running
Worker Chats and the AmpleFile Agent while it is working or compacting a Chat.
About and the sidebar show restart progress while the Engine settles work and
retires its session. The desktop logs a shutdown error and opens the installed
preview even if the Engine does not finish within 30 seconds.

Before uninstalling the preview package or removing its AppImage, turn off its integrations and remove its Terminal link in Settings. Removing a package does not clean up those per-user desktop registrations and links. Application state and ordinary Connected Folder files remain on disk.

On Linux, **Open Terminal Here** prefers the default configured with
`xdg-terminal-exec`. If there is no default, it tries `TERMINAL` and then
installed terminals. `TERMINAL` can name an executable and arguments, for
example `wezterm start`.

## Compare with Linux 0.4.1

Use a fresh profile for each app. Launch the installed release only in an isolated D-Bus and Xvfb session with separate home, config, data, cache and application-state directories. Record the exact inputs, build and results. The [CLI contract grader](../benchmarks/native/contracts/README.md) checks paired behavior and [window measurements](../benchmarks/native/window/README.md) record visible evidence.

The preview package commands create local artifacts. The signed Linux release and its upgrade path are separate from preview development packaging. A local preview verification does not publish a release or promote the preview to the release's identity.
