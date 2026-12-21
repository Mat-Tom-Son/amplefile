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

The [native development guide](../../../docs/native-rust.md) contains the release-mode build commands. `local_rpm BUNDLE OUTPUT_DIRECTORY` reads the RPM release from the metadata produced by `AMPLEFILE_LINUX_RELEASE_TAG`. The release's `linux-installed-smoke` seed initializes a disposable profile. The Rust `profile_journey` driver accepts `native-read` or `release`, a desktop executable, matching CLI, that profile and a new receipt path. The `native_smoke` driver accepts the installed binary directory, an independently installed Pi executable and a new receipt path. [Profile driver](../profile/README.md)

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
picker in Settings, quits the application, then runs a portal Open request
in a private session. The driver passed on Fedora with a disposable launcher that started
the preview in a fresh AppDir for each invocation. The real XDG frontend
also activated a rebuilt type 2 AppImage after Quit removed its initial
FUSE mount. The chooser returned the selected fixture URI. A second run launched the
image from a folder containing a space and checked that the chooser released
its new mount. The artifact used
fresh preview application binaries and cached document, index and Wayland
helpers. [Type 2 AppImage verification](linux-cli3-appimage.json)

```sh
AMPLEFILE_TEST_REQUIRE_FUSE=1 FUSERMOUNT_PROG=/usr/bin/fusermount3 \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json LP_NUM_THREADS=2 \
  unshare -Ur -m -- python3 benchmarks/native/product-parity/appimage-activation.py "$appimage"
```

## Apple silicon

Follow the [Apple silicon preview build](../../../docs/native-rust.md#build-the-apple-silicon-preview). The first packager, `local_candidate`, signs the Engine ad hoc and compiles the Computer Control helper for that exact Engine code hash. The second, `local_macos`, checks the arm64 binaries and property lists, signs the nested helper and outer app, and verifies the bundle. The helper’s signing identifier is the development app ID with `.computer` appended. Its display name is **AmpleFile Rust Development Computer**. The optional `--sign-development-helper` switch on `local_macos` selects a local Apple Development identity for the helper alone. It requires a usable identity and never chooses a Developer ID distribution certificate.

On macOS 26.4.1 on Apple silicon, the local preview and the 0.4.0 Electron app ran together with disposable profiles. Checks covered a second launch with a folder path, connection and customization, tabs and windows, file duplication, deletion and Undo, PDF preview, search inside the PDF and CLI requests. This local run leaves VoiceOver, live provider sign-in, Computer Control permission grants, distribution signing, updates and performance qualification open.
