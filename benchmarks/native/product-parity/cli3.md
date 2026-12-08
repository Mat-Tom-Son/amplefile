# CLI and Linux integration third pass

This pass began with 24 open BE-PLAT findings. The release reference was the
installed Linux 0.4.1 build. The Rust preview uses its own
**AmpleFile Rust Development** profile, `amplefile-native-local` package,
`com.amplefile.desktop.rust-development` application ID and
`/usr/bin/amplefile-native` command. The four preview-only CLI commands
remain available pending the owner decision.

## Qualification

- The [paired CLI contract](../contracts/cli3-flags.json) matched all 80 cases
  with separate disposable profiles. It checks JSON shape, exit status,
  output routing, full help text for the released families and exact wording
  for selected refusals and human output. The 22 additions cover numeric
  bounds, request UUIDs, and conflicting result and ranked-search flags.
- The [launch driver](launch-paths.md) used the same 1120 × 760 capture size
  for the release and preview. The release grouped FileManager1 calls by
  folder. The preview selected files on initial and forwarded launch,
  retained the Engine after the last window closed, and reopened it under
  the same token after an Automation copied fixture bytes. The SIGTERM and
  private GNOME logout runs each saved the selection, settled a held Worker
  and withdrew the CLI session. The GNOME fixture acknowledged a query,
  cancelled it, then confirmed the committed logout after Engine cleanup.
  Both runs observed the real logind sleep block appear and clear.
- The [terminal driver](terminal-window.py) used the actual File menu.
  It verified the working folder, literal arguments, restored desktop
  environment and released spawn-failure sentence.
- The [AppImage driver](appimage-activation.py) verified real FUSE mounts
  on private X11 and D-Bus. After Quit and unmount, the XDG frontend used
  the preview chooser and returned the selected file URI. The private
  FileManager1 service opened a fresh preview desktop. Both mounts
  disappeared afterward. A path with a space exercised D-Bus Exec quoting.
  The driver retries initial AT-SPI registration failures in a fresh session.
- The package verifier extracted a [Fedora RPM](../packages/linux-cli3-rpm.json)
  and [type 2 AppImage](../packages/linux-cli3-appimage.json) from the same
  17-file bundle. The bundle used rebuilt preview application executables,
  cached document, index and Wayland helpers, and the pinned release model.
  The RPM checks included dependency declarations, recommendations, script
  metadata, identities and all icon sizes. Fedora lacked the DEB tools
  `dpkg-deb` and `dpkg-shlibdeps`.

## Register handoff

All numbers in the table have the `BE-PLAT-` prefix.

