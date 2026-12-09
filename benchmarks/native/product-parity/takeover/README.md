# Linux takeover qualification

Baseline was `424e4256`, the tip of `codex/rust-rebuild` when this lane
started. The [identity qualification](../identity/qualification.md) already
covers the release-written profile, folder placement, Electron update handoff,
and extracted installed launchers. This lane adds an actual signed DNF
transaction and readback of release-written keys.

The package receipt records the test tags `linux-0.4.2` and `linux-0.4.3`.
These were debug compilations with the released package identity. The
Fedora 44 container reused its original installation and had a 1500 MiB
memory limit. RPM builds and signing ran on the host and DNF ran in the
container. The public AmpleFile key stayed in the packages' enrollment
files. Only disposable keys signed the local repositories and their Rust
RPMs. [Package and signature digests](packages.json)

## Register evidence

| Finding | Result |
| --- | --- |
| BE-ENG-001 | The installed 0.4.1 desktop saved the synthetic OpenAI key through KWallet 6. The released-identity Rust Engine sent the inherited key to a loopback image provider, decoded the PNG reply, and left both ciphertext files byte-identical. `d8319fc0`, `2a77fc9e`, `65da0f35`. |
| BE-ENG-002 | The same real-desktop round trip passed with GNOME libsecret. The two runs checked which password store supplied the inherited key. `d8319fc0`. |
| BE-PLAT-001 | Rust opened the Connected Folder and the named Chat that the sandboxed 0.4.1 desktop wrote, without an AmpleFile profile override. `6285c9b9`. |
| BE-PLAT-002 | DNF replaced the published 0.4.1-1 with 0.4.2-1 from the local signed repository and left one AmpleFile package and desktop entry. `afe117b5`, `f7644ab8`. |
| BE-PLAT-003 | About, the CLI JSON and RPM metadata agreed for 0.4.2 and 0.4.3. `2bfff58e`, `dc9ab856`. |
| BE-PLAT-004 | The extracted RPM carried the released entry as `%config(noreplace)` and the committed key. The DNF upgrade kept the edited `enabled=0` file byte for byte. `301ed7a4`, `f7644ab8`. |
| BE-PLAT-005 | The guarded signer and a clean RPM key database passed with a disposable key. The production signer refused that keyring because it lacked the committed secret key. Production signing remains the owner's release step. `d8aa9bc5`, `301ed7a4`. |
| BE-PLAT-033 | The guarded repository fixture produced and verified two signed metadata revisions. It refused unsigned and foreign-signed builds, a missing or changed asset, a missing matching checksum, equal and older versions, and test URLs pointed at the production checkout. `d8aa9bc5`, `301ed7a4`. |
| BE-PLAT-034 | The first DNF attempt refused an unrelated `/usr/bin/amplefile` symlink. With the released link restored, the upgrade succeeded and `amplefile version --json` ran the Rust CLI. `f7644ab8`. |
| BE-PLAT-037 | DNF replaced the running 0.4.2 RPM with 0.4.3. About offered **Restart to Update**, cancel left the app running, and confirmation from the sidebar reopened the saved folder with a new Engine session. `6064a647`, `ae66272f`. |
| BE-PLAT-087 | The inherited Show Files and Open Folders settings survived. Moving the release-written service to a former-copy path exposed **Turn On**. One click restored the stable launcher, and a real FileManager1 `ShowItems` call selected the test file. `9ef7bb50`, `471e8aad`. |
| BE-PLAT-100 | The sidebar exposed the installed version and live announcement, then opened the same confirmation dialog as About. `6064a647`. |
| BE-PLAT-102 | A Worker command submitted after the DNF transaction received the restart refusal while the old Engine session stayed open. Relaunch selected the new release directory and a new session. `afe117b5`, `ae66272f`. |
| BE-PLAT-103 | The RPM window showed the released wording with the repository enabled and disabled, followed by the installed-version message and restart button. The extracted DEB, mounted AppImage and development windows reported that updates were unavailable. `6064a647`, `2bfff58e`. |

## Replay

