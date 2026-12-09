# Engine5 parity

The reference is `linux-0.4.1`. The release About panel was observed at 1280 × 800
under Xvfb with a private bus and disposable profile. Its waiting text is
“AmpleFile updates arrive with your system's software updates.” The preview
restart journey replaces the package in a private mount of the preview's
install prefix.

| Finding | Evidence and remaining scope |
| --- | --- |
| BE-ENG-006 | **Partial.** The opt-in Engine test uses the released Node 26.13.1 distribution and its actual npm to fetch both fixture packages from an HTTP loopback registry. It verifies the managed Pi and Copilot entry points and terminal sign-in launch with a PATH containing no system Node or npm. Pi release-package installation and a local model turn were qualified in Platform5. Fetching the live Pi package and its dependencies needs npm registry access. Selecting live Copilot also needs the ACP registry, followed by npm registry access. Authenticated end-to-end turns and real sign-in on a Node-free machine need vendor access. |
| BE-ENG-024 | **Partial.** The complete harness suite checks Claude Code and Antigravity stream completion and a Claude-protocol fixture whose shell outlives the provider. Linux pins an advertised PID to the exact provider's descendant before disconnect and waits for exit. A vendor that emits only an opaque task ID still needs its own completion event. The live vendors' PID reporting and detached output or exit status are unqualified. |
| BE-ENG-029 | **Closed.** The real Codex protocol checks the byte-for-byte preference guidance rendered from the release, with the preview CLI name. The Pi Engine/CLI journey appends “Use metric units.” after the existing instruction, acknowledges it, and sees it in a later Chat. The model in that journey is scripted. |
| BE-ENG-073 | **Closed.** The native helper starts from the running Engine's executable inode and negotiates protocol 4. In the Xvfb journey an action issued against an unresponsive server returned in 15.0 seconds, told the Worker to observe again, invalidated its old root, and allowed a fresh helper to observe the same GTK window. The Computer suite checks the UTF-16 typing allowance at both timeout bounds and caps long text at 60 seconds. |
| BE-ENG-078 | **Closed for the validated syntax.** The released schema and description are generated from the tag and checked in the Engine suite. The Worker MCP journey exercises invalid syntax, the fractional timeout, the lifetime ceiling, early matching and a service that survives the turn. Tests check the JavaScript character classes and UTF-16 matching, and scan an early line outside the returned tail and a line that arrives in parts. The preview refuses unsupported syntax and skips a retained line over 200 KiB. |
| BE-ENG-113 | **Closed for the qualified protocols.** The harness suite checks a native Codex image event and a Pi MCP call that supplies its image identity only in the result. The picture appears on the original step without a second activity. The real window displayed the verified Agent picture and refused the tampered example. The optional Worker Add to Folder and Show in Files journey stopped at its AT-SPI Chat locator. Installed Claude Code and ACP picture flows remain unqualified. [Agent picture](agent-picture.png) |
| BE-ENG-121 | **Partial.** The private GTK journey exercises action and diff prose, postconditions, native text and the exact condition reply with its successor state. The complete Computer suite verifies root metadata, earlier-action outcomes, the timeout warning and output continuation text. The Leftovers lane matched search paths, result prose, and observation notes to the tagged format for synthetic fixtures. Wayland portal and macOS action annotations remain unqualified. [Tool prose](../leftovers/README.md#tool-prose) |
| BE-PLAT-101 | **Closed.** The [window driver](installed-update-window.sh) installs a same-version replacement with a different digest and checks the [exact About copy](same-version-about.png). The real Engine holds a Worker turn in Reports and an Agent compaction while About names both in the confirmation. Cancel keeps the Engine session and the compaction running. The journey captures About and sidebar progress while the Engine is paused, then resumes it and checks the settled work and new session. The sidebar offers a lower version. The desktop logs a 30-second shutdown timeout and still opens the replacement preview. The Platform suite also checks newer replacements, reissued same-version packages, stability and rejection of the release's identity. |

## Reproduction

Use the lane's `LIBRARY_PATH`, a disposable home and profile, and one Cargo
invocation at a time. The complete suites use default test parallelism and a
disposable tmpfs `TMPDIR` after two runs hit host Btrfs sync stalls. The Host
fixture retries `ETXTBSY` during parallel executable launches. Candidate
binaries, logs, and window evidence stay under `target/`.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo clippy --locked --offline -j 2 --all-targets -p amplefile-engine -p amplefile-host -p amplefile-platform -p amplefile-computer -- -D warnings
env -u RUST_TEST_THREADS AMPLEFILE_TEST_TIMEOUT_SCALE=3 cargo test --locked --offline -j 2 --no-fail-fast -p amplefile-computer -p amplefile-engine -p amplefile-host -p amplefile-platform -p amplefile-desktop
cargo build --locked --offline -j 2 -p amplefile-desktop -p amplefile-host -p amplefile-cli -p amplefile-computer --bins --example private_display
node benchmarks/native/engine/generate-turn-context-contract.mjs /home/mat/Documents/Dev/amplefile --check
bash benchmarks/native/product-parity/engine5/installed-update-window.sh
TMPDIR="$PWD/target" AMPLEFILE_TEST_HUNG_X11=1 bash benchmarks/native/computer-control/private-display.sh "$PWD/target/debug/examples/private_display"
TMPDIR="$PWD/target" bash benchmarks/native/computer-control/private-display.sh "$PWD/target/debug/examples/private_display"
TMPDIR="$PWD/target" /usr/bin/python3 benchmarks/native/engine/engine4-tool-contract.py target/debug /absolute/path/to/a/new/disposable/folder
```

For the Node registry check, copy the compiled Engine library test executable
beside a `node-runtime` directory assembled from the release distribution, as
with the packaged Engine. Execute that copy with the disposable profile,
`AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1` and `PATH=/no-system-node-or-npm`:

```sh
/path/to/engine-tests --ignored --exact setup::node_runtime::tests::bundled_npm_installs_both_managed_packages_from_a_local_registry
```
