# Installed CLI compatibility

These checks invoke the installed Fedora 0.4.1 executable and the Rust executable as separate processes against running copies of their respective apps. The read fixture is an existing released Connected Folder with a Worker reply, request and History checkpoint. The write fixture creates two linked folders per run. It checks original and destination bytes throughout the journey, including a rejected request replay and a file delivered by a deterministic Automation.

| Workload | Inputs | Comparison |
| --- | --- | --- |
| Existing profile, accepted reads and refusals | [Released](released-reads.json) · [Native](native-reads.json) | [22 matched, 1 owner decision, 2 differences](reads.json) |
| Registration, Role, Worker instructions, file operations, receipts, Automation lifecycle, disconnection | [Released](released-effects.json) · [Native](native-effects.json) | [26 matched](effects.json) |
| Chat create, status, result, copy, rename, archive, resume, and removed Snooze refusal | [Released](released-chats.json) · [Native](native-chats.json) | [14 cases](chats.json) |

Each case compares the reported command, JSON envelope, nested field paths and types, exit code, error code and stdout/stderr routing. Fixture assertions check selected values including the registered identities, exact file bytes, duplicate-request refusals and file counts in the Automation receipt. An earlier run with different nested fields fails the same grader. [Negative control](negative-control.json)

Build the Rust verifier and profile_journey binaries from the benchmark manifests. Use disposable profiles prepared as described in the [profile guide](../profile/README.md). Read commands take a completed release fixture. A fresh write profile needs a copy of its fixture marker and an ordinary folder named Linux test folder. On headless Fedora each invocation runs under its own Xvfb and session bus.

~~~sh
cargo build --locked --release --manifest-path benchmarks/native/Cargo.toml --bin compare_contracts
cargo build --locked --release --manifest-path benchmarks/native/window/Cargo.toml --bin profile_journey
profile_journey release-contract /opt/AmpleFile/amplefile-desktop /opt/AmpleFile/bin/amplefile "$profile" "$output/released.json"
profile_journey native-contract "$bundle/amplefile-desktop" "$bundle/amplefile" "$profile" "$output/native.json"
compare_contracts "$output/released.json" "$output/native.json" "$output/result.json"
~~~

Substitute release-mutate and native-mutate for the file and Automation journey. The Chat lifecycle workload uses release-chats and native-chats. Use fresh paths for each JSON output. The grader returns a failing exit status for differences outside the owner-approved changes below. The command inventory and these workloads cover different parts of the CLI contract. One available verb can still have untested flags and failure paths.

## Flags, defaults and refusals

The `release-cli-flags` and `native-cli-flags` journeys start from fresh
profiles. Each registers its own fixture folder and uses a local Pi RPC
fixture to hold a Worker turn while it submits malformed report data.
The report must reach the JSON parser and leave a rejected usage receipt.
A bad summary file must fail before admission. The other cases test
selection, wait bounds, an empty job command file, mkdir and receipt replay.

The grader compares JSON field paths and types, exit status, output stream,
exact error messages, help topic, and full help text. A help case also runs
without `--json` and requires the same body on stdout. The fixture normalizes
the preview command name, generated folder and task identifiers, and the
replay receipt's time. It checks three non-JSON mutations against the
released Terminal output and looks up each printed receipt.

The 60 cases cover every released help family and selected usage and host refusals. The help pages and errors refer to `amplefile-native` in
the preview. The `provider set` case checks the unknown-command message on
stderr and exit 2 in Terminal and JSON. Both shipped shims route this
family through the same command selection as other unrecognized verbs.
[Released](released-flags.json) · [Native](native-flags.json) · [Comparison](flags.json)

The third CLI pass matched 80 cases against the installed release. The added
refusals cover nil and non-RFC request UUIDs, integer bounds for History,
Search, Chat and job output, and contradictory selection and ranked-search
flags. Each case compares the JSON shape, exit status and error message.
[Third-pass comparison](cli3-flags.json)

Build the existing `profile_journey` and `compare_contracts` tools. For each
side create a separate root under the current worktree's `target/` directory
with `home`, `config`, `data`, `cache`, `runtime` and `state` subdirectories.
Set `HOME` and the corresponding XDG directories, and
`AMPLEFILE_DESKTOP_STATE_DIR` to that root's `state`. Start each run inside
its own `dbus-run-session -- xvfb-run -a`. For software Vulkan, point
`VK_DRIVER_FILES` at the system's lavapipe driver manifest.

```sh
profile_journey release-cli-flags /opt/AmpleFile/amplefile-desktop /opt/AmpleFile/bin/amplefile "$release_profile" "$output/released.json"
profile_journey native-cli-flags "$bundle/amplefile-desktop" "$preview_cli" "$preview_profile" "$output/native.json"
compare_contracts "$output/released.json" "$output/native.json" "$output/result.json"
```

`preview_cli` is the full path to `amplefile-native`, or a disposable symlink
with that name to the development build's `amplefile`.


## Owner decisions of 2026-12-08

- The released CLI still snoozes a disposable Chat. The preview's same
  invocation exits 2 on stderr with the exact unknown-command message and
  no receipt. The release fixture resumes its Chat before both sides
  exercise Archive and Restore. This replaces the separate cross-build
  Snooze and Resume Snoozed success cases.
- The release evidence keeps the original `snoozedUntil` fields. The grader
  expects those paths to be absent from preview Chat summaries and prior
  lifecycle replies. It also expects the Snooze spelling and invocation
  to disappear from root and Chat help.
- Added Terminal and JSON refusal cases for `chat list` and `harness probe`.
  Both commands exit 2 on stderr before admission. The lifecycle cases
  continue to exercise the supported `chats list` command.
- The preview help adds `requests checklist` and `automations restore`.
  The grader derives the resulting root and family help from the released
  text using the specific approved edits and compares the full result.
- The file and Automation journey verifies the selected bytes and receipt
  contents on both sides. It checks oldest-first receipt order in 0.4.1 and
  newest-first in the preview. This difference predated the decisions lane.

The released-profile read run found two additive preview fields outside this
decision. `recently-deleted list` returns `data.damaged` and `requests show`
returns `data.request.actions` on the seeded request. The grader reports
both differences in [the read comparison](reads.json).

The reference [command inventory](../linux-rust-command-inventory.json) finds
85 of 86 paths. The single missing path is the intentionally removed
`chat snooze`.
