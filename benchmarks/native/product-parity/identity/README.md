# Linux 0.4.1 identity and profile qualification

The behavior reference is `linux-0.4.1` at
`a11465b3e98bf2ec4524cfdc59b821277d305e9b`. Use a fresh synthetic profile
under `target/`, a private session bus and an isolated X display. Set
`GVFS_DISABLE_FUSE=1` and keep HOME and XDG paths inside the fixture.
See the [qualification report](qualification.md) for observed results.

1. Seed a Connected Folder, Chat, History, request and Worker model using
   0.4.1's `scripts/linux-installed-smoke.mjs --phase seed`. Use its
   loopback provider and the pinned Pi from the registry. Its child process
   allow-list must pass `GVFS_DISABLE_FUSE`, `GIO_USE_VFS`, and
   `XDG_CACHE_HOME` through to Electron.
2. Execute `seed-release.mjs SOURCE FIXTURE` using Node 24 with
   `--experimental-transform-types`. Point `AMPLEFILE_DESKTOP_STATE_DIR`
   and `AMPLEFILE_STATE_DIR` at `FIXTURE/state`. It calls the released
   sidebar, placement, recent and Smart Search writers. It seeds the
   private desktop-preferences format directly.
3. In the real released renderer, `seed-renderer.mjs FIXTURE` uses
   localhost DevTools discovery to store the tab and appearance choices
   under the released origin. Launch the release on the private display
   with `--remote-debugging-port=0`. Quit that app and reapply the
   source-written positions with `seed-release.mjs` before the Rust launch.
4. Start a disposable GNOME Keyring on the private bus. Launch
   `safe-storage.cjs` as the standalone Electron 43.9.1 app with a package
   whose name is `amplefile-desktop`, product name is `AmpleFile`, and
   main is that script. Use `--password-store=gnome-libsecret`,
   `AMPLEFILE_PRIVATE_KEYRING_TEST=identity-fixture`, and
   `IDENTITY_KEY_STEP=write`. This creates the test record in place.
5. On a private X11 display with a window manager and AT-SPI, run
   `desktop-readback.py RUST_DESKTOP RUST_CLI FIXTURE RECEIPT.json`.
   Use a released-identity build, add `.qualification-hidden.txt` to the
   fixture Connected Folder, and seed the XDG folder default with the
   released desktop entry and `fixture-files.desktop` as the recorded
   previous handler. The probe checks the painted window, original
   placements, the chooser's D-Bus initial folder and on-disk shared data.
   It changes and removes a synthetic Google key, checks the downgrade
   notice in Settings and verifies the original ciphertext checksum.
   It prints neither the session token nor the decrypted key.
6. Reopen the same record with standalone Electron after Rust, this time
   with `IDENTITY_KEY_STEP=read`. Run the release's
   `linux-installed-smoke.mjs --phase verify` for the complete profile
   readback in a separate private session.
7. Run `launch-extracted.py EXTRACTED_RPM SCRATCH RECEIPT.json` on a fresh
   private bus and display, with the extracted tree under `SCRATCH`.
   It uses the existing desktop entry ID through Gio and the extracted
   `/usr/bin/amplefile-desktop` link. A private mount namespace supplies
   the new `/opt/AmpleFile` while the host package stays in place.
8. Run the public 0.4.1 RPM's extracted `bin/amplefile` against the Rust
   executable with `AMPLEFILE_CLI_APP` and disposable `AMPLEFILE_CLI_STATE_DIR`
   and `AMPLEFILE_DESKTOP_STATE_DIR` pointing at the same directory. The old
   `connected-folders list --json` command should exit 6 with `unavailable`
   on stdout and leave the Rust Engine stopped.
9. Run `check-electron-update.mjs SOURCE OLD_ASAR RUST_BUNDLE SCRATCH` with
   Node 24. Use the old ASAR from the public extracted RPM. The test runs
   0.4.1's watcher and records the order of its restart callbacks after
   replacing the watched ASAR in the scratch directory.
10. Run `restart-extracted.py EXTRACTED_RPM SCRATCH RECEIPT.json` on a private
    bus and X11 display with Openbox and `xprop`. It replaces the marker and
    executables in the disposable tree, confirms **Restart to Update** and
    observes the new executable, a fresh Engine session and the saved tab.
11. Run `check-safety.py RUST_BIN_DIR ELECTRON_EXE SCRATCH RECEIPT.json`
    on a private bus and display. Use the released-identity Rust binaries
    under `target/` and the standalone Electron executable from step 4.
    Set HOME and the XDG directories inside `SCRATCH`. The probe verifies
    both profile lock directions with Chromium and checks that a loose
    binary requires an explicit profile.

## Downloaded qualification inputs

The package artifacts are local test builds. The public 0.4.1 RPM supplies
the pinned Node/npm and Granite payload for package builds, and a reference
desktop entry for comparison. The installed release is used only for
isolated app observation and synthetic fixture writers.

