#!/usr/bin/python3
"""Forward the vendor protocol unchanged and record permission fields only."""

import json
import os
import subprocess
import sys
import threading
from pathlib import Path

name = Path(sys.argv[0]).name
cwd = Path.cwd()
cmd = os.environ["PROBE_CLAUDE"] if name == "claude" else os.environ["PROBE_CODEX"]
args = [cmd, *sys.argv[1:]]
managed = cwd / "managed-policy"
if name == "claude" and managed.is_dir():
    scope = ["bwrap", "--bind", "/", "/", "--tmpfs", "/etc"]
    for entry in [
        "passwd",
        "group",
        "hosts",
        "nsswitch.conf",
        "resolv.conf",
        "pki",
        "ssl",
        "localtime",
        "os-release",
    ]:
        path = "/etc/" + entry
        if Path(path).exists():
            scope += ["--ro-bind", path, path]
    args = [*scope, "--ro-bind", str(managed), "/etc/claude-code", *args]
process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=sys.stderr)


def proxy_in():
    for line in sys.stdin.buffer:
        try:
            msg = json.loads(line)
            method = msg.get("method")
            if method == "turn/start":
                p = msg["params"]
                save(
                    {
                        "method": method,
                        "approvalPolicy": p.get("approvalPolicy"),
                        "sandboxPolicy": p.get("sandboxPolicy"),
                        "approvalsReviewer": p.get("approvalsReviewer"),
                    }
                )
            elif msg.get("request", {}).get("subtype") == "set_permission_mode":
                save({"modeRequested": msg["request"]["mode"]})
            elif method in ("thread/start", "thread/resume"):
                save({"method": method})
        except (ValueError, AttributeError):
            pass
        try:
            process.stdin.write(line)
            process.stdin.flush()
        except BrokenPipeError:
            break
    try:
        process.stdin.close()
    except BrokenPipeError:
        pass


def save(obj):
    with (cwd / "wire.jsonl").open("a") as f:
        f.write(json.dumps(obj) + "\n")


threading.Thread(target=proxy_in, daemon=True).start()
for line in process.stdout:
    try:
        msg = json.loads(line)
        if msg.get("type") == "system" and msg.get("subtype") == "init":
            save(
                {
                    "effectiveClaudeMode": msg["permissionMode"],
                    "resumedClaudeSession": "--resume" in sys.argv,
                }
            )
    except (KeyError, ValueError):
        pass
    sys.stdout.buffer.write(line)
    sys.stdout.buffer.flush()
sys.exit(process.wait())
