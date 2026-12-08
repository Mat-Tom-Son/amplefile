# Installed CLI compatibility

These checks invoke the installed Fedora 0.4.1 executable and the Rust executable as separate processes against running copies of their respective apps. The read fixture is an existing released Connected Folder with a Worker reply, request and History checkpoint. The write fixture creates two linked folders per run. It checks original and destination bytes throughout the journey, including a rejected request replay and a file delivered by a deterministic Automation.

| Workload | Inputs | Comparison |
| --- | --- | --- |
| Existing profile, accepted reads and refusals | [Released](released-reads.json) · [Native](native-reads.json) | [25 matched](reads.json) |
| Registration, Role, Worker instructions, file operations, receipts, Automation lifecycle, disconnection | [Released](released-effects.json) · [Native](native-effects.json) | [26 matched](effects.json) |
| Chat create, status, result, copy, rename, snooze, archive, resume, and lifecycle refusals | [Released](released-chats.json) · [Native](native-chats.json) | [15 matched](chats.json) |

Each case compares the reported command, JSON envelope, nested field paths and types, exit code, error code and stdout/stderr routing. Fixture assertions check selected values including the registered identities, exact file bytes, duplicate-request refusals and file counts in the Automation receipt. An earlier run with different nested fields fails the same grader. [Negative control](negative-control.json)

Build the Rust verifier and profile_journey binaries from the benchmark manifests. Use disposable profiles prepared as described in the [profile guide](../profile/README.md). Read commands take a completed release fixture. A fresh write profile needs a copy of its fixture marker and an ordinary folder named Linux test folder. On headless Fedora each invocation runs under its own Xvfb and session bus.

~~~sh
cargo build --locked --release --manifest-path benchmarks/native/Cargo.toml --bin compare_contracts
cargo build --locked --release --manifest-path benchmarks/native/window/Cargo.toml --bin profile_journey
profile_journey release-contract /opt/AmpleFile/amplefile-desktop /opt/AmpleFile/bin/amplefile "$profile" "$output/released.json"
profile_journey native-contract "$bundle/amplefile-desktop" "$bundle/amplefile" "$profile" "$output/native.json"
compare_contracts "$output/released.json" "$output/native.json" "$output/result.json"
~~~

Substitute release-mutate and native-mutate for the file and Automation journey. The Chat lifecycle workload uses release-chats and native-chats. Use fresh paths for each JSON output. The grader returns a failing exit status for any difference. The command inventory and these workloads cover different parts of the CLI contract. One available verb can still have untested flags and failure paths.

## Flags, defaults and refusals

The `release-cli-flags` and `native-cli-flags` journeys start from fresh
profiles. Each registers its own fixture folder, tests an explicit and a
default selection, probes rejected wait bounds and collaboration-file inputs,
then checks a successful mkdir, the durable receipt and a rejected replay.
They use the same JSON field-path, exit-status and stream grader. Exact
values such as the newly generated Connected Folder ids vary across runs.
The Cargo CLI fixture separately checks the bytes of the reported summary,
question and answer, and the text and receipt routing of representative
CLI responses.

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
