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
