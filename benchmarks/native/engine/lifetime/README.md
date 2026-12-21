# Desktop crash and Engine lifetime

The interactive desktop owns a shared lock in its private host directory for the life of the process. Closing the last file window leaves that ownership in place. The kernel releases the lock when the process dies. A detached Engine stops admitting scheduled ticks, lets accepted work settle, and retires under exclusive ownership. A replacement desktop that opens during a turn or job can reattach. A desktop that arrives while the Engine is tearing down waits for the profile to become available. Explicit Quit still cancels running work. An Engine started independently with `--state-root` runs until Quit.

The Engine reserves work before starting a turn, job, Automation, or provider setup. A reservation lasts through History capture, writing the result, and admitting any follow-up. In-flight host requests and scheduler ticks hold the same reservation across admission. The host can close admission and retire only when the count reaches zero. If terminal storage is temporarily unavailable, the Chat stays busy and the Engine retries the unfinished writes with bounded backoff. It retires after the result and request are durable, even if nobody reopens AmpleFile. Waiting for an answer recorded in the request ledger survives process restart. A live conversation with a provider that is still waiting for UI input retains its running turn.

## Run the process regression

Build the Rust window-smoke example, then point it at the exact Engine executable to qualify. Use an empty evidence directory. The test runs private subprocesses and a scripted Claude Code peer on Linux or macOS without a display or account.

```sh
cargo build --locked -p amplefile-desktop --example window-smoke
evidence=$(mktemp -d)
target/debug/examples/window-smoke --engine-lifetime "$bundle/amplefile-engine" "$evidence"
```

The two test desktop processes acquire the same lifetime lock as the GPUI app. After both are killed, a Worker finishes while its background job keeps running. A scheduled Automation becomes due while the Engine is detached and stays unclaimed through the next scheduler tick. A replacement desktop reattaches to the existing session, the missed occurrence runs, and this desktop then dies. When the job finishes, its output and History are recorded, a single continuation delivers the result, and the Engine exits. The next launch checks both successful turns and the job delivery. The same test removes the last desktop during an accepted Automation, checks its outcome after restart, and exercises five desktop launches racing an idle retirement. An additional crash case blocks the running-marker removal and the request-ledger append, restores each, and checks that the Engine exits without a desktop. The next launch verifies the original successful result, exactly one assistant message and one terminal journal row, and a Done request. The test also checks session cleanup and the independent standalone lifetime. Explicitly quitting a standalone Engine during a Worker turn produces a Stopped result on its next launch.
