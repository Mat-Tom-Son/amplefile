#!/usr/bin/env python3
"""Exercise the installed-reference or native Worker Chat on private Xvfb."""
import argparse
import hashlib
import json
import os
import runpy
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import tempfile
import time
import uuid

from PIL import Image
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
    if options.side == "release":
        run(options)
        return

    accessibility = runpy.run_path(str(HERE.parents[1] / "accessibility/parity.py"))
    with accessibility["private_accessibility"]():
        run(options, accessibility)


def run(options, accessibility=None):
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
        env["NO_AT_BRIDGE"] = "0"
        shutil.copy(HERE / "pi-fixture.py", scratch / "bin/pi")
        (scratch / "bin/pi").chmod(0o700)
        (state / "native-window").mkdir()
        (state / "native-window/tour-done.json").write_text("true\n")
    display = Display()
    snapshots = []
    checks = {}

    def capture(name, crop=None, ready=None):
        path = output / f"{options.side}-{name}.png"
        flags = ["-crop", crop] if crop else []

        def paint():
            subprocess.run(["import", "-window", "root", *flags, str(path)], check=True, env=env)
            return ready is None or ready()

        until(paint, f"{name} to paint")
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        snapshots.append({"name": path.name, "sha256": digest})
        return digest

    def frame(name):
        return Image.open(output / f"{options.side}-{name}.png").convert("RGB")

    def ink(name, box, predicate=lambda rgb: min(rgb) >= 100):
        pixels = frame(name).crop(box)
        return sum(predicate(rgb) for rgb in (pixels.getpixel((x, y))
                   for x in range(pixels.width) for y in range(pixels.height)))

    def ink_bands(name, box):
        image = frame(name)
        rows = (any(min(image.getpixel((x, y))) >= 100 for x in range(box[0], box[2]))
                for y in range(box[1], box[3]))
        bands, previous = 0, False
        for row in rows:
            bands += row and not previous
            previous = row
        return bands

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
    restarted_host = None
    complete = False
    try:
        token = state / ("cli/act-token.json" if release else "native-host/cli-session")
        until(token.exists, "the interactive host")
        focus()
        if not release:
            capture("empty-sidebar")
            assert ink("empty-sidebar", (14, 360, 100, 720)) == 0, "Unexpected Chats heading"
            checks["noEmptyChatsSection"] = True
        for folder in (workshop, home / "Research", workshop / "Archive"):
            data = act("connected-folders", "register", "--path", str(folder))
            if folder == workshop:
                workshop_id = data["connectedFolder"]["id"]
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
            named = accessibility["named"]
            activate = accessibility["activate"]

            def host_request(method, params=None):
                # Only the disposable desktop profile's socket and credentials.
                endpoint = Path(os.fsdecode((state / "native-host/socket-path").read_bytes()))
                token = (state / "native-host/session").read_text()
                request = {"version": 1, "token": token, "command": {"method": method}}
                if params is not None:
                    request["command"]["params"] = params
                payload = json.dumps(request).encode()
                with socket.socket(socket.AF_UNIX) as connection:
                    connection.settimeout(3)
                    fd = os.open(endpoint.parent, os.O_DIRECTORY | os.O_NOFOLLOW)
                    try:
                        connection.connect(f"/proc/self/fd/{fd}/{endpoint.name}")
                    finally:
                        os.close(fd)
                    connection.sendall(len(payload).to_bytes(4, "big") + payload)
                    with connection.makefile("rb") as reply:
                        size = int.from_bytes(reply.read(4), "big")
                        response = json.loads(reply.read(size))
                assert "Value" in response, (method, response)
                return response["Value"]

            def queue():
                return host_request("read_chat_queue", {"folder": workshop_id, "chat": CHAT})

            draft_key = hashlib.sha256(f"{workshop_id}\0{CHAT}".encode()).hexdigest()
            draft_file = state / "native-window/chat-drafts" / f"{draft_key}.json"

            def saved_draft():
                try:
                    return json.loads(draft_file.read_text())["text"]
                except FileNotFoundError:
                    return ""

            def stored(content):
                return next((row for row in lines(log) if row["content"] == content), None)

            def called(kind, suffix):
                trace = home / "peer/calls.jsonl"
                return trace.exists() and any(call["type"] == kind and call.get("message", "").endswith(suffix)
                                              for call in lines(trace))

            menu = capture("roles-before", "255x170+990+530")
            role = home / "Research/.amplefile/role.json"
            replacement = role.with_name("role-new.json")
            replacement.write_text(json.dumps({
                "version": 1, "purpose": "Review sources and cite the original publications.",
            }))
            replacement.replace(role)
            time.sleep(1.1)
            assert menu != capture("roles-after", "255x170+990+530")
            display.key("Escape")
            time.sleep(.2)
            capture("workers-dismissed")
            # Sample the unselected row fill. The shared theme owns its color.
            menu_fill = frame("roles-after").getpixel((220, 145))
            menu_color = lambda rgb: rgb == menu_fill
            assert ink("roles-after", (0, 0, 255, 170), menu_color) > 1000
            assert ink("workers-dismissed", (990, 530, 1245, 700), menu_color) < 100
            display.key("Control_L+a", "BackSpace")
            display.type("@")
            time.sleep(.25)
            display.key("Down", "Tab")
            time.sleep(.3)
            capture("one-line-composer")
            display.key("Shift_L+Return")
            time.sleep(.2)
            display.type("gather")
            time.sleep(.3)
            capture("two-line-composer")
            box = (996, 675, 1005, 750)
            assert ink("two-line-composer", box, menu_color) > ink("one-line-composer", box, menu_color) + 30
            checks["composerGrowsForTwoLines"] = True
            display.click(1237, 730)
            sent = until(lambda: stored("@Research \ngather"), "the multiline mentioned send")
            assert sent["addressedConnectedFolderIds"] == [research]
            until(lambda: called("prompt", "@Research \ngather"), "delivery to the harness")
            assert any(research in call.get("message", "") and "chat handoff --to-connected-folder" in call["message"]
                       for call in lines(home / "peer/calls.jsonl"))
            checks["mentionAndMultiline"] = True
            checks["rolesRefreshWhileOpen"] = True
            reply = until(lambda: stored("A reply from the fixture."), "the first reply")
            trail = reply["workTrail"]
            assert any(step.get("detail") == "Check the outline before revising." for step in trail)
            steps = [step for step in trail if step["kind"] == "tool"]
            assert [(step["toolName"], step["phase"]) for step in steps] == [
                ("read", "complete"), ("bash", "complete"), ("edit", "complete"),
                *[("write", "complete")] * 7,
            ]
            assert [step["paths"] for step in steps[3:]] == [
                ["notes.md"], *[[f"extra-{i:02}.txt"] for i in range(1, 7)],
            ]
            assert steps[1]["detail"].startswith("printf")
            assert steps[2]["detail"] == "- Draft\n+ Workshop draft"
            time.sleep(.5)
            capture("saved-steps")
            display.click(1080, 419)
            work_area = (996, 105, 1245, 705)
            collapsed = ink_bands("saved-steps", work_area)
            capture("expanded-steps",
                    ready=lambda: ink_bands("expanded-steps", work_area) >= collapsed + 5)
            checks["expandSavedSteps"] = True
            display.click(1055, 730)
            checks["portableWorkTrail"] = True
            act("chat", "send", *chat, "--message", "fixture waiting")
            until(lambda: called("prompt", "fixture waiting"), "a running turn")
            time.sleep(.4)
            display.click(75, 250)
            time.sleep(.6)
            capture("working-in-background")
            assert display.client("Research"), "The Worker must be running behind another folder"
            working = lambda rgb: rgb[2] > rgb[0] + 25 and rgb[1] > rgb[0] + 12
            assert ink("working-in-background", (46, 443, 104, 461), working) > 35
            checks["backgroundWorking"] = True
            display.click(80, 449)
            time.sleep(.4)
            pause_steer = home / "peer/pause-steer"
            pause_steer.touch()
            display.type("redirect")
            display.key("Return")
            until((home / "peer/steer-entered").exists, "steering acknowledgement barrier")
            display.click(75, 250)
            assert display.client("Research")
            pause_steer.unlink()
            assert until(lambda: stored("redirect"), "the same-turn message")["delivery"] == "steer"
            until(lambda: stored("The steered reply is finished."), "the steered reply")
            display.click(80, 449)
            time.sleep(.4)
            display.key("Return")
            time.sleep(.3)
            assert sum(row["role"] == "user" and row["content"] == "redirect" for row in lines(log)) == 1
            assert not called("prompt", "redirect"), "Switching Chat restored a sent steering draft"
            checks["steerAcrossChatChange"] = True

            act("chat", "send", *chat, "--message", "fixture waiting")
            named("Stop Worker", "button")
            composer = named("Message Worker", "entry")
            assert composer.queryComponent().grabFocus()
            accessibility["eventually"]("the message box has focus", lambda: accessibility["focused"](composer))
            display.type("follow up")
            display.key("Shift_L+Return")
            display.type("second line")
            draft_text = "follow up\nsecond line"
            until(lambda: saved_draft() == draft_text, "typing both lines into the composer")
            display.key("Control_L+Return")
            until(lambda: (draft := queue()["draft"]) and draft["content"] == draft_text, "queuing both lines")
            time.sleep(.3)
            capture("queued")
            assert not stored(draft_text)
            # The label and both lines sit inside the transcript bubble, left of Edit.
            assert ink_bands("queued", (1122, 603, 1200, 674)) >= 3
            display.click(1227, 679)
            until(lambda: queue()["draft"] is None, "Edit returning the full bubble to the Message Box")
            display.key("Control_L+Return")
            until(lambda: (draft := queue()["draft"]) and draft["content"] == draft_text, "requeuing the full bubble")
            time.sleep(.35)
            display.click(1055, 736)
            display.key("Up")
            until(lambda: queue()["draft"] is None and saved_draft() == draft_text,
                  "Up returning the queued message to the Message Box")
            display.type("-edited")
            follow_up = until(lambda: (text := saved_draft().strip()) and
                              text.startswith(draft_text) and text.endswith("-edited") and text,
                              "saving the edited composer text")
            display.key("Control_L+Return")
            until(lambda: (draft := queue()["draft"]) and draft["content"] == follow_up,
                  "queuing the edited composer text")
            (home / "peer/settle").touch()
            until(lambda: stored(follow_up), "edited queued follow-up after settlement")
            checks["queueAndUpArrow"] = True
            until(lambda: sum(row["role"] == "assistant" for row in lines(log)) >= 5, "the queued reply")
            trace = lines(home / "peer/calls.jsonl")
            assert sum(row["role"] == "user" and row["content"] == follow_up for row in lines(log)) == 1
            assert sum(call["type"] == "prompt" and call["message"].endswith(follow_up) for call in trace) == 1
            assert not stored(draft_text)
            checks["queuedExactlyOnce"] = True
            until(lambda: all(row["status"] not in ("queued", "running")
                              for row in host_request("list", {"chat_id": CHAT})),
                  "the queued turn settling before compaction")
            display.click(1055, 736)
            display.type("/compact keep examples")
            until(lambda: saved_draft() == "/compact keep examples", "the compaction prompt")
            display.click(1238, 738)
            until(lambda: any(row.get("kind") == "context_compaction" for row in lines(log)), "the saved compaction note")
            assert not stored("/compact keep examples")
            assert any(c["type"] == "compact" and c.get("customInstructions") == "keep examples"
                       for c in lines(home / "peer/calls.jsonl"))
            checks["compact"] = True

            act("chat", "archive", *chat)
            time.sleep(.7)
            capture("archived")
            display.click(1220, 763)
            until(lambda: any(row.get("lifecycle", {}).get("archived") is False for row in lines(log)),
                  "Restore the archived Chat in the window")
            checks["lifecycle"] = True

            display.click(1050, 730)
            display.type("draft through quit")
            display.click(50, 401)
            until(lambda: (state / "native-window/chats-folded.json").exists(), "the Chats disclosure")
            assert json.loads((state / "native-window/chats-folded.json").read_text()) is True
            previous_token = token.read_bytes()
            close(child)
            child = launch()
            until(lambda: token.exists() and token.read_bytes() != previous_token,
                  "the restarted interactive host")

            focus()
            time.sleep(1)
            def restored_sidebar_painted():
                if ink("folded-after-quit", (26, 392, 65, 410)) > 10:
                    return True
                if client := display.client("Workshop"):
                    # Xvfb has no window manager to request an expose on a remap.
                    display.expose(client)
                return False

            capture("folded-after-quit", ready=restored_sidebar_painted)
            assert ink("folded-after-quit", (46, 441, 140, 477)) == 0, "Folded rows returned after Quit"
            display.click(50, 401)
            until(lambda: json.loads((state / "native-window/chats-folded.json").read_text()) is False,
                  "the reopened Chats disclosure")
            display.click(80, 449)
            display.key("Return")
            until(lambda: stored("draft through quit"), "the draft after relaunch")
            checks["draftAfterQuit"] = True
            checks["disclosureAfterQuit"] = True
            time.sleep(.4)

            stopping = act("chat", "send", *chat, "--message", "fixture waiting")
            time.sleep(.5)
            display.type("return to composer")
            display.key("Control_L+Return")
            until(lambda: (draft := queue()["draft"]) and draft["content"] == "return to composer",
                  "queuing the draft before Stop")
            until(lambda: not saved_draft(), "the queued draft leaving the composer")
            capture("queued-before-stop",
                    ready=lambda: ink_bands("queued-before-stop", (1110, 594, 1203, 703)) >= 2)
            display.key("Control_L+period")
            until(lambda: saved_draft() == "return to composer", "Stop returning the queue to the composer")
            until(lambda: host_request("get", {"id": stopping["taskId"]})["status"] == "stopped",
                  "the stopped turn settling")
            assert not stored("return to composer")
            time.sleep(.5)
            display.click(1238, 738)
            until(lambda: stored("return to composer"), "the restored draft sending")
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
            display.click(50, 401)
            capture("folded-with-attention")
            badge = (80, 392, 95, 411)
            assert ink("folded-with-attention", badge) > 5, "The folded heading lost its attention count"
            assert ink("folded-with-attention", (46, 441, 140, 477)) == 0
            display.click(50, 401)
            display.click(1050, 730)
            display.key("Control_L+period")
            ended = until(lambda: (status := act("chat", "status", *task))["waitState"] == "settled" and status,
                          "a stopped request")
            assert ended["request"]["state"] == "stopped"
            checks["stopWaitingRequest"] = True
            display.click(50, 401)
            capture("folded-without-attention",
                    ready=lambda: ink("folded-without-attention", badge) == 0)
            display.click(50, 401)
            checks["foldedAttentionCount"] = True

            material = workshop / "Material"
            material.mkdir()
            (material / "notes.txt").write_text("Workshop notes for the reply.")
            # The Worker composer accepts the file through the window's drag path.
            display.key("Control_L+Shift_L+g")
            time.sleep(.4)
            display.type("~/Workshop/Material")
            display.key("Return")
            until(lambda: display.client("Material"), "opening the attachment's folder")

            def show_attachment_chat(place):
                # Navigating within the Connected Folder can leave its Chat open.
                name = f"attachment-in-{place}"
                chat_title = (1035, 60, 1150, 76)
                capture(name)
                if ink(name, chat_title) > 10:
                    return
                first_chat = (60, 445, 180, 477)
                if ink(name, first_chat) == 0:
                    display.click(50, 429)
                    capture(name, ready=lambda: ink(name, first_chat) > 0)
                display.click(76, 455)
                capture(name, ready=lambda: ink(name, chat_title) > 10)

            show_attachment_chat("material")
            display.drag((283, 134), (1055, 736))
            until(lambda: draft_file.exists() and "Material/notes.txt" in
                  json.loads(draft_file.read_text()).get("items", []), "the dropped file staged in the composer")
            display.click(75, 279)
            until(lambda: display.client("Workshop"), "returning to Workshop before sending")
            show_attachment_chat("workshop")
            display.click(1055, 736)
            display.type("with an attachment")
            display.click(1238, 738)
            attachment = until(lambda: stored("with an attachment"), "an attached message")
            assert attachment["attachments"][0]["sourcePath"] == "Material/notes.txt"
            time.sleep(.6)
            capture("sent-attachment")
            display.click(1222, 542)
            until(lambda: display.client("Material"), "the sent attachment opening its containing folder")
            checks["sentAttachmentChipOpens"] = True
            display.click(75, 279)
            until(lambda: display.client("Workshop"), "returning to Workshop")
            failed = act("chat", "send", *chat, "--message", "fixture failure")
            def failed_turn():
                turn = host_request("get", {"id": failed["taskId"]})
                return turn if turn["status"] == "failed" else None

            failed_turn = until(failed_turn, "the failed reply")
            assert "401" in failed_turn["error"]
            providers_action = named("Open AI Providers", "button")
            capture("failed-reply")
            file_window = display.client("Workshop")
            activate(providers_action)
            named("AI Providers", "scroll pane")
            capture("recovered-providers")
            assert display.client("Workshop") == file_window
            display.key("Escape")
            display.key("Control_L+comma")
            tabs = named("Settings Pages", "page tab list")
            activate(named("AI Providers", "page tab", tabs))
            named("AI Providers", "scroll pane")
            capture("providers-from-settings")
            display.key("Escape")
            checks["failedReplyRecoveryAction"] = True

            old_version = queue()["version"]
            assert old_version["revision"] > 1
            host_request("shutdown")

            def stopped_host():
                try:
                    host_request("ping")
                except (OSError, AssertionError, ValueError):
                    return True
                return False

            until(stopped_host, "the old host retiring while the window stays open")
            engine = options.build.resolve() / "amplefile-engine"
            restarted_host = subprocess.Popen([engine, "--desktop-state-root", state], env=env,
                                              stdin=subprocess.DEVNULL)
            until(lambda: restarted_host.poll() is None and (state / "native-host/session").exists(),
                  "the restarted host")
            deadline = time.monotonic() + 10
            while True:
                try:
                    version = queue()["version"]
                    if version["session"] != old_version["session"]:
                        break
                except (OSError, AssertionError, ValueError):
                    pass
                assert time.monotonic() < deadline, "Window test could not reconnect to the host"
                time.sleep(.05)
            assert version["revision"] == 0
            # File watchers must discover the new turn without switching Chats.
            restarted_turn = act("chat", "send", *chat, "--message", "fixture waiting")
            time.sleep(.6)
            display.click(1060, 730)
            restarted_draft = "queue after host restart"
            display.type(restarted_draft)
            display.key("Control_L+Return")
            until(lambda: (draft := queue()["draft"]) and draft["content"] == restarted_draft,
                  "the window's queue edit reaching the restarted host")

            def restore_restart_draft():
                if queue()["draft"] is not None:
                    display.key("Up")
                    return False
                return saved_draft() == restarted_draft

            until(restore_restart_draft, "returning the restarted queue to the Message Box")
            (home / "peer/settle").touch()
            until(lambda: host_request("get", {"id": restarted_turn["taskId"]})["status"] == "succeeded",
                  "the running turn ending")
            time.sleep(.4)
            display.key("Return")
            until(lambda: stored(restarted_draft), "sending the recovered queue draft")
            until(lambda: all(turn["status"] != "running" for turn in host_request("list", {"chat_id": CHAT})),
                  "the recovered queue's turn settling")
            checks["queueAfterHostRestart"] = True

            # A second tab makes the folder tab strip visible without changing the Chat.
            display.key("Control_L+t")
            time.sleep(.6)
            capture("folder-tabs")
            display.click(65, 50, button=3)
            capture("folder-tab-chat-menu")
            display.click(110, 126)
            until(lambda: lines(log)[-1].get("lifecycle", {}).get("archived") is True,
                  "Archive on the background folder tab")
            display.click(65, 50)
            time.sleep(.5)
            capture("archived-from-tab-menu")
            display.click(65, 50, button=3)
            capture("folder-tab-archived-menu")
            display.click(110, 126)
            until(lambda: lines(log)[-1].get("lifecycle", {}).get("archived") is False,
                  "Restore to Active on the folder tab")
            checks["folderTabArchiveAndRestore"] = True
            display.move(1030, 96)
            time.sleep(.15)
            capture("chat-header-before-right-click")
            display.click(1030, 96, button=3)
            capture("chat-header-after-right-click")
            # The click can focus the title button. A menu would paint below it.
            header_area = (990, 118, 1260, 250)
            assert (frame("chat-header-before-right-click").crop(header_area).tobytes()
                    == frame("chat-header-after-right-click").crop(header_area).tobytes())
            checks["noChatHeaderContextMenu"] = True

            display.click(65, 50, button=3)
            display.click(110, 96)
            copied = until(lambda: next((file for file in log.parent.glob("chat-*.jsonl")
                                         if lines(file)[0]["content"].endswith(" (copy)")), None),
                           "Make a Copy from the folder tab")
            time.sleep(.6)
            assert sum(row["role"] == "user" and row["content"] == follow_up for row in lines(copied)) == 1
            checks["copyFromFolderTab"] = True

            copy_key = hashlib.sha256(f"{workshop_id}\0{copied.stem}".encode()).hexdigest()
            copy_draft = draft_file.with_name(copy_key + ".json")
            display.click(1055, 730)
            display.type("discarded copy draft")
            until(lambda: copy_draft.exists() and json.loads(copy_draft.read_text())["text"] == "discarded copy draft",
                  "saving a draft in the copied Chat")
            capture("sidebar-before-rename")
            first_chat_title = (60, 475, 180, 503)
            if ink("sidebar-before-rename", first_chat_title) == 0:
                display.click(50, 465)
                capture("sidebar-before-rename", ready=lambda: ink("sidebar-before-rename", first_chat_title) > 0)
            display.click(76, 492, button=3)
            capture("sidebar-chat-menu")
            display.click(110, 511)
            display.key("Control_L+a")
            display.type("renamed copy")
            display.key("Return")
            until(lambda: any(row.get("kind") == "conversation_title" and row["content"] == "renamed copy"
                              for row in lines(copied)), "Rename from the sidebar Chat menu")
            display.click(76, 492, button=3)
            display.click(110, 566)
            named("Delete “renamed copy”?", "dialog")
            capture("sidebar-chat-delete")
            checks["sidebarDeleteShowsRenamedTitle"] = True
            display.key("Tab", "Return")
            until(lambda: not copied.exists() and not copy_draft.exists(), "deleting the sidebar Chat and its draft")
            checks["sidebarRenameAndDeleteDraft"] = True
        complete = True
    finally:
        close(child)
        if restarted_host is not None:
            try:
                restarted_host.wait(timeout=5)
            except subprocess.TimeoutExpired:
                restarted_host.terminate()
                restarted_host.wait(timeout=5)
        receipt = {"side": options.side, "window": [1280, 800], "checks": checks, "complete": complete,
                   "binarySha256": hashlib.sha256(desktop.read_bytes()).hexdigest(), "screenshots": snapshots}
        (output / f"{options.side}.json").write_text(json.dumps(receipt, indent=2) + "\n")


if __name__ == "__main__":
    main()
