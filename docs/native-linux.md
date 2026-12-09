# Build and install the Linux preview

The Linux packages use AmpleFile’s released profile, package, desktop entry and CLI. A local development build defaults to **AmpleFile Rust Development** under `XDG_CONFIG_HOME` or `~/.config` and uses the development app ID `com.amplefile.desktop.rust-development`. [Linux build and upgrade contract](linux-build.md)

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
build's complete bundle and companion helpers together. The RPM and DEB declare a Mesa Vulkan driver for software rendering, XDG Desktop Portal and libsecret. GNOME Keyring is a recommended Secret Service implementation. Offline OCR uses the models bundled in the document reader. The package includes their licenses and attribution. [Build and package verification](../benchmarks/native/packages/README.md)

Pass `AMPLEFILE_LINUX_RELEASE_TAG="$TAG"` inline on the `--release` build commands from a clean checkout of the owner’s Linux tag. Build against the oldest supported DEB distribution and verify dependencies against that distribution. The package identifies its minimum glibc requirement from the binaries supplied. The package owns both `/usr/bin/amplefile-desktop` and `/usr/bin/amplefile`.

Inspect each package with `packaging/native/verify-linux.py` before using it. The verifier checks the embedded OCR models against their pinned sizes and digests, checks their license notices, and checks the RPM and DEB dependency metadata. PDF previews use the bundled Rust renderer. From a clean checkout at the bundle’s recorded revision, assemble an offline handoff with `packaging/native/record-linux-release.py BUNDLE NEW_DIRECTORY ARTIFACT...`. It extracts each installer and writes source and build records and `SHA256SUMS`. [Release handoff](linux-build.md)

When a system package replaces a running AmpleFile RPM, **Settings → About**
and the sidebar offer **Restart to Update** with the repository enabled or
disabled. A newly opened window also offers it when the previous Engine is
still running. The confirmation names running
Worker Chats and the AmpleFile Agent while it is working or compacting a Chat.
About and the sidebar show restart progress while the Engine settles work and
retires its session. The desktop logs a shutdown error and opens the installed
app even if the Engine does not finish within 30 seconds.

Before uninstalling the package or removing its AppImage, turn off its integrations and remove its Terminal link in Settings. Removing a package does not clean up those per-user desktop registrations and links. Application state and ordinary Connected Folder files remain on disk.

On Linux, **Open Terminal Here** prefers the default configured with
`xdg-terminal-exec`. If there is no default, it tries `TERMINAL` and then
installed terminals. `TERMINAL` can name an executable and arguments, for
example `wezterm start`.

## Compare with Linux 0.4.1

Use a fresh profile for each app. Launch the installed release only in an isolated D-Bus and Xvfb session with separate home, config, data, cache and application-state directories. Record the exact inputs, build and results. The [CLI contract grader](../benchmarks/native/contracts/README.md) checks paired behavior and [window measurements](../benchmarks/native/window/README.md) record visible evidence.

The package commands build local artifacts for inspection. Signing and publication are separate owner release steps.