Use fresh state, a private session bus and Xvfb for each window run.
Set `GVFS_DISABLE_FUSE=1` and `GIO_USE_VFS=local`. The credentials
script starts its own sessions and removes the profiles and records.
Both writers invoke the actual 0.4.1 renderer. Its Settings APIs write
the credentials and desktop-integration entries.

```sh
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo test --release --locked --offline -j 1 \
  -p amplefile-engine --lib --no-run --message-format=json > target/release-key-tests.jsonl
ENGINE_TEST=$(jq -r 'select(.target.name == "amplefile_engine" and .profile.test and .executable) | .executable' \
  target/release-key-tests.jsonl | tail -1)
benchmarks/native/product-parity/takeover/image-key.sh gnome-libsecret "$ENGINE_TEST"
benchmarks/native/product-parity/takeover/image-key.sh kwallet6 "$ENGINE_TEST"
benchmarks/native/product-parity/takeover/repository.sh
benchmarks/native/product-parity/takeover/release-identity.sh
```

The [repository fixture](repository.sh) signs and verifies its own RPM in
a database holding only the generated key. It tests missing, dirty and
mismatched build records, missing signatures,
missing releases, a mismatched uploaded RPM, a stale checksum, equal and
older versions, a production checkout combined with a local URL, and the
absence of the production secret key. It prepares two consecutive local
metadata commits.

