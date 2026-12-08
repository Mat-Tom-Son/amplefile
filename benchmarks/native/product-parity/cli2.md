# CLI and Linux integration second pass

The lane began with 46 open BE-PLAT entries. The Rust preview keeps the
**AmpleFile Rust Development** profile, `amplefile-native-local` package,
`com.amplefile.desktop.rust-development` app ID and
`/usr/bin/amplefile-native` command beside the Linux 0.4.1 installation.

## Qualification

- The [paired CLI fixture](../contracts/flags.json) matched 58 cases. It
  exercised all released help families, selected usage and host refusal text,
  argument forms, the JSON layout and exit status, and three human receipts
  with corresponding records in the act journal. The CLI process tests also
  covered a 21 MiB Chat result, host death after admission, scoping conflicts
  and the settlement and timeout paths for all three public waits.
- The [native launch journey](launch-paths.md) passed under private X11
  and D-Bus. It checked initial selection, forwarded launch paths, a scheduled
  Automation after the last window closed, reattachment to the same Engine,
  and SIGTERM during a held Worker turn. The selected file and stopped turn
  survived exit, and the Engine removed the CLI session. The real logind
  list showed the preview-owned sleep inhibitor appear and clear. The
  private logind test checks that the first turn acquires a preview-owned `sleep` block
  and zero running turns releases it.
- The [terminal window driver](terminal-window.py) invoked the real File menu
  and checked the selected working directory and literal quoted arguments.
  It also observed the released failure sentence for an executable with a
  missing interpreter. The platform suite checks a folder swap and a reserved
  metadata path.
- The [portal driver](appimage-activation.py) passed using a disposable
  launcher that created a different AppDir per invocation. With the main app
  closed, the system XDG frontend activated the backend and returned the
  selected fixture URI. Preview File Reveal also opened a fresh desktop by
  D-Bus activation. An actual rebuilt type 2 AppImage remains unverified
  after the memory-cap interruption.

The [fresh RPM receipt](../packages/linux-cli2-rpm.json) records a verified
17-file helper and model payload, the preview install footprint, full icon
sizes and package digest. Inspection also covered dependencies, scriptlets
and package identity. The verifier rejected the disposable launcher when it
was passed as a type 2 AppImage. Fedora lacked DEB packaging tools.

