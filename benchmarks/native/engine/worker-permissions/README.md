# Worker permissions on Linux

The baseline is the `linux-0.4.1` tag and its packaged Engine. The release requests full access for Worker turns. Its Codex adapter translates this into a granular approval policy with MCP elicitation enabled, the person as reviewer and `dangerFullAccess` on each `turn/start`. The installed Codex CLI requires an experimental-capable handshake for that policy.

Claude Code starts each Worker turn in the highest permitted mode, in order of bypass, Auto and Default. The Engine selects the mode before submitting the prompt. The CLI checks managed and project policy. The Engine also reads the two permission restrictions from the Claude home and cached remote settings. Chat questions still go through the live callback.

One consent behavior differs from the packaged release. Under full access its Codex adapter automatically accepts a supported external MCP confirmation when it has no matching AmpleFile approval request. AmpleFile's contributor contract assigns Extension confirmations to the person. The native Engine presents one-time consent for the person to answer and cancels unsupported forms and URL requests.

## Protocol regression

Run the following in the Rust workspace. The fixture runs through Engine Worker submission with isolated settings. It checks new and resumed policies, permits a person to answer Codex's one-time form, and verifies the cancellation of an unsupported URL flow.

```sh
cargo test --locked -p amplefile-engine --test harness_protocols -- runtime-permissions
```

The full harness protocol suite also exercises app-owned child turns, vendor child questions and replies, streamed tool activity, stop and compaction.

## Packaged Engine and installed vendor CLIs

Run with Python 3.11 or newer, bubblewrap and the two installed provider executables. Supply a new destination directory. The example uses an empty temporary parent.

```sh
python3 -B benchmarks/native/engine/worker-permissions/run.py \
  "$bundle/amplefile-engine" "$(mktemp -d)/worker-permissions" \
  --codex "$codex_binary" --claude "$claude_binary"
```

The runner starts the packaged Engine with private state, registers disposable folders, and sends ordinary Worker turns over its authenticated local socket. Both vendor processes run unchanged. A forwarding process records the Codex turn parameters and Claude's effective mode and resume flag. A local model fixture streams a tool request or text, so the run needs no provider subscription or credentials.

The first unrestricted Codex and Claude Workers each use a real built-in tool to write known bytes to a disposable sibling of their Connected Folder. Each resumes the same Chat for a second reply. Separate Claude turns exercise project, user and cached remote restrictions, including comments and a trailing comma in the remote settings. The managed-policy turn runs Claude in a private mount namespace containing a test `/etc/claude-code/managed-settings.json`. The turn requests a write, Claude applies the managed restriction, and the target stays absent. The journey verifies a completed reply and the absence of an AmpleFile permission interaction. Each run records the Engine and CLI digests, CLI versions, permission decisions, returned text and file checks in `checks.json` under its destination.
