# Native package verification

The Fedora 44 machine has the released AmpleFile 0.4.1 RPM installed. The candidate uses the package name `amplefile-native-local`, its own application ID and the default profile **AmpleFile Rust Development**. All installation, upgrade and Chat checks here used disposable directories.

## Fedora RPM

The [RPM receipt](../linux-rpm.json) identifies the source commit, both package revisions, the candidate manifest, byte size and SHA-256. The package contains the GPUI window, Engine, CLI, document reader, embedding worker, model, AmpleFile license, and model license. See the bundle manifest for the packaged files. Its isolated RPM database contained the host's dependency records. The first candidate opened the release-created fixture. A real `rpm -U` upgraded the application in the same root. Package digest verification, a scriptlet inspection and the post-upgrade `rpm -V --noscripts` passed. The installed files matched every size and digest in the bundle manifest.

| Phase | Evidence |
| --- | --- |
| Initial install opens the existing profile | [Previous candidate](linux-before-upgrade.json) |
| Upgraded window reads the prior Chat, Role, History and file contents | [Upgraded profile](linux-upgraded-profile.json) |
| Installed Worker invokes the file CLI, settles its request and survives restart | [Worker and restart](linux-upgraded-worker.json) |
| Prior Electron release reopens the profile | [Released readback](linux-release-readback.json) |

The second CLI lane also built and extracted a fresh Fedora debug RPM with
the full helper and model bundle. The verifier checked 17 payload files,
the preview-only installation footprint, package metadata, Vulkan and portal
dependencies, recommendations, and the eight released PNG sizes plus the
scalable icon. The artifact used level 3 Zstandard compression through a
private `rpmbuild` wrapper for the lane's memory limit. DEB tooling and the
new AppImage artifact were unavailable for this pass. [RPM receipt](linux-cli2-rpm.json)

The third CLI lane verified a fresh RPM and type 2 AppImage from the same
17-file bundle. The RPM retained the preview identity, required Linux
dependencies and GNOME Keyring recommendation. [RPM receipt](linux-cli3-rpm.json) · [AppImage receipt](linux-cli3-appimage.json)

The [native development guide](../../../docs/native-rust.md) contains the release-mode build commands. `local_rpm BUNDLE OUTPUT_DIRECTORY REVISION` produces each RPM. Use a larger positive revision for the second candidate. The release's `linux-installed-smoke` seed initializes a disposable profile. The Rust `profile_journey` driver accepts `native-read` or `release`, a desktop executable, matching CLI, that profile and a new receipt path. The `native_smoke` driver accepts the installed binary directory, an independently installed Pi executable and a new receipt path. [Profile driver](../profile/README.md)

Use the package verifier with the bundle that produced the artifact. It
checks package metadata and dependencies, install script presence, the
preview command and desktop identities, all icon sizes, and the payload
against the manifest. It extracts files into the supplied scratch directory.

```sh
python3 packaging/native/verify-linux.py "$bundle" "$artifact" --scratch target/package-inspection
```

RPM verification uses `rpm`, `rpm2cpio` and `cpio`. DEB verification uses
`dpkg-deb`. AppImage verification uses the image's extraction mode. All
three use `desktop-file-validate`.

## Fedora AppImage

The [AppImage receipt](linux-appimage.json) identifies the immutable type 2 image. A private user and mount namespace admitted the FUSE mount. The window reopened an existing folder, then an invocation through a symlink named `amplefile` selected the CLI from that same image. A genuine Pi continued the release-created Chat through a local scripted model. The driver checked the earlier reply, the new reply, its request and receipt. [Worker continuation](linux-appimage-worker.json)

Build with `local_linux_package appimage BUNDLE OUTPUT_DIRECTORY PINNED_RUNTIME`. The executable accepts the x86-64 runtime digest recorded in its source. For this rootless Fedora run, `FUSERMOUNT_PROG=/usr/bin/fusermount3` explicitly selects the host's FUSE helper. Without this override in the mapped-user namespace, the upstream runtime emits a diagnostic on stdout before the CLI JSON. Open the image on a dedicated X server or compositor. The ordinary `amplefile` symlink and the desktop must both point to the same image.


The [activation driver](../product-parity/appimage-activation.py) enables the
picker and Preview File Reveal in Settings, quits the application, then
runs a portal Open request and a preview `ShowItems` request in a private
session. The driver passed on Fedora with a disposable launcher that started
the preview in a fresh AppDir for each invocation. The real XDG frontend
also activated a rebuilt type 2 AppImage after Quit removed its initial
FUSE mount. The chooser returned the selected fixture URI and the preview
File Reveal service started a new window for the fixture. A second run
launched the image from a folder containing a space and checked that each
cold activation released its new mount. The artifact used
fresh preview application binaries and cached document, index and Wayland
helpers. [Type 2 AppImage verification](linux-cli3-appimage.json)

```sh
AMPLEFILE_TEST_REQUIRE_FUSE=1 FUSERMOUNT_PROG=/usr/bin/fusermount3 \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json LP_NUM_THREADS=2 \
  unshare -Ur -m -- python3 benchmarks/native/product-parity/appimage-activation.py "$appimage"
```

## Apple silicon

On macOS, build the Rust executables and model helpers with `MACOSX_DEPLOYMENT_TARGET=14.0`. Run `local_candidate BINARY_DIRECTORY RELEASE_MODEL_DIRECTORY OUTPUT_DIRECTORY`, then `local_macos BUNDLE OUTPUT_DIRECTORY`. The first step ad-hoc signs the local Engine and builds its Computer Control helper against the signed Engine identity. The second places the helper in its own `AmpleFile Computer.app`, verifies each arm64 binary, signs from the inside out, and verifies the enclosing `AmpleFile Rust Development.app`. The helper opens under its separate Accessibility identity. This lane requires Apple's `lipo`, `plutil` and `codesign`. The two property lists were parsed on Fedora. A signed Apple-silicon bundle run, Finder launch, VoiceOver, TCC, update and hardware performance each require a Mac qualification receipt.