All final checks passed. The CLI, host, platform and desktop suites ran
22, 61, 22 and 65 tests respectively. The ignored CLI test entry point
runs in the integration tests' isolated host subprocess. This review
merged the upstream Engine and domain work and also ran the complete
computer, core and Engine suites, including the Engine's custom harness.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 2
cargo test -p amplefile-cli -p amplefile-platform -p amplefile-host -p amplefile-engine -p amplefile-core -p amplefile-computer --locked --offline -j 2
cargo test -p amplefile-desktop --locked --offline -j 2
cargo test --locked --offline -j 2 --manifest-path benchmarks/native/window/Cargo.toml
cargo test --locked --offline -j 2 --manifest-path benchmarks/native/Cargo.toml
```

Formatting changes from unrelated files were excluded. Builds and window
journeys ran separately after the memory-cap interruption.

## Register handoff

All IDs below have the `BE-PLAT-` prefix.

| State | IDs | Evidence or remaining work |
| --- | --- | --- |
| Closed | 021 | `1b71ed06` replaces pretty JSON on the human act path. The process suite checks sentences, effects and receipt lookup. Three human acts also matched the installed CLI. |
| Closed | 039, 060, 072, 155 | `8f766d9f`, `f521aaa3`. Process tests cover all verb families. Released help matches in Terminal and JSON. A selector is trimmed and an ambiguous name exits 5. |
| Closed | 061 | `ff07cd2d`. `provider set` exits 2 with the shipped 0.4.1 unknown-command message in the paired Terminal and JSON case. |
| Closed | 054, 055, 127 | `0ab8b226`, `377b5771`, `a91611de`. Killing the Engine after admission exits 6 and names the recoverable receipt. The host carries 128 MiB request and 256 MiB response frames, shares a 256 MiB ingress reservation across requests, and applies a configured read timeout to the whole frame. The existing wait journeys cover chat, Agent and Automation timeout and outcomes. |
| Closed | 083 | `75929775`. The private logind test verifies the preview-owned sleep block and its descriptor lifetime. |
| Closed | 139, 151, 152, 156 | `02676178`, `4a78969a`. The preview's socket selection and its four preview-only commands are documented. The commands are `requests checklist`, `harness probe`, `chat list`, and `automations restore`. |
| Closed | 176, 177, 178 | `ddb80818`. The real File menu and the platform suite verify the terminal command, arguments, folder policy and failure text. |
| Closed | 096, 190, 191, 194, 195 | `e59289c6`. The fresh Fedora RPM verified the required Mesa Vulkan driver and portal, recommended OCR, preview package metadata and full hicolor icons. OCR is optional in the package definitions. |
| Partial | 080, 134 | `e433fca6`, `30212b3e`. SIGTERM saved and stopped a busy preview. The stopped turn and its receipt survive restart and reject replay. A second SIGTERM terminates a stalled process. Reopening the retained Engine passed. The desktop subscribes to logind shutdown. A real logout or shutdown and complete Cargo coverage of desktop lease transitions remain open. The Engine's Automation path listens for sleep and wake. A hardware suspend/resume cycle is unverified. |
| Partial | 089, 090 | `7ff5d770`, `02676178`. The two cold activations passed with a stable launcher and disposable AppDirs. A packaged type 2 mount and its runtime cleanup still need qualification. |
| Partial | 099, 135, 189 | `e59289c6`. The DEB definition includes libsecret and recommends GNOME Keyring. It supplies `amplefile-native` as required by the side-by-side decision. The new verifier passed an RPM. A built DEB and a type 2 AppImage still need artifact verification. |
| Partial | 146, 153 | `8f766d9f`, `f521aaa3`. Selected parser errors now use matching messages. Full option-bound coverage and exact wording for all rejected argument combinations remain open. |
| Blocked for this pass | 073, 159 | The host needs pre-admission freshness and a saturation response that preserves the at-most-once contract. [Socket accept loop](../../../crates/amplefile-host/src/lib.rs#L1329) |
| Blocked for this pass | 097, 098 | A source-bound build record and archive, plus notices for the Rust and upstream native libraries shipped in each binary, still need a complete artifact workflow. [Bundle assembly](../../../crates/amplefile-host/examples/local_candidate.rs) |
| Blocked for this pass | 101, 173, 174 | Update restart needs the released confirmation and running-work inventory. Preview File Reveal uses a private name. Reporting the system owner and using the desktop's MIME change tools still need work. [Settings shell](../../../crates/amplefile-desktop/src/settings_shell.rs) · [Integration configuration](../../../crates/amplefile-platform/src/linux_file_manager/config.rs#L267) |
| Blocked for this pass | 136, 180, 181 | A private locked keyring test, a portable keyring identity, and recovery from unreadable imported credentials remain open. [Keyring](../../../crates/amplefile-engine/src/image_keyring.rs) · [Import](../../../crates/amplefile-engine/src/image_key_migration.rs#L72) |
| Blocked for this pass | 140, 165, 192 | The socket still compares the token with ordinary equality. The secondary desktop still has a three-second forwarding bound. Preview identity is still expressed in multiple crates and in packaging. [Host](../../../crates/amplefile-host/src/lib.rs#L863) · [Forwarding](../../../crates/amplefile-desktop/src/instance.rs#L150) · [Command Line identity](../../../crates/amplefile-host/src/command_line.rs) |
| Blocked for this pass | 218, 220 | Appearance-source and clipboard expansion need their own platform fixtures. [Appearance](../../../crates/amplefile-platform/src/appearance_device.rs) · [Clipboard](../../../crates/amplefile-clipboard/src) |
