# Engine round 4 on Linux

The comparison used the `linux-0.4.1` tag and installed RPM. Both applications
opened AI Providers in disposable Xvfb and D-Bus sessions at 1280 × 800.
On the preview, an isolated original-installer fixture offered Claude Code
1.1.0. The window invoked that update and showed **Updating…** while the
fixture held the install open. It cleared the progress state after the
installer reported the new version. The captures are cropped to Settings.
[Released AI Providers](engine4-release-providers.png) · [Native Claude Code update](engine4-claude-updating.png)

The X11 Computer Control runs used real GTK and AT-SPI with a private bus and
an EWMH test window manager. The Wayland tests used a verified helper fixture
for the Chat lifecycle and the helper crate's own private-bus lock and sleep
tests. [X11 and Wayland fixture instructions](../computer-control/README.md)

## Disposition

IDs have the `BE-ENG-` prefix. The coordinator owns the register.

| IDs | Status | Commits and verification |
| --- | --- | --- |
| 006 | Partial | `adb01885`, `73894a04`. The inherited no-system-Node fixture verifies Pi and Copilot managed execution and sign-in commands. The release packages Node. The preview provisions the pinned runtime on first managed install. Real vendor package installs and signed-in turns on a machine without Node and npm remain unverified. |
| 007–011 | Blocked | The in-app Browser and its tools are the declared preview scope cut. |
| 024 | Partial | `32219cbb`. The Claude Code and Antigravity fixtures register a native wait, return the initial prompt result, keep the turn active, and settle when the provider delivers completion. The adapter still needs a durable completion event source for vendor tasks that outlive the provider process. |
| 029 | Partial | The Worker guide teaches a one-line append with the preview command. The scripted Worker proved the CLI write and readback, and the Copilot protocol fixture checked that modified preferences reach the next resumed prompt. Independent model behavior remains unverified. |
| 043 | Closed | `b2a3207c`. Setup fixture checked Waiting, Working and the original installer switching versions. The private Settings window also showed progress and observed the update finishing. |
| 061 | Closed | `7acd63d0`. The GTK runs checked the exploration note on repeated looks and the action successor. Root transition annotations remain less detailed than the release. |
| 067 | Closed | `064a64c0`. A real X11 GTK entry received text inside its previous value at the caret placed by the click. Return after a coordinate click invoked the entry's handler. |
| 070 | Closed | `e04b7ed6`, `82accfe1`. A live scoped expansion returned 133 nodes and read a newly revealed field. The state test checks that neighbors keep their refs and an earlier snapshot keeps its own records. |
| 073 | Partial | `f7af4dd8`. A timed-out asynchronous action reports uncertain delivery, preserves earlier actions and requires a fresh observation. Synchronous X11 operations still need bounded process isolation and requalification against an unresponsive X server. |
| 076 | Closed | `396a21b3`. Protocol fixtures checked full-access, Auto and Default against the mode actually selected for the running turn. The inherited ACP full-access path was exercised on first and resumed turns. |
| 078 | Partial | `328ddcf7`, `e2a307bf`. The native tool validates `until` before launching, matches output per line, and returns prose with the job's state and next output offset. Services leave request settlement alone and have no exit wake. Whole-second arguments, the retained output window and Rust regex syntax still differ from the release. |
| 096 | Closed | `3c049de5` from an earlier pass. The current suite passed the release ranking, ordering, result cap and proxy schema budget checks. |
| 099 | Closed | `f21210eb`. Copilot's resumed ACP prompt omitted the standing block until a change required it. Claude Code, Codex, Pi and compatible Antigravity builds retain their native system-prompt transport. |
| 113 | Partial | `263e7c18`. The Pi protocol fixture associated the harness event and stored picture with one step. Codex native picture events use `generate_image`. Picture step rendering from live Claude Code and ACP vendor events remains unverified. |
| 116 | Closed | `8a1ba979`. The slow helper fixture checked the released refusal for a stale shared-screen ref. The preview also explains when another Chat holds the share or its input is busy. |
| 118 | Closed | `9654e061`. The application action checks cover ambiguous and incomplete click targets, integer click counts, coordinate pairs, scroll limits and zero deltas. The preview's bounded-input differences are documented in native development. |
| 120 | Closed | `facbcaf2`. GTK inspection returned its path, native actions and `setValue` capability. Capability search matched the same field by `textInput`. |
| 121 | Partial | `96cae1c1` and the inspection and expansion changes return prose alongside structured fields. Root lists, `read_text` and full action result formatting still differ. |
| 126 | Closed | `47e28d9c`. A removal reservation in an unrelated Chat left the settled Chat's grant active. The grant was invalidated before its own transcript was moved. Archive, folder removal and AmpleFile Agent deletion use the same scope check. |

The only code outside Engine and Computer Control is the Host wiring for
archive and folder removal. Chat and Agent deletion reuse their existing
Engine reservation paths. The scoped-lookup test that carried every old native
record forward was revised to check that the new snapshot expires a removed
descendant while preserving neighboring refs and the old snapshot.

Earlier round follow-ups remain covered by the full suites. The image-key tests
use the private wallet bus and check that a slow wallet read leaves Settings
status available. The slow sharing-helper fixture checks that settlement and
Stop release the Engine lock before helper I/O. The Wayland helper suite is
documented alongside the workspace suite. The context fixture compares the
released text on the real harness wire. The background-job fixture waits for a
recorded continuation and gives it a separate settlement window. Engine
startup sets its readiness deadline after spawn. Automation admission
skips catalog discovery for unpinned declarations and resolves the choice when
the Chat step executes.

## Verification

Run with a disposable home and profile. Keep the lane's `LIBRARY_PATH` for the
workspace check and crate suites.

```sh
cargo fmt --all
cargo check --workspace --all-targets --locked --offline -j 3
cargo test -p amplefile-engine -p amplefile-computer -p amplefile-host --locked --offline -j 3
cargo test --manifest-path native/linux-wayland/Cargo.toml --target-dir target --locked --offline -j 3
cargo build -p amplefile-host -p amplefile-cli --bins --locked --offline -j 3
python3 benchmarks/native/engine/engine4-tool-contract.py target/debug target/engine4-tool-proof
```

The workspace check, complete Computer, Engine and Host suites, and standalone
Wayland suite passed. The scripted Pi run used real Engine IPC, the native CLI
and the Worker MCP shim. It preserved the existing Worker instruction before
appending the metric preference. It also checked the invalid-pattern refusal
before spawn, early anchored matching, nonzero exit reporting, and the request
settling with its service still active.
