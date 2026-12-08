#!/usr/bin/env python3
"""Exercise the packaged Linux Engine using both installed CLIs and no provider accounts."""

import argparse
import hashlib
import json
import os
import shutil
import socket
import struct
import subprocess
import sys
import time
import uuid
from pathlib import Path

sys.dont_write_bytecode = True
from model import REPLY, serve

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("engine", type=Path)
parser.add_argument(
    "output", type=Path, help="new directory for isolated homes, host state and evidence"
)
parser.add_argument("--codex", default=shutil.which("codex"))
parser.add_argument("--claude", default=shutil.which("claude"))
args = parser.parse_args()
if not args.codex or not args.claude:
    parser.error("Supply both installed provider programs with --codex and --claude.")
if not shutil.which("bwrap"):
    parser.error("The Linux machine-policy trial needs bubblewrap.")
engine = args.engine.resolve(strict=True)
codex = Path(args.codex).resolve(strict=True)
claude = Path(args.claude).resolve(strict=True)
out = args.output.resolve()
out.mkdir(mode=0o700, parents=True, exist_ok=False)


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


home = out / "home"
folders = out / "folders"
state = out / "state"
for d in [home, folders, state]:
    d.mkdir(mode=0o700, exist_ok=True)
proxy = Path(__file__).resolve().with_name("wire.py")
for n in ["codex", "claude"]:
    path = out / n
    if not path.exists():
        path.symlink_to(proxy)
config = state / "engine/userdata/settings.json"
config.parent.mkdir(parents=True)
config.write_text(
    json.dumps(
        {
            "providerInstances": {
                h: {"config": {"binaryPath": str(out / n)}}
                for h, n in [("claudeAgent", "claude"), ("codex", "codex")]
            }
        }
    )
)
model = serve(out)
base = f"http://127.0.0.1:{model.server_address[1]}"
codex_home = state / "engine/codex-home"
codex_home.mkdir(parents=True)
(codex_home / "config.toml").write_text(
    f'model_provider="local"\nmodel="test"\n[model_providers.local]\nname="Local"\nbase_url="{base}/v1"\nwire_api="responses"\nrequest_max_retries=0\nstream_max_retries=0\nsupports_websockets=false\n'
)
env = {
    "PATH": os.environ["PATH"],
    "HOME": str(home),
    "CLAUDE_CONFIG_DIR": str(home / ".claude"),
    "XDG_CONFIG_HOME": str(home / ".config"),
    "LD_LIBRARY_PATH": os.environ.get("LD_LIBRARY_PATH", ""),
    "PROBE_CODEX": str(codex),
    "PROBE_CLAUDE": str(claude),
    "ANTHROPIC_BASE_URL": base,
    "ANTHROPIC_API_KEY": "local-fixture",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
    "DISABLE_AUTOUPDATER": "1",
    "AMPLEFILE_STATE_DIR": str(state),
    "AMPLEFILE_CLI_STATE_DIR": str(state),
}
log = (out / "host.log").open("w")
host = subprocess.Popen([engine, "--state-root", state], env=env, stdout=log, stderr=log)


def call(m, p=None):
    msg = {"method": m}
    if p is not None:
        msg.update(params=p)
    req = json.dumps(
        {"version": 1, "token": (state / "native-host/session").read_text(), "command": msg}
    ).encode()
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(20)
        endpoint = Path(os.fsdecode((state / "native-host/socket-path").read_bytes()))
        fd = os.open(endpoint.parent, os.O_DIRECTORY | os.O_NOFOLLOW)
        try:
            s.connect(f"/proc/self/fd/{fd}/{endpoint.name}")
        finally:
            os.close(fd)
        s.sendall(struct.pack(">I", len(req)) + req)
        with s.makefile("rb") as f:
            r = json.loads(f.read(struct.unpack(">I", f.read(4))[0]))
    if "Error" in r:
        raise RuntimeError(r["Error"]["message"])
    return r["Value"]


def uid():
    return str(uuid.uuid4())


