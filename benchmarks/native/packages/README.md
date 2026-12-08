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

The [native development guide](../../../docs/native-rust.md) contains the release-mode build commands. `local_rpm BUNDLE OUTPUT_DIRECTORY REVISION` produces each RPM. Use a larger positive revision for the second candidate. The release's `linux-installed-smoke` seed initializes a disposable profile. The Rust `profile_journey` driver accepts `native-read` or `release`, a desktop executable, matching CLI, that profile and a new receipt path. The `native_smoke` driver accepts the installed binary directory, an independently installed Pi executable and a new receipt path. [Profile driver](../profile/README.md)

## Fedora AppImage

The [AppImage receipt](linux-appimage.json) identifies the immutable type 2 image. A private user and mount namespace admitted the FUSE mount. The window reopened an existing folder, then an invocation through a symlink named `amplefile` selected the CLI from that same image. A genuine Pi continued the release-created Chat through a local scripted model. The driver checked the earlier reply, the new reply, its request and receipt. [Worker continuation](linux-appimage-worker.json)

Build with `local_linux_package appimage BUNDLE OUTPUT_DIRECTORY PINNED_RUNTIME`. The executable accepts the x86-64 runtime digest recorded in its source. For this rootless Fedora run, `FUSERMOUNT_PROG=/usr/bin/fusermount3` explicitly selects the host's FUSE helper. Without this override in the mapped-user namespace, the upstream runtime emits a diagnostic on stdout before the CLI JSON. Open the image on a dedicated X server or compositor. The ordinary `amplefile` symlink and the desktop must both point to the same image.

## Apple silicon

On macOS, build the Rust executables and model helpers with `MACOSX_DEPLOYMENT_TARGET=14.0`. Run `local_candidate BINARY_DIRECTORY RELEASE_MODEL_DIRECTORY OUTPUT_DIRECTORY`, then `local_macos BUNDLE OUTPUT_DIRECTORY`. The first step ad-hoc signs the local Engine and builds its Computer Control helper against the signed Engine identity. The second places the helper in its own `AmpleFile Computer.app`, verifies each arm64 binary, signs from the inside out, and verifies the enclosing `AmpleFile Rust Development.app`. The helper opens under its separate Accessibility identity. This lane requires Apple's `lipo`, `plutil` and `codesign`. The two property lists were parsed on Fedora. A signed Apple-silicon bundle run, Finder launch, VoiceOver, TCC, update and hardware performance each require a Mac qualification receipt.
