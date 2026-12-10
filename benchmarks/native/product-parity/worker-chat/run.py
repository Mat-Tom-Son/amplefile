#!/usr/bin/env python3
"""Exercise the installed-reference or native Worker Chat on private Xvfb."""
import argparse
import ctypes
import hashlib
import json
import os
import runpy
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import uuid

from PIL import Image
from x11 import Display, WindowAttributes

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
        window_state = state / "native-window"
        window_state.mkdir()
        (window_state / "tour-done.json").write_text("true\n")
        (window_state / "windows.json").write_text(json.dumps({
            "front": "primary",
            "windows": [{"id": "primary", "bounds": [0, 0, 1280, 800], "maximized": False}],
        }) + "\n")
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
        if not release:
            try:
                client = until(lambda: display.client(displayed, minimum=(400, 250)),
                               "mapped Workshop client window")
            except AssertionError:
                capture("unmatched-startup-window")
                raise
            display.size_fixture_window(client, 1280, 800)
        display.focus(until(lambda: display.client(displayed), "1280×800 client window"))
        time.sleep(.4)

    child = None
    restarted_host = None
    complete = False
    try:
        if not release:
            named, activate = accessibility["named"], accessibility["activate"]
            import gi
            gi.require_version("Atspi", "2.0")
            from gi.repository import Atspi, GLib

            def native_control(name, role, chat_status=False):
                todo = [Atspi.get_desktop(0)]
                try:
                    while todo:
                        node = todo.pop()
                        label = node.get_name() or ""
                        if chat_status:
                            label = label.partition(" · ")[0]
                        if node.get_role() == role and label == name:
                            return node
                        todo.extend(child for i in range(node.get_child_count())
                                    if (child := node.get_child_at_index(i)) is not None)
                except GLib.Error:
                    return None

            def native_bounds(node):
                return node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)

            def native_box(node):
                bounds = native_bounds(node)
                return (bounds.x, bounds.y, bounds.x + bounds.width, bounds.y + bounds.height)

            def composer_height():
                composer = native_control("Message Worker", Atspi.Role.ENTRY)
                return native_bounds(composer).height if composer else None

            def native_button(name, chat_status=False):
                return until(lambda: native_control(name, Atspi.Role.PUSH_BUTTON, chat_status), name)

            def send_draft():
                def action():
                    node = native_control("Send Message", Atspi.Role.PUSH_BUTTON)
                    if node:
                        node.clear_cache_single()
                        if node.get_state_set().contains(Atspi.StateType.SENSITIVE):
                            return node.get_action_iface()
                assert until(action, "the enabled Send Message button").do_action(0)

            def open_workshop_chat():
                item = native_button("Workshop Plan — Workshop", chat_status=True)
                assert item.get_action_iface().do_action(0)
                until(lambda: display.client("Workshop"), "opening Workshop Plan")

        child = launch()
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

            def queue_follow_up(text):
                native_button("Stop Worker")
                def message_box():
                    return native_control("Message Worker", Atspi.Role.ENTRY)

                composer = until(message_box, "the active Worker Message Box")
                assert composer.get_component_iface().grab_focus()

                def focused_message_box():
                    if node := message_box():
                        node.clear_cache_single()
                        return node.get_state_set().contains(Atspi.StateType.FOCUSED)

                until(focused_message_box, "keyboard focus in the active Worker Message Box")
                display.type(text)
                until(lambda: saved_draft() == text, f"the exact draft {text!r} in the Message Box")
                display.key("Control_L+Return")
                until(lambda: (draft := queue()["draft"]) and draft["content"] == text,
                      f"the follow-up queued as {text!r}")

            def stored(content):
                return next((row for row in lines(log) if row["content"] == content), None)

            def settled_message(content):
                message = until(lambda: stored(content), f"the saved message {content!r}")
                def settled():
                    result = act("chat", "status", "--connected-folder", "Workshop",
                                 "--task", message["turnId"])
                    return result["task"] if result["waitState"] == "settled" else None
                task = until(settled, f"the reply to {content!r} finishing")
                assert task["state"] == "succeeded", task
                return message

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
            one_line = until(composer_height, "the one-line composer bounds")
            capture("one-line-composer")
            display.key("Shift_L+Return")
            time.sleep(.2)
            display.type("gather")
            until(lambda: (composer_height() or 0) > one_line, "the composer grows for a second line")
            capture("two-line-composer")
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
            assert steps[0]["paths"] == ["ideas.md"]
            assert steps[1]["detail"] == "printf 'Read the Workshop notes' "
            assert steps[2]["detail"] == "- Draft\n+ Workshop draft"
            assert steps[2]["paths"] == ["ideas.md"]
            command = steps[1]["detail"]
            diff = steps[2]["detail"]
            summary = "Read a file, ran a command, edited a file, wrote 7 files"
            group = native_button(summary)
            assert not native_control(f"Ran {command}", Atspi.Role.PUSH_BUTTON)
            assert not native_control(command, Atspi.Role.LABEL)
            assert not native_control(diff, Atspi.Role.LABEL)
            capture("saved-steps")
            assert group.get_action_iface().do_action(0)
            for action, detail in ((f"Ran {command}", command), ("Edited ideas.md", diff)):
                assert native_button(action).get_action_iface().do_action(0)
                until(lambda: native_control(detail, Atspi.Role.LABEL), f"the exact detail for {action}")
            capture("expanded-steps")
            assert native_button(summary).get_action_iface().do_action(0)
            until(lambda: not native_control(diff, Atspi.Role.LABEL), "the saved command and edit collapsed")
            checks["expandSavedSteps"] = True
            display.click(1055, 730)
            checks["portableWorkTrail"] = True
            act("chat", "send", *chat, "--message", "fixture waiting")
            until(lambda: called("prompt", "fixture waiting"), "a running turn")
            assert native_button("Research").get_action_iface().do_action(0)
            until(lambda: display.client("Research"), "the Worker running behind another folder")
            running_chat = native_button("Workshop Plan — Workshop · Working")
            capture("working-in-background")
            assert display.client("Research"), "The Worker must be running behind another folder"
            working = lambda rgb: rgb[2] > rgb[0] + 25 and rgb[1] > rgb[0] + 12
            assert ink("working-in-background", native_box(running_chat), working) > 35
            checks["backgroundWorking"] = True
            assert running_chat.get_action_iface().do_action(0)
            time.sleep(.4)
            pause_steer = home / "peer/pause-steer"
            pause_steer.touch()
            display.type("redirect")
            display.key("Return")
            until((home / "peer/steer-entered").exists, "steering acknowledgement barrier")
            assert native_button("Research").get_action_iface().do_action(0)
            until(lambda: display.client("Research"), "Research while steering is acknowledged")
            pause_steer.unlink()
            assert until(lambda: stored("redirect"), "the same-turn message")["delivery"] == "steer"
            until(lambda: stored("The steered reply is finished."), "the steered reply")
            open_workshop_chat()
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
            assert native_button("Edit Queued Message").get_action_iface().do_action(0)
            until(lambda: queue()["draft"] is None, "Edit returning the full bubble to the Message Box")
            display.key("Control_L+Return")
            until(lambda: (draft := queue()["draft"]) and draft["content"] == draft_text, "requeuing the full bubble")
            display.key("Control_L+l")
            until(lambda: (composer := native_control("Message Worker", Atspi.Role.ENTRY))
                  and composer.get_state_set().contains(Atspi.StateType.FOCUSED),
                  "the Message Box focused for Up")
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
            settled_message(follow_up)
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
            chat_box = native_box(native_button("Workshop Plan — Workshop", chat_status=True))
            assert native_button("Hide Chats").get_action_iface().do_action(0)
            until(lambda: (state / "native-window/chats-folded.json").exists(), "the Chats disclosure")
            assert json.loads((state / "native-window/chats-folded.json").read_text()) is True
            previous_token = token.read_bytes()
            close(child)
            child = launch()
            until(lambda: token.exists() and token.read_bytes() != previous_token,
                  "the restarted interactive host")

            focus()
            folded = native_button("Show Chats")
            heading_box = native_box(folded)
            def restored_sidebar_painted():
                if ink("folded-after-quit", heading_box) > 10:
                    return True
                if client := display.client("Workshop"):
                    # Xvfb has no window manager to request an expose on a remap.
                    display.expose(client)
                return False

            capture("folded-after-quit", ready=restored_sidebar_painted)
            assert ink("folded-after-quit", chat_box) == 0, "Folded rows returned after Quit"
            assert not native_control("Workshop Plan — Workshop", Atspi.Role.PUSH_BUTTON, chat_status=True)
            assert folded.get_action_iface().do_action(0)
            until(lambda: json.loads((state / "native-window/chats-folded.json").read_text()) is False,
                  "the reopened Chats disclosure")
            open_workshop_chat()
            display.key("Return")
            settled_message("draft through quit")
            checks["draftAfterQuit"] = True
            checks["disclosureAfterQuit"] = True
            time.sleep(.4)

            stopping = act("chat", "send", *chat, "--message", "fixture waiting")
            queue_follow_up("return to composer")
            native_button("Edit Queued Message")
            display.key("Control_L+period")
            try:
                until(lambda: queue()["draft"] is None and saved_draft() == "return to composer",
                      "Stop restored the follow-up to the Message Box")
            except AssertionError as error:
                raise AssertionError(f"{error}. Queue: {queue()!r}. Message Box draft: {saved_draft()!r}") from error
            until(lambda: host_request("get", {"id": stopping["taskId"]})["status"] == "stopped",
                  "the stopped turn settling")
            assert not stored("return to composer")
            send_draft()
            settled_message("return to composer")
            checks["stopRestoresQueue"] = True
            time.sleep(.4)

            act("chat", "send", *chat, "--message", "fixture waiting")
            queue_follow_up("hold this draft")
            act("chat", "abort", *chat)
            time.sleep(.8)
            assert not stored("hold this draft")
            capture("held-after-stop")
            display.key("Up")
            time.sleep(.45)
            display.key("Return")
            settled_message("hold this draft")
            checks["heldAfterExternalStop"] = True
            time.sleep(.4)

            live = act("chat", "send", *chat, "--message", "fixture waiting")
            task = ("--connected-folder", "Workshop", "--task", live["taskId"])
            act("requests", "checklist", *task, "--items", '[{"text":"Review the Workshop plan","status":"doing"}]')
            act("chat", "ask", *task, "--question", "Which direction should we take?", "--option", "First approach")
            until(lambda: act("chat", "status", *task)["waitState"] == "waiting", "a durable question")
            time.sleep(.65)
            capture("waiting-for-answer")
            heading = native_button("Hide Chats")
            chat_box = native_box(native_button("Workshop Plan — Workshop", chat_status=True))
            assert heading.get_action_iface().do_action(0)
            waiting = native_button("Show Chats, 1 needing attention")
            folded_box = native_box(waiting)
            capture("folded-with-attention", ready=lambda: ink("folded-with-attention", chat_box) == 0)
            assert waiting.get_action_iface().do_action(0)
            display.click(1050, 730)
            display.key("Control_L+period")
            ended = until(lambda: (status := act("chat", "status", *task))["waitState"] == "settled" and status,
                          "a stopped request")
            assert ended["request"]["state"] == "stopped"
            checks["stopWaitingRequest"] = True
            assert native_button("Hide Chats").get_action_iface().do_action(0)
            settled = native_button("Show Chats")
            settled_box = native_box(settled)
            capture("folded-without-attention")
            # Compare the same folded control before and after settlement. The
            # expanded button has a different disclosure glyph and width.
            badge_width = folded_box[2] - settled_box[2]
            assert badge_width > 0, (folded_box, settled_box)
            badge = (settled_box[2] - badge_width, folded_box[1], folded_box[2], folded_box[3])
            with_count = ink("folded-with-attention", badge)
            without_count = ink("folded-without-attention", badge)
            assert with_count - without_count > 5, "The folded attention count did not disappear on settlement"
            assert settled.get_action_iface().do_action(0)
            checks["foldedAttentionCount"] = True

            material = workshop / "Material"
            material.mkdir()
            notes = material / "notes.txt"
            notes.write_text("Workshop notes for the reply.")
            # The released Worker command rejects --attach. Use the preview's
            # file drop into the Message Box to create the sent attachment.
            composer = until(lambda: native_control("Message Worker", Atspi.Role.ENTRY), "Message Worker")
            target = native_bounds(composer)
            display.click(target.x + target.width // 2, target.y + target.height // 2)
            display.type("with an attachment")
            drag_fixture = HERE.parent / "agent" / "drag-source.py"
            with subprocess.Popen([sys.executable, drag_fixture, notes], env=env) as source:
                try:
                    window = until(lambda: display.client("Agent Drop Fixture", (100, 40)), "URI-list drag source")
                    bounds = WindowAttributes()
                    assert display.attributes(display.display, window, ctypes.byref(bounds))
                    display.move(bounds.x + 70, bounds.y + 32)
                    display.mouse(display.display, 1, 1, 0)
                    display.sync(display.display, 0)
                    display.move(bounds.x + 90, bounds.y + 34)
                    time.sleep(.2)
                    display.move(target.x + target.width // 2, target.y + target.height // 2)
                    time.sleep(.4)
                    display.move(target.x + target.width // 2 + 6, target.y + target.height // 2)
                    time.sleep(.3)
                    display.mouse(display.display, 1, 0, 0)
                    display.sync(display.display, 0)
                    native_button("Remove notes.txt")
                finally:
                    source.terminate()
            display.focus(display.client("Workshop"))
            send_draft()
            attachment = settled_message("with an attachment")
            assert attachment["attachments"][0]["sourcePath"] == "Material/notes.txt"
            attachment_chip = native_button("notes.txt")
            capture("sent-attachment")
            assert attachment_chip.get_action_iface().do_action(0)
            until(lambda: display.client("Material"), "the sent attachment opening its containing folder")
            assert notes.read_text() == "Workshop notes for the reply."
            checks["sentAttachmentChipOpens"] = True
            assert native_button("Workshop").get_action_iface().do_action(0)
            until(lambda: display.client("Workshop"), "returning to the Workshop folder")
            open_workshop_chat()
            failed = act("chat", "send", *chat, "--message", "fixture failure")
            def failed_turn():
                turn = host_request("get", {"id": failed["taskId"]})
                return turn if turn["status"] == "failed" else None

            failed_turn = until(failed_turn, "the failed reply")
            assert failed_turn["error"] == (
                "The model provider rejected the harness’s sign-in (HTTP 401). "
                "Check the AI agent app in Settings → AI Providers, then try again."
            )
            named("Sign In Needed", "heading")
            recover = native_button("Open AI Providers")
            capture("failed-reply")
            file_window = display.client("Workshop")

            def selected_providers():
                providers = native_control("AI Providers", Atspi.Role.PAGE_TAB)
                if providers:
                    providers.clear_cache_single()
                    return providers.get_state_set().contains(Atspi.StateType.SELECTED)

            assert recover.get_action_iface().do_action(0)
            until(selected_providers, "AI Providers selected through the recovery button")
            named("AI Providers", "scroll pane")
            capture("recovered-providers")
            assert display.client("Workshop") == file_window
            assert native_button("Close Settings").get_action_iface().do_action(0)
            until(lambda: not native_control("Close Settings", Atspi.Role.PUSH_BUTTON), "Settings closed")
            display.key("Control_L+comma")
            provider_tab = until(lambda: native_control("AI Providers", Atspi.Role.PAGE_TAB), "the AI Providers tab")
            assert provider_tab.get_action_iface().do_action(0)
            until(selected_providers, "AI Providers selected through Settings navigation")
            capture("providers-from-settings")
            assert display.client("Workshop") == file_window
            assert native_button("Close Settings").get_action_iface().do_action(0)
            until(lambda: not native_control("Close Settings", Atspi.Role.PUSH_BUTTON), "Settings closed again")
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
            restarted_draft = "queue after host restart"
            queue_follow_up(restarted_draft)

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
        if child is not None:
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