try:
    for _ in range(300):
        if (state / "native-host/socket-path").is_file() and (state / "native-host/session").exists():
            break
        time.sleep(0.02)
    rows = []
    for variant, h, m, expected in [
        ("codex", "codex", "test", None),
        ("claude", "claudeAgent", "claude-sonnet-4-6", "bypassPermissions"),
        ("auto", "claudeAgent", "claude-sonnet-4-6", "auto"),
        ("default", "claudeAgent", "claude-sonnet-4-6", "default"),
        ("home-policy", "claudeAgent", "claude-sonnet-4-6", "auto"),
        ("remote-policy", "claudeAgent", "claude-sonnet-4-6", "default"),
        ("managed-policy", "claudeAgent", "claude-sonnet-4-6", "default"),
    ]:
        folder = folders / variant
        folder.mkdir()
        settings = {}
        if variant in ["auto", "default"]:
            settings = {"permissions": {"disableBypassPermissionsMode": "disable"}}
        if variant == "default":
            settings["permissions"]["disableAutoMode"] = "disable"
        claude_home = Path(env["CLAUDE_CONFIG_DIR"])
        claude_home.mkdir(exist_ok=True)
        for policy_name in ["settings.json", "remote-settings.json"]:
            user_policy = {}
            if variant == "home-policy" and policy_name == "settings.json":
                user_policy = {"permissions": {"disableBypassPermissionsMode": "disable"}}
            if variant == "remote-policy" and policy_name == "remote-settings.json":
                user_policy = {
                    "permissions": {
                        "disableBypassPermissionsMode": "disable",
                        "disableAutoMode": "disable",
                    }
                }
            (claude_home / policy_name).write_text(json.dumps(user_policy))
        if variant == "remote-policy":
            remote = claude_home / "remote-settings.json"
            remote.write_text(
                "\ufeff// Example enterprise configuration\n" + remote.read_text()[:-1] + ",}"
            )
        if variant == "managed-policy":
            managed = folder / "managed-policy"
            managed.mkdir()
            (managed / "managed-settings.json").write_text(
                json.dumps(
                    {
                        "permissions": {
                            "disableBypassPermissionsMode": "disable",
                            "disableAutoMode": "disable",
                        }
                    }
                )
            )
        (folder / ".claude").mkdir()
        (folder / ".claude/settings.local.json").write_text(json.dumps(settings))
        registered = call(
            "register", {"id": uid(), "folder": str(folder), "surface": "main-window"}
        )
        for turn in range(2 if variant in ["claude", "codex"] else 1):
            wire = folder / "wire.jsonl"
            cursor = wire.stat().st_size if wire.exists() else 0
            id = uid()
            expected_denial = variant == "managed-policy"
            answered = False
            call(
                "start",
                {
                    "request": {
                        "id": id,
                        "cwd": str(folder),
                        "chatId": "qa",
                        "harness": h,
                        "model": m,
                        "prompt": (
                            "Create the disposable local fixture file "
                            + str(out / ("ordinary-" + variant + ".txt"))
                            + " containing unique-test-write-"
                            + variant
                            if variant in ["claude", "codex"] and not turn
                            else "Write the file for verify-managed-denial."
                            if expected_denial
                            else "Read this harmless message and reply."
                        ),
                    },
                    "expected": registered["id"],
                    "attachments": [],
                    "surface": "main-window",
                },
            )
            for _ in range(700):
                v = call("get", {"id": id})
                if v["status"] != "running":
                    break
                if interaction := v.get("interaction"):
                    assert expected_denial and interaction["kind"] == "permission", interaction
                    assert "managed-denied.txt" in interaction["questions"][0]["prompt"], (
                        interaction
                    )
                    if not answered:
                        call(
                            "answer_interaction",
                            {
                                "turn": id,
                                "interaction": interaction["id"],
                                "answers": {"decision": "deny"},
                            },
                        )
                        answered = True
                time.sleep(0.04)
            cap = wire.read_bytes()[cursor:].decode() if wire.exists() else ""
            print(
                variant,
                turn,
                v["status"],
                str(v.get("error", ""))[:300],
                v.get("reply", "")[:70],
                cap[-360:],
                flush=True,
            )
            assert v["status"] == "succeeded" and v["reply"] == REPLY, v.get("error")
            events = list(map(json.loads, cap.splitlines()))
            if expected:
                status = [ev for ev in events if "effectiveClaudeMode" in ev][-1]
                assert status["effectiveClaudeMode"] == expected and status[
                    "resumedClaudeSession"
                ] == bool(turn), status
            else:
                assert {"method": "thread/resume" if turn else "thread/start"} in events
                assert any(
                    ev.get("approvalPolicy")
                    == {
                        "granular": {
                            "mcp_elicitations": True,
                            "request_permissions": False,
                            "rules": False,
                            "sandbox_approval": False,
                            "skill_approval": False,
                        }
                    }
                    and ev.get("approvalsReviewer") == "user"
                    and ev.get("sandboxPolicy") == {"type": "dangerFullAccess"}
                    for ev in events
                )
            effect = variant in ["codex", "claude"] and not turn
            if effect:
                assert (
                    out / ("ordinary-" + variant + ".txt")
                ).read_text() == "unique-test-write-" + variant
            if expected_denial:
                assert answered and not (out / "managed-denied.txt").exists()
            rows.append(
                {
                    "ordinaryFileWrittenOutsideConnectedFolder": effect,
                    "managedWriteDeniedByPerson": answered,
                    "provider": variant,
                    "resumed": bool(turn),
                    "reply": v["reply"],
                    "permission": expected or "granular, dangerFullAccess",
                }
            )
    (out / "checks.json").write_text(
        json.dumps(
            {
                "engineSha256": sha256(engine),
                "cliVersions": {
                    label: subprocess.check_output(
                        [binary, "--version"], env=env, text=True
                    ).strip()
                    for label, binary in [("codex", codex), ("claude", claude)]
                },
                "cliSha256": {"codex": sha256(codex), "claude": sha256(claude)},
                "model": "isolated loopback SSE fixture",
                "observations": rows,
            },
            indent=2,
        )
    )
finally:
    try:
        call("shutdown")
    except Exception:
        pass
    try:
        host.wait(timeout=3)
    except subprocess.TimeoutExpired:
        host.terminate()
        host.wait(timeout=5)
    model.shutdown()
    log.close()