| Input | Version and license | SHA-256 |
| --- | --- | --- |
| [AmpleFile Linux RPM](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/AmpleFile-0.4.1-1-linux-x86_64.rpm) | 0.4.1 release 1, MIT with bundled notices | `8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c` |
| [Published AmpleFile checksums](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/SHA256SUMS) | 0.4.1 checksums | `702b9a4730ee59e5cbca2623f229e3f11de5a51c72613bc276eb62424ae046cc` |
| [AppImage x86-64 runtime](https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64) | 20251108, MIT with upstream bundled notices | `2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d` |
| [Squashfs tools](https://github.com/plougher/squashfs-tools/archive/refs/tags/4.7.4.tar.gz) | 4.7.4, GPL-2.0 | `91c49f9a1ed972ad00688a38222119e2baf49ba74cf5fda05729a79d7d59d335` |
| [Electron x64](https://github.com/electron/electron/releases/download/v43.9.1/electron-v43.9.1-linux-x64.zip) | 43.9.1, MIT with bundled notices | `e533f1e5c5444359f13a01d0f622b03eb3605e8153fe75deec529511841c591b` |
| [Published Electron checksums](https://github.com/electron/electron/releases/download/v43.9.1/SHASUMS256.txt) | 43.9.1 checksums | `4372fea3cfddc9bb4b4b428f5e8788977f5098ad3e7cb9113ee8c534d050d930` |
| [dpkg](https://deb.debian.org/debian/pool/main/d/dpkg/dpkg_1.22.22_amd64.deb) | 1.22.22, GPL-2.0-or-later | `3e800c6d75e8e709007ed1c356e5fa8509a75c1694fb0a1183709abc9cfdc1f3` |
| [xdotool](https://deb.debian.org/debian/pool/main/x/xdotool/xdotool_3.20160805.1-5.1_amd64.deb) | 3.20160805.1-5.1, BSD-3-Clause | `98ac8681533b01020c7288fb2e9de403d586747dab48cfd58e04cb00d0c44fb1` |
| [libxdo3](https://deb.debian.org/debian/pool/main/x/xdotool/libxdo3_3.20160805.1-5.1_amd64.deb) | 3.20160805.1-5.1, BSD-3-Clause | `d634e25d2b50af140ee9f44bab507fcfb665f3556fd483faefdb56e85598cc12` |
| [Openbox](https://deb.debian.org/debian/pool/main/o/openbox/openbox_3.6.1-12+b2_amd64.deb) | 3.6.1-12+b2, GPL-2.0-or-later | `2250f7758694066d67b622b9612e942a9c0a06edb92c72bb948928320f891853` |
| [libobrender](https://deb.debian.org/debian/pool/main/o/openbox/libobrender32v5_3.6.1-12+b2_amd64.deb) | 3.6.1-12+b2, GPL-2.0-or-later | `f84c607b744f672429f310a95e3c85bad58a6002781283af62ea2a74e36c70b1` |
| [libobt](https://deb.debian.org/debian/pool/main/o/openbox/libobt2v5_3.6.1-12+b2_amd64.deb) | 3.6.1-12+b2, GPL-2.0-or-later | `f590a93c50bf7587ba8e6d9999df430566d04dc7447b2135bc7f2eb5ffc34c5a` |
| [Imlib2](https://deb.debian.org/debian/pool/main/i/imlib2/libimlib2t64_1.12.4-2_amd64.deb) | 1.12.4-2, Imlib2 license | `0abd807eb797a05bbcaa52f30b31f95c348859a110f5f680d7370661158267a4` |

Additional OCR tools for the window drivers came from Debian.

| Input | Version and license | SHA-256 |
| --- | --- | --- |
| [Tesseract](https://deb.debian.org/debian/pool/main/t/tesseract/tesseract-ocr_5.5.0-1+b1_amd64.deb) | 5.5.0-1+b1, Apache-2.0 | `9075f944564f5e567f77b218696530125cf2cf70ee64b497df3d5173bf422c7e` |
| [libtesseract5](https://deb.debian.org/debian/pool/main/t/tesseract/libtesseract5_5.5.0-1+b1_amd64.deb) | 5.5.0-1+b1, Apache-2.0 | `3261b2b3e1d6f5207512b93f531ef4b531f4160890b8e5cf4e65b989f6ba3ceb` |
| [Tesseract English data](https://deb.debian.org/debian/pool/main/t/tesseract-lang/tesseract-ocr-eng_4.1.0-2_all.deb) | 4.1.0-2, Apache-2.0 | `9242d054563262398f8cf41fbd96fcc72f9dde70db16de18539882a6cff74f9d` |

The [npm tarball inventory](npm-inputs.tsv) records the pinned Pi and its
transitive downloads. The tools were extracted or built in the lane's
scratch directory. No system package was installed.
