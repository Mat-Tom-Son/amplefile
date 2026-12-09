#!/usr/bin/python3
"""Exercise the real Engine, CLI and Worker MCP server with a scripted Pi peer."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import uuid


def invoke(command, *, stdin=None, env=None, cwd=None, timeout=25):
    result = subprocess.run(command, input=stdin, text=True, capture_output=True,
                            env=env, cwd=cwd, timeout=timeout)
    if result.returncode:
        raise RuntimeError(f"{command}: {result.stdout} {result.stderr}")
    return json.loads(result.stdout)


def tool_call(prefix, sequence, **arguments):
    call = {
        "jsonrpc": "2.0", "id": sequence, "method": "tools/call",
        "params": {"name": "job_start", "arguments": {
            "amplefileCall": f"{prefix}{sequence:06}", **arguments,
        }},
    }
    return invoke([os.environ["AMPLEFILE_TOOL_SERVER"], "--harness-tools"],
                  stdin=json.dumps(call) + "\n")["result"]


def check_jobs(prompt):
    prefix = re.search(r'Start amplefileCall at "([^"]+)"', prompt)[1][:-6]
    rejected = tool_call(prefix, 1, command="touch must-not-start.txt", until="(")
    assert rejected["isError"], rejected
    assert "until is not a usable pattern" in rejected["content"][0]["text"]
    assert not Path("must-not-start.txt").exists()

    started_at = time.monotonic()
    service = tool_call(
        prefix, 2, command="sleep .3; printf 'heading\\nready\\n'; sleep 8",
        name="Contract fixture", service=True, wait=3, until="^ready$",
    )
    elapsed = time.monotonic() - started_at
    assert not service["isError"] and service["structuredContent"]["state"] == "running", service
    text = service["content"][0]["text"]
    assert "Matched line 2: ready" in text and "\n\nheading\nready" in text, text
    assert "This service keeps running independently of request completion." in text
    assert 0.2 < elapsed < 2.75, elapsed
    failure = tool_call(prefix, 3, command="printf 'failure\\n'; exit 7", wait=3)
    assert failure["isError"], failure
    assert "exited with code 7" in failure["content"][0]["text"]
    assert "Next offset: 2." in failure["content"][0]["text"]
    timeout = tool_call(prefix, 4, command="sleep 8", wait=1.5, timeout=0.25)
    assert timeout["isError"] and timeout["structuredContent"]["state"] == "timed_out", timeout
    assert "stopped by its timeout" in timeout["content"][0]["text"]
    invalid = tool_call(prefix, 5, command="touch must-not-start.txt", timeout=0)
    assert invalid["isError"] and not Path("must-not-start.txt").exists(), invalid
    too_long = tool_call(prefix, 6, command="touch must-not-start.txt", timeout=2147483.648)
    assert too_long["isError"] and not Path("must-not-start.txt").exists(), too_long
    assert too_long["content"][0]["text"] == "A background job's timeout must be a positive number of seconds."
    outside_tail = tool_call(
        prefix, 7, command="printf 'ready\\n'; seq 3000", service=True, wait=3, until=r"^\w{5}$",
    )
    text = outside_tail["content"][0]["text"]
    assert "Matched line 1: ready" in text, text
    Path(os.environ["HOME"], "service-id").write_text(service["structuredContent"]["jobId"])
    return "Job start contract checked."


def worker_reply(prompt):
    if prompt.endswith("Check job start."):
        return check_jobs(prompt)
    if prompt.endswith("From now on use metric units."):
        guide = Path(sys.argv[sys.argv.index("--append-system-prompt") + 1]).read_text()
        assert "worker instructions --connected-folder <id> --append" in guide
        folder = re.search(r'"connectedFolderId":\s*"([^"]+)"', prompt)[1]
        invoke(["amplefile-native", "connected-folders", "worker", "instructions",
                "--connected-folder", folder, "--append", "Use metric units.", "--json"])
        return "Saved metric units."
    guide = Path(sys.argv[sys.argv.index("--append-system-prompt") + 1]).read_text()
    assert "## Worker instructions" in guide and "Use metric units." in guide
    return "A later Worker turn reads metric units."


def pi():
    def send(row):
        print(json.dumps(row), flush=True)

    if "--version" in sys.argv:
        print("1.8.0")
        return
    if "--mode" not in sys.argv or "rpc" not in sys.argv:
        raise SystemExit("This fixture only speaks Pi RPC.")
    model = {"provider": "fixture", "id": "small", "name": "Small", "reasoning": False}
    for line in sys.stdin:
        call = json.loads(line)
        response = {"type": "response", "id": call["id"], "success": True}
        if call["type"] in ("get_state", "get_available_models"):
            send({**response, "data": {"model": model, "models": [model]}})
        elif call["type"] == "prompt":
            reply = worker_reply(call["message"].strip())
            send(response)
            send({"type": "agent_end", "messages": [
                {"role": "assistant", "stopReason": "stop", "content": [{"type": "text", "text": reply}]},
            ]})
            send({"type": "agent_settled"})
            return
        else:
            raise RuntimeError(f"Unexpected Pi request {call['type']}")


def run(binary, scratch):
    scratch.mkdir(mode=0o700)
    for name in ("state", "work", "home", "config", "data", "cache", "bin"):
        (scratch / name).mkdir(mode=0o700)
    (scratch / "bin/pi").symlink_to(Path(__file__).resolve())
    (scratch / "bin/amplefile-native").symlink_to(binary / "amplefile")
    env = {
        "AMPLEFILE_CLI_STATE_DIR": str(scratch / "state"),
        "AMPLEFILE_DESKTOP_STATE_DIR": str(scratch / "state"),
        "HOME": str(scratch / "home"), "XDG_CONFIG_HOME": str(scratch / "config"),
        "XDG_DATA_HOME": str(scratch / "data"), "XDG_CACHE_HOME": str(scratch / "cache"),
        "PATH": f"{scratch / 'bin'}:/usr/bin:/bin",
        "LANG": "C.UTF-8", "DBUS_SESSION_BUS_ADDRESS": "unix:path=/dev/null",
    }

    def cli(*args):
        return invoke([binary / "amplefile", *args, "--json"],
                      env=env, cwd=scratch / "work")["data"]

    with (scratch / "engine.log").open("w") as log:
        engine = subprocess.Popen([binary / "amplefile-engine", "--state-root", scratch / "state"],
                                  env=env, cwd=scratch / "work", stdout=log, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + 10
            # The Engine publishes the desktop token before it publishes the CLI token.
            while not (scratch / "state/native-host/cli-session").is_file():
                if (exit_code := engine.poll()) is not None:
                    raise RuntimeError(f"Engine exited with {exit_code} before publishing the CLI session")
                if time.monotonic() >= deadline:
                    raise RuntimeError(f"Engine did not publish the CLI session. See {scratch / 'engine.log'}")
                time.sleep(0.05)
            folder = cli("connected-folders", "register", "--path", str(scratch / "work"))["connectedFolder"]["id"]
            scope = ["--connected-folder", folder]
            cli("connected-folders", "worker", "model", *scope, "--provider", "pi", "--model", "fixture/small")
            cli("connected-folders", "worker", "instructions", *scope, "--instructions", "Prefer plain text.")
            for message, expected in (
                ("From now on use metric units.", "Saved metric units."),
                ("Check job start.", "Job start contract checked."),
                ("Which units do I prefer?", "A later Worker turn reads metric units."),
            ):
                turn = cli("chat", "send", *scope, "--new", "--message", message, "--request-id", str(uuid.uuid4()))
                done = cli("chat", "wait", *scope, "--task", turn["taskId"], "--timeout", "20")
                assert done["message"]["content"] == expected, done
            job = (scratch / "home/service-id").read_text()
            assert cli("jobs", "show", *scope, "--job", job)["job"]["state"] == "running"
            saved = cli("connected-folders", "worker", "show", *scope)["instructions"]
            assert saved.splitlines() == ["Prefer plain text.", "Use metric units."], saved
            print("PASS preference append, job_start MCP preflight, anchored output, and service-independent completion.")
        finally:
            engine.terminate()
            try:
                engine.wait(10)
            except subprocess.TimeoutExpired:
                engine.kill()
                engine.wait()


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "pi":
        pi()
    elif len(sys.argv) == 3:
        run(Path(sys.argv[1]).resolve(strict=True), Path(sys.argv[2]).resolve())
    else:
        raise SystemExit("Usage: engine4-tool-contract.py BIN_DIRECTORY NEW_FIXTURE_DIRECTORY")
