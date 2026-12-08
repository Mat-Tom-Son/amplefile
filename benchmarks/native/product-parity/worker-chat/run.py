#!/usr/bin/env python3
"""Exercise the installed-reference or native Worker Chat on private Xvfb."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time
import uuid

from x11 import Display

HERE = Path(__file__).resolve().parent
CHAT = "conversation-workshop"
PROMPT = "Find three ideas for the Workshop."


def until(read, description):
    deadline = time.monotonic() + 18
    while time.monotonic() < deadline:
        if result := read():
            return result
        time.sleep(.07)
    raise AssertionError(f"Timed out waiting for {description}")


def lines(path):
    return [json.loads(line) for line in path.read_text().splitlines() if line]


def main():
    args = argparse.ArgumentParser()
    args.add_argument("side", choices=("release", "native"))
    args.add_argument("output", type=Path)
    args.add_argument("--build", type=Path, default=Path("target/debug"))
    options = args.parse_args()
    assert os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "Use dbus-run-session"
    display_id = os.environ["DISPLAY"].split(".")[0].encode()
    def private_display():
        for path in Path("/proc").glob("[0-9]*/cmdline"):
            try:
                command = path.read_bytes().split(b"\0")
            except OSError:
                continue
            if command[0].endswith(b"Xvfb") and display_id in command:
                return True
        return False

    assert private_display(), "Use a private Xvfb display"
    output = options.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    scratch = Path(tempfile.mkdtemp(prefix=f"{options.side}.", dir=output))
    home, state = scratch / "home", scratch / "state"
    for parent in ("home", "state", "config", "data", "cache", "bin"):
        (scratch / parent).mkdir(exist_ok=True)
    workshop = home / "Workshop"
    for folder in (workshop / "Archive", home / "Research"):
        folder.mkdir(parents=True)
    release = options.side == "release"
    desktop = Path("/opt/AmpleFile/amplefile-desktop") if release else options.build.resolve() / "amplefile-desktop"
    cli = Path("/opt/AmpleFile/bin/amplefile") if release else options.build.resolve() / "amplefile"
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(scratch / "config"),
               XDG_DATA_HOME=str(scratch / "data"), XDG_CACHE_HOME=str(scratch / "cache"),
               AMPLEFILE_DESKTOP_STATE_DIR=str(state), AMPLEFILE_STATE_DIR=str(state),
               AMPLEFILE_CLI_STATE_DIR=str(state), AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1",
               XDG_SESSION_TYPE="x11", PATH=f"{scratch / 'bin'}:/usr/bin:/bin",
               PI_CODING_AGENT_DIR=str(scratch / "pi"), PYTHONDONTWRITEBYTECODE="1")
    env.pop("WAYLAND_DISPLAY", None)
    if not release:
        shutil.copy(HERE / "pi-fixture.py", scratch / "bin/pi")
        (scratch / "bin/pi").chmod(0o700)
        (state / "native-window").mkdir()
        (state / "native-window/tour-done.json").write_text("true\n")
    display = Display()
    snapshots = []
    checks = {}

    def capture(name, crop=None):
        path = output / f"{options.side}-{name}.png"
        flags = ["-crop", crop] if crop else []
        subprocess.run(["import", "-window", "root", *flags, str(path)], check=True, env=env)
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        snapshots.append({"name": path.name, "sha256": digest})
        return digest

    def act(*command):
        result = subprocess.run([cli, *command, "--request-id", str(uuid.uuid4()), "--json"],
                                env=env, capture_output=True, text=True, timeout=25)
        assert result.returncode == 0, f"{command}: {result.stdout} {result.stderr}"
        return json.loads(result.stdout)["data"]

    def launch():
        flags = ["--ozone-platform=x11", "--disable-gpu", "--force-dark-mode",
                 "--password-store=basic", "--disable-gpu-sandbox"] if release else []
        with (scratch / "window.log").open("a") as log:
            child = subprocess.Popen([desktop, *flags, workshop], env=env, stdout=log, stderr=log,
                                     start_new_session=True)
        return child

    def close(child):
        if child.poll() is not None:
            return
        if not release:
            subprocess.run([desktop, "--quit"], env=env, capture_output=True, timeout=8, check=False)
            try:
                child.wait(timeout=12)
                return
            except subprocess.TimeoutExpired:
                pass
        os.killpg(child.pid, signal.SIGTERM)
        try:
            child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait()

    def focus():
        displayed = None if release else "Workshop"
        display.focus(until(lambda: display.client(displayed), "1280×800 client window"))
        time.sleep(.4)

    child = launch()
    try:
        token = state / ("cli/act-token.json" if release else "native-host/cli-session")
        until(token.exists, "the interactive host")
        focus()
        if not release:
            capture("empty-sidebar")
        for folder in (workshop, home / "Research", workshop / "Archive"):
            data = act("connected-folders", "register", "--path", str(folder))
            if folder.name == "Research":
                research = data["connectedFolder"]["id"]
            (folder / ".amplefile/role.json").write_text(
                json.dumps({"version": 1, "purpose": f"Find and verify material in {folder.name}."})
            )
        log = workshop / ".amplefile/conversations" / f"{CHAT}.jsonl"
        log.parent.mkdir(exist_ok=True)
        seeded = [
            {"id": "prompt", "role": "user", "content": PROMPT},
            {"id": "reply", "role": "assistant", "content": "We can plan, gather the sources, and review the draft."},
            {"id": "title", "role": "system", "kind": "conversation_title", "content": "Workshop Plan"},
        ]
        for index, row in enumerate(seeded):
            row["createdAt"] = f"2026-12-08T05:3{index}:00Z"
        log.write_text("".join(json.dumps(row) + "\n" for row in seeded))
        chat = ("--connected-folder", "Workshop", "--conversation", CHAT)
        if release:
            display.click(686, 460)
            close(child)
            child = launch()
            focus()
            time.sleep(2)
            display.click(95, 370)
            time.sleep(1)
            # The initial sidebar scan can complete just after the first paint.
            display.click(95, 370)
            time.sleep(.7)
            display.click(1050, 735)
        else:
            display.key("Control_L+r")
            time.sleep(.8)
            display.key("Control_L+r")
            time.sleep(.8)
            display.click(80, 450)
        capture("chat")
        display.type("@")
        time.sleep(1)
        capture("workers")
        if release:
            display.key("Escape")
            act("chat", "archive", *chat)
            close(child)
            child = launch()
            focus()
            time.sleep(2)
            display.click(95, 370)
            time.sleep(1)
            capture("archived")
        else:
            def stored(content):
                return next((row for row in lines(log) if row["content"] == content), None)

            def called(kind, suffix):
                trace = home / "peer/calls.jsonl"
                return trace.exists() and any(call["type"] == kind and call.get("message", "").endswith(suffix)
                                              for call in lines(trace))

            menu = capture("roles-before", "255x96+990+604")
            (home / "Research/.amplefile/role.json").write_text(json.dumps({
                "version": 1, "purpose": "Review sources and cite the original publications.",
            }))
            time.sleep(1.1)
            assert menu != capture("roles-after", "255x96+990+604")
            display.key("Escape")
            time.sleep(.2)
            capture("workers-dismissed")
            display.key("Control_L+a", "BackSpace")
            display.type("@")
            time.sleep(.25)
            display.key("Down", "Tab", "Shift_L+Return")
            display.type("gather")
            display.key("Return")
            sent = until(lambda: stored("@Research \ngather"), "the multiline mentioned send")
            assert sent["addressedConnectedFolderIds"] == [research]
            until(lambda: called("prompt", "@Research \ngather"), "delivery to the harness")
            assert any(research in call.get("message", "") and "chat handoff --to-connected-folder" in call["message"]
                       for call in lines(home / "peer/calls.jsonl"))
            checks["mentionAndMultiline"] = True
            checks["rolesRefreshWhileOpen"] = True
            reply = until(lambda: stored("A reply from the fixture."), "the first reply")
            steps = reply["workTrail"]
            assert [(step["toolName"], step["phase"]) for step in steps] == [
                ("read", "complete"), ("bash", "complete"), ("edit", "complete"),
            ]
            assert steps[1]["detail"].startswith("printf")
            assert steps[2]["detail"] == "- Draft\n+ Workshop draft"
            time.sleep(.5)
            capture("saved-steps")
            display.click(1080, 410)
            capture("expanded-steps")
            display.click(1055, 730)
            checks["portableWorkTrail"] = True
            act("chat", "send", *chat, "--message", "fixture waiting")
            until(lambda: called("prompt", "fixture waiting"), "a running turn")
            time.sleep(.4)
            display.click(75, 265)
            time.sleep(.6)
            capture("working-in-background")
            display.click(80, 449)
            time.sleep(.4)
            display.type("redirect")
            display.key("Return")
            assert until(lambda: stored("redirect"), "the same-turn message")["delivery"] == "steer"
            until(lambda: stored("The steered reply is finished."), "the steered reply")
            checks["steer"] = True

            act("chat", "send", *chat, "--message", "fixture waiting")
            time.sleep(.5)
            display.type("follow up")
            display.key("Control_L+Return")
            time.sleep(.5)
            capture("queued")
            assert not stored("follow up")
            display.key("Up")
            time.sleep(.45)
            display.type(" later")
            display.key("Control_L+Return")
            time.sleep(.4)
            (home / "peer/settle").touch()
            until(lambda: stored("follow up later"), "edited queued follow-up after settlement")
            checks["queueAndUpArrow"] = True
            until(lambda: sum(row["role"] == "assistant" for row in lines(log)) >= 5, "the queued reply")
            time.sleep(.3)
            display.type("/compact keep examples")
            display.key("Return")
            until(lambda: any(row.get("kind") == "context_compaction" for row in lines(log)), "the saved compaction note")
            assert not stored("/compact keep examples")
            assert any(c["type"] == "compact" and c.get("customInstructions") == "keep examples"
                       for c in lines(home / "peer/calls.jsonl"))
            checks["compact"] = True

            act("chat", "archive", *chat)
            time.sleep(.55)
            capture("archived")
            display.click(1220, 763)
            until(lambda: any(row.get("lifecycle", {}).get("archived") is False for row in lines(log)),
                  "Restore in the window")
            act("chat", "snooze", *chat, "--until", "2030-01-01T00:00:00Z")
            time.sleep(.55)
            capture("snoozed")
            display.click(1200, 763)
            until(lambda: any(row.get("lifecycle") == {"snoozedUntil": None} for row in lines(log)),
                  "Resume Now in the window")
            checks["lifecycle"] = True

            display.click(1050, 730)
            display.type("draft through quit")
            display.click(50, 416)
            until(lambda: (state / "native-window/chats-folded.json").exists(), "the Chats disclosure")
            assert json.loads((state / "native-window/chats-folded.json").read_text()) is True
            close(child)
            child = launch()
            until(token.exists, "the restarted interactive host")
            focus()
            time.sleep(1)
            capture("folded-after-quit")
            display.click(50, 416)
            assert json.loads((state / "native-window/chats-folded.json").read_text()) is False
            display.click(80, 449)
            display.key("Return")
            until(lambda: stored("draft through quit"), "the draft after relaunch")
            checks["draftAfterQuit"] = True
            checks["disclosureAfterQuit"] = True
            time.sleep(.4)

            act("chat", "send", *chat, "--message", "fixture waiting")
            time.sleep(.5)
            display.type("return to composer")
            display.key("Control_L+Return")
            time.sleep(.45)
            display.key("Control_L+period")
            time.sleep(.8)
            assert not stored("return to composer")
            display.key("Return")
            until(lambda: stored("return to composer"), "queued draft restored by Stop")
            checks["stopRestoresQueue"] = True
            time.sleep(.4)

            act("chat", "send", *chat, "--message", "fixture waiting")
            time.sleep(.55)
            display.type("hold this draft")
            display.key("Control_L+Return")
            time.sleep(.4)
            act("chat", "abort", *chat)
            time.sleep(.8)
            assert not stored("hold this draft")
            capture("held-after-stop")
            display.key("Up")
            time.sleep(.45)
            display.key("Return")
            until(lambda: stored("hold this draft"), "the held draft retrieved after external Stop")
            checks["heldAfterExternalStop"] = True
            time.sleep(.4)

            live = act("chat", "send", *chat, "--message", "fixture waiting")
            task = ("--connected-folder", "Workshop", "--task", live["taskId"])
            act("requests", "checklist", *task, "--items", '[{"text":"Review the Workshop plan","status":"doing"}]')
            act("chat", "ask", *task, "--question", "Which direction should we take?", "--option", "First approach")
            until(lambda: act("chat", "status", *task)["waitState"] == "waiting", "a durable question")
            time.sleep(.65)
            capture("waiting-for-answer")
            display.click(50, 416)
            capture("folded-with-attention")
            display.click(50, 416)
            display.click(1050, 730)
            display.key("Control_L+period")
            ended = until(lambda: (status := act("chat", "status", *task))["waitState"] == "settled" and status,
                          "a stopped request")
            assert ended["request"]["state"] == "stopped"
            checks["stopWaitingRequest"] = True

            (workshop / "notes.txt").write_text("Workshop notes for the reply.")
            act("chat", "send", *chat, "--message", "with an attachment", "--attach", "notes.txt")
            attachment = until(lambda: stored("with an attachment"), "an attached message")
            assert attachment["attachments"][0]["sourcePath"] == "notes.txt"
            time.sleep(.6)
            capture("sent-attachment")

            act("chat", "send", *chat, "--message", "fixture failure")
            time.sleep(.9)
            capture("failed-reply")
    finally:
        close(child)
    receipt = {"side": options.side, "window": [1280, 800], "checks": checks,
               "binarySha256": hashlib.sha256(desktop.read_bytes()).hexdigest(), "screenshots": snapshots}
    (output / f"{options.side}.json").write_text(json.dumps(receipt, indent=2) + "\n")


if __name__ == "__main__":
    main()