Build and extract the two release-tagged RPMs as described in the
[native development guide](../../../../docs/native-rust.md#build-a-complete-local-fedora-bundle),
using `-j 1` for builds. Run the package verifier on each build and its
bundle.

```sh
python3 packaging/native/verify-linux.py "$BUNDLE" "$RPM" --scratch target/takeover/inspect
```

Create the signed local repositories with a fresh disposable key. The
[signing fixture](sign-fixture-repository.sh) verifies the copied RPMs
against a clean RPM key database and places the public key and detached
metadata signatures under the read-only input mount.

```sh
benchmarks/native/product-parity/takeover/sign-fixture-repository.sh \
  target/takeover/release-proof "$FIRST_RPM" "$SECOND_RPM"
```

Install the published 0.4.1 RPM in a Fedora container with
`--memory 1500m`. Verify it with the committed public key. The container
also needs Xvfb, xauth, xdotool, xprop, dbus-daemon, at-spi2-core,
python3-gobject, python3-pyatspi, GTK 3, the DBus introspection typelib,
Mesa's Vulkan driver, libxkbcommon-x11 and Openbox. No container step
should run alongside a Cargo build.

Run [seed-profile.py](seed-profile.py) with the installed, sandboxed
0.4.1 on the host, passing the Node executable as its one argument. Use
a fresh `/tmp/afseed.XXXXXXXX` HOME, corresponding `config`, `data`,
`cache` and `run` XDG folders, and a private D-Bus session without service
activation. Copy **only** the script's `handoff/` directory into the
container, at the original synthetic HOME path inside its filesystem.
The handoff contains the folder registration, named Chat, FileManager1
service and folder default. The 0.4.1 launch never saves a credential in
that profile. The empty named Chat is read explicitly by ID because both
builds omit message-less Chats from the list.

Place [container-upgrade.py](container-upgrade.py) under `/proof/drivers/`
and the existing accessibility driver and portal fixture under
`/proof/benchmarks/native/accessibility/`. Run the upgrade driver inside
the container in its private X11 and session bus, with HOME pointing at
the copied handoff and **without** an AmpleFile profile override. It
installs from a signed `file://` repository with both DNF signature
checks enabled, preserves an existing opt-out, and exercises the live
replacement and restart.

The [About probe](about-window.py) also accepts an extracted DEB root, a
type 2 AppImage or a development executable, plus the Openbox executable.
Run it with a separate profile, Xvfb and private D-Bus session for each
format. Its keyboard action focuses the window and opens Settings before
it reads About through AT-SPI. The AppImage runs mounted under the same
UID mapping as its private session bus.

## CLI rollback

The Fedora 44 round trip used `8055b94b` after merging `7fae869f`. The
host built RPM and DEB candidates from debug compilations tagged
`linux-0.4.4`. DNF 5.4.6.0 and RPM 6.0.2 ran in the reused 1500 MiB
container. The production key verified the published RPM. A disposable
key signed the 0.4.4-1 RPM and its local repository metadata.

Start [the rollback replay](container-rollback.sh) with the published
0.4.1-1 installed and `/proof` mounted read-only. Put the published RPM
in `/proof/downloads`, its verified replacement and signed metadata in
`/proof/rollback/repo`, and the disposable public key in
`/proof/rollback/public.asc`. The replay runs the system command as
`nobody` with a fresh profile, Xvfb and a private D-Bus session at every
step.

| DNF state | Installed RPM | `/usr/bin/amplefile` target | `amplefile version --json` |
| --- | --- | --- | --- |
| Baseline | 0.4.1-1 | `/opt/AmpleFile/bin/amplefile` | `ok: true`, 0.4.1 |
| Signed upgrade | 0.4.4-1 | `/opt/AmpleFile/amplefile` | `ok: true`, 0.4.4 |
| Downgrade to published RPM | 0.4.1-1 | `/opt/AmpleFile/bin/amplefile` | `ok: true`, 0.4.1 |
| Signed upgrade again | 0.4.4-1 | `/opt/AmpleFile/amplefile` | `ok: true`, 0.4.4 |

During the downgrade, the published `%post` reported that it left the
existing link in place. The outgoing Rust `%postun` restored the legacy
link after RPM removed the owned path. The extracted RPM `%postun` and
DEB `postrm` also passed disposable filesystem checks for both target
paths, regular files, dangling symlinks, full removal, and a missing target.

| Verified artifact | SHA-256 |
| --- | --- |
| Packaged 0.4.4-1 RPM | `91016ba9ac3cba411aef7258d24e5c50b38b2622b407bcb1f4dca8c6d8f436b9` |
| Signed 0.4.4-1 RPM | `6f86d07ef397208971da3fb99b76bd4abd529197bcda8f89a46a705277907793` |
| Signed repository `repomd.xml` | `956bf28156ac684c7e0d355f7bc7ca2180772b8999efbf60b954ec05b916516b` |
| Repository `repomd.xml.asc` | `b038729be92d41c2d1be19ce1505d243a0640e677f09b0ab0a6b376d77e1bed8` |
| Packaged 0.4.4 DEB | `e7e638a36643a596fd80cc34a5066cd2f753daa6796c63dc1e9f58ddbd14a957` |

The takeover container and its writable layer were removed after replay.
The pre-existing Fedora 44 base layer is shared with the GNOME Fedora
and wlroots acceptance images. The takeover container and mount audits
were empty.

## Pre-release review replay

The review used clean optimized builds of `890239d4` from the disposable
tags `linux-0.4.5` and `linux-0.4.6`. The release build refused a missing
tag, a tag pointing away from HEAD, a dirty checkout after a cached build,
and the debug profile. Both package records captured the clean source commit.
The repository fixture refused missing provenance and mismatched or dirty
source, then verified re-signing and the updated provenance checksums.

[The container replay](container-review.py) used the Fedora 44 base and a
1500 MiB limit. Run it with 0.4.1 installed, with the synthetic Worker script
and replay driver under `/proof/review/`, and with the private Xvfb, D-Bus
and accessibility setup described above. Create the signed repository for
this replay at `target/takeover/review/repository` using the signing fixture.

DNF first refused an unrelated `/usr/bin/amplefile` symlink and preserved
the installed 0.4.1. The signed sequence then completed
`0.4.1-1 → 0.4.5-1 → 0.4.6-1 → 0.4.1-1 → 0.4.6-1`. About and the CLI
reported the tagged versions. With the production repository disabled,
the old window offered Restart to Update. After that window closed, a
newly launched 0.4.6 window offered the same action while still connected
to the old Engine. The replacement CLI refused a new turn. The accepted
Worker used the pinned 0.4.5 CLI after RPM removed its release folder.
Confirming the restart retired the old Engine, and the new session read
the completed turn. The downgrade restored the working 0.4.1 command and
the second signed upgrade restored the Rust command.

| Artifact | SHA-256 |
| --- | --- |
| Verified 0.4.5-1 RPM | `5d06c4cfaee07c4ad53661da640545a199592cf52a7370f2d49a9893a75fab57` |
| Verified 0.4.6-1 RPM | `e71fb487ca01aa371939a8084eaa39b958004f498bd75b893fc32daa1e1d14ec` |
| Verified 0.4.6 DEB | `6a07ea07f780bd049cfbddfcf8a214b10e1d7acf0fba893059e8ca2537d037ea` |
| Verified 0.4.6 AppImage | `438344e43b8e382f0693078d531a4c0381bcc8114e14439798d5e372a3dd4e05` |
| Locally signed 0.4.5-1 RPM | `54692e3a1b1de8957aaeaf912d5a5271d68170238dad61671624dbed5ece451b` |
| Locally signed 0.4.6-1 RPM | `827938fcfedb6ea0cb774537c09f243c88b4f2f57342df1e7a2ec1293b657b1e` |

The test container and its writable layer were removed after replay.
The Fedora base is shared by the GNOME Fedora and wlroots acceptance
images. The takeover container and mount audits found no remaining entries.

## Downloaded inputs

| Input | Version and license | SHA-256 |
| --- | --- | --- |
| [AmpleFile RPM](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/AmpleFile-0.4.1-1-linux-x86_64.rpm) | 0.4.1-1, MIT and bundled notices | `8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c` |
| [AmpleFile SHA256SUMS](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/SHA256SUMS) | 0.4.1 checksum manifest | `702b9a4730ee59e5cbca2623f229e3f11de5a51c72613bc276eb62424ae046cc` |
| [AppImage runtime](https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64) | 20251108, MIT and bundled notices | `2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d` |
| [Squashfs tools](https://github.com/plougher/squashfs-tools/archive/refs/tags/4.7.4.tar.gz) | 4.7.4, GPL-2.0 | `91c49f9a1ed972ad00688a38222119e2baf49ba74cf5fda05729a79d7d59d335` |
| [Debian dpkg](https://deb.debian.org/debian/pool/main/d/dpkg/dpkg_1.22.22_amd64.deb) | 1.22.22, GPL-2.0-or-later | `3e800c6d75e8e709007ed1c356e5fa8509a75c1694fb0a1183709abc9cfdc1f3` |

The packages reused the pinned reader models from the local build cache and
the licensed Node, npm, and Granite files extracted from the published RPM. The [Fedora dependency inventory](fedora-inputs.tsv) records the 260 packages fetched by DNF from the Fedora 44 base and updates repositories. Each row uses the RPM version, license, repository location and SHA-256 from the cached metadata.
The DNF proof used a copy of Fedora's `DBus-1.0.typelib` from
`gobject-introspection-1.86.0-3.fc44` in the private input mount when
the container's DNS became unavailable. Its SHA-256 is
`0843f4d6a549703df7c07f8e96d3c47752123ecf910c7571d786f5347fa02234`.

## Final checks

The workspace suite uses a disposable HOME, XDG directories, Xvfb and a
private session bus. The existing lane `LIBRARY_PATH` supplies the
xkbcommon-x11 link. The test command includes the Engine's custom
`harness_protocols` executable.

```sh
cargo fmt --all
cargo fmt --all --check
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --workspace --all-targets --locked --offline -j 2 -- -D warnings
GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local \
  /usr/bin/python3 benchmarks/native/journey-process.py dbus-run-session -- \
  xvfb-run -a -s '-noreset -screen 0 1440x900x24' \
  cargo test --workspace --locked --offline -j 1 --no-fail-fast
rg -F 'amplefile-rust-lanes/takeover' /proc/mounts
```

Formatting, workspace checking and strict workspace Clippy passed. After
the pre-release review the workspace suite reported 591 passed, zero
failures and 21 tests marked ignored. The custom Engine harness passed
all 34 scenarios. The separate release-key probe passed once per real
keyring backend. The package verifier passed both optimized RPMs and
the optimized 0.4.6 DEB and AppImage, in addition to the earlier rollback
candidates.