| State | IDs | Commits and evidence or remaining work |
| --- | --- | --- |
| Closed | 090, 089 | `afa379de`, `ec17265b`. Platform coverage validates the stable launcher. Both cold activations and mount cleanup passed using a packaged type 2 AppImage. |
| Closed | 073 | `be73f853`. The host refuses expired and future-dated frames. The ledger checks a monotonic deadline before recording admission. A queue expiry leaves a rejected receipt and permits a fresh use of the unaccepted UUID. Host tests verify refusal, retry and replay. Older preview clients without the timestamp use server receipt time. |
| Closed | 134 | `54ed4ac8`. The host process test drops and reacquires a desktop lease with a held Worker, then verifies idle retirement and a fresh session with the settled turn intact. The window journey also checks reattachment to a deliberately retained Engine. |
| Closed | 140 | `f9fa81bf`. The host compares fixed-length session tokens through the digest crate's constant-time output type. The CLI process test rejects mismatches at the first, middle and last positions. |
| Closed | 159 | `4267b586`. The Unix listener queues commands while 32 handlers are occupied. The socket test releases one handler and reads the queued request's response. |
| Closed | 165 | `0ae0d1af`. A secondary launch waits for a slot in the primary's queue. The socket test holds that queue full beyond the former three-second acknowledgment deadline, then receives the launch. The startup retry has a 30-second bound while the primary socket is absent. |
| Partial | 080 | `e6221a86`. The live window passed a private GNOME logout and SIGTERM. Physical logout, system shutdown, other session managers and hardware sleep/wake still need qualification. |
| Partial | 099, 135, 189 | `59f2c00f` and the package receipts. The DEB definition includes libsecret and recommends GNOME Keyring. Its command is `amplefile-native` under the side-by-side decision. Building and extracting a DEB requires a Debian build environment with the two packaging tools. [DEB definition](../../../crates/amplefile-host/examples/local_linux_package.rs#L15) |
| Partial | 146, 153 | `cb723cb8`. The 80 paired cases passed. The merge review added fractional job waits. Exact errors and bounds for the remaining option combinations still need coverage. [CLI job flags](../../../crates/amplefile-cli/src/engine_operations.rs#L61) |
| Blocked for this pass | 097, 098 | The local bundle records file digests. The source archive, source-bound artifact record and per-binary Rust and native dependency notices need a complete build workflow. [Bundle assembly](../../../crates/amplefile-host/examples/local_candidate.rs#L29) |
| Blocked for this pass | 101 | The installed restart confirmation and active-work inventory still need implementation and a window journey. [Settings update surface](../../../crates/amplefile-desktop/src/settings_shell.rs#L392) |
| Blocked for this pass | 136, 180, 181 | The private Linux secure-storage cases, portable keyring identity and recovery for unreadable imported keys still need work in the Engine. [Keyring](../../../crates/amplefile-engine/src/image_keyring.rs) · [Key import](../../../crates/amplefile-engine/src/image_key_migration.rs#L72) |
| Blocked for this pass | 173, 174 | Preview File Reveal uses a private name under the side-by-side decision. The system-owner display decision and desktop-tool MIME writes with rollback and fallback remain open. [Integration settings](../../../crates/amplefile-platform/src/linux_file_manager/config.rs#L267) |
| Blocked for this pass | 192 | The preview identity remains distributed across crate and package definitions. [Platform identity](../../../crates/amplefile-platform/src/linux_file_manager/mod.rs#L17) · [Shared product identity](../../../src/shared/product-identity.json) |
| Blocked for this pass | 218, 220 | The appearance-source and clipboard matrix still needs coverage. [Appearance sources](../../../crates/amplefile-platform/src/appearance_device.rs#L14) · [Clipboard implementation](../../../crates/amplefile-clipboard/src) |

`0664f412` extends already-closed terminal findings 176–178.
`4eeea620` updates the contributor entry points. The host changes beyond
lifecycle were confined to wire compatibility, session authentication
and the existing receipt admission path. The register remains with the coordinator.

## Follow-ups

- `f153132f` and `47944c42` already corrected explicit Automation paths
  containing a colon at declaration admission. Earlier preview grants
  retain their original authority digest under `2997a0af`.
- `3e6cc789` already moved the readiness deadline after the login-shell
  probe. Its slow-shell process test passed in the full Host suite.
- `6e80516e` already normalized receipt targets in the host and refused
  nil and non-RFC request UUIDs. The Host test and paired UUID cases passed.
- `7e94e6a7` already documented the file-backed instructions and command
  flags. `cb723cb8` documents the existing preview ordering for Terminal
  Automation receipts, which selects the newest 50 rows.
- The private X11 accessibility registry occasionally missed the initial
  file-window tree while the window was mapped. The AppImage test
  recovered in a fresh private session. The accessibility implementation
  was outside this lane. [Adapter activation](../../../crates/amplefile-desktop/src/accessibility.rs#L27)
- The RPM builder reported that the spec has no changelog date for
  `SOURCE_DATE_EPOCH`. Both package extractions also produced a
  desktop-file validation hint about the FileManager category.
  [RPM spec](../../../packaging/native/amplefile-native-local.spec) · [Desktop entry](../../../packaging/native/com.amplefile.desktop.rust-development.desktop)

## Final checks

All commands below passed. Formatting was retained for files touched in
this lane. The CLI, Host, Platform and Desktop suites ran 24, 67, 23 and
76 passing tests respectively. The CLI suite's ignored subprocess entry
point ran inside its integration tests. The benchmark manifests compiled
their drivers and comparator; the paired processes and window journeys
above exercised them. Clippy passed with warnings denied on the three
changed backend crates.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test -p amplefile-cli -p amplefile-host -p amplefile-platform --locked --offline -j 3
cargo test -p amplefile-desktop --locked --offline -j 3
cargo clippy -p amplefile-cli -p amplefile-host -p amplefile-platform --all-targets --locked --offline -j 3 -- -D warnings
cargo test --manifest-path benchmarks/native/window/Cargo.toml --target-dir target --locked --offline -j 3
cargo test --manifest-path benchmarks/native/Cargo.toml --target-dir target --locked --offline -j 3
cargo build --workspace --locked --offline -j 3
```

## Merge review

The rebuild branch was already an ancestor when the review started.
`5842901e` merges its later `d29ca9a1` tip into this lane.

| Finding | Review fix | Regression coverage |
| --- | --- | --- |
| 159, 055 | `05fd4adf` reserves four window handlers and a separate frame budget. General clients receive a busy error when the kernel backlog is full. A frame has fifteen seconds from accept to arrive in full. | Socket tests fill the backlog and all 32 general handlers, then check reserved window access and CLI token refusal on that socket. A slow request test delivers a split header and body. |
| 165 | `14f7cff7` caps startup, queueing and launch acknowledgment at 30 seconds. | The instance tests hold the primary queue full, then check successful forwarding when space opens and the timeout message when it stays full. |
| 080 | `48f21b53` sends Shutdown directly and shares a three-second budget across delivery, reply and Engine retirement. Normal Quit unregisters from GNOME. | A real Unix listener receives Shutdown and withholds its reply. The private GNOME window driver checks ordinary unregistration and committed logout. |
| 140 | `fd9fbb4f` uses the same fixed-width constant-time comparison for the Engine and harness sessions. | The CLI token refusal test and host harness tool checks exercise both authorities. |
| 153 | `796a8398` accepts fractional job output waits up to the released ten-minute ceiling. | The CLI process fixture waits a quarter second on a running job and checks the exact refusal for a negative fractional wait. |

The accepted Terminal Automation receipt difference remains documented.
The native command prints the newest 50 rows in append order.

The rebuilt preview matched all 80 paired cases against the recorded
installed 0.4.1 baseline. The installed reference CLI's digest still matched
the recorded release. The isolated X11 window delivered a forwarded launch,
explicitly unregistered on normal Quit, and settled a held Worker on GNOME
logout.
[Review comparison](../contracts/cli3-review-flags.json) · [Window journey](launch-paths.md)

All review checks passed on the merged tree. The full Engine suite included
the custom `harness_protocols` executable. Formatting changes outside the lane
were excluded.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test -p amplefile-cli -p amplefile-host -p amplefile-platform --locked --offline -j 3
cargo test -p amplefile-desktop --locked --offline -j 3
cargo build --workspace --locked --offline -j 3
cargo test -p amplefile-engine --locked --offline -j 3
cargo clippy -p amplefile-cli -p amplefile-host -p amplefile-engine -p amplefile-platform -p amplefile-core -p amplefile-computer -p amplefile-clipboard --all-targets --locked --offline -j 3 -- -D warnings
```
