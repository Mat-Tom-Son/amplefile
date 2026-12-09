#!/usr/bin/env python3
"""Drive the AmpleFile Agent on an isolated display and session bus."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import resource
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import uuid

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "worker-chat"))
from x11 import Display, WindowAttributes


def until(check, description, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if result := check():
            return result
        time.sleep(.06)
    raise AssertionError(f"Timed out waiting for {description}")


def private_display():
    display = os.environ["DISPLAY"].split(".")[0].encode()
    for path in Path("/proc").glob("[0-9]*/cmdline"):
        try:
            command = path.read_bytes().split(b"\0")
        except OSError:
            continue
        if command[0].endswith(b"Xvfb") and display in command:
            return True
    return False


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("side", choices=["release", "native"])
    parser.add_argument("output", type=Path)
    parser.add_argument("--build", type=Path, default=Path("target/debug"))
    parser.add_argument("--ocr", type=Path, help="Tesseract executable for the visual menu and overlay checks")
    parser.add_argument("--through-drops", action="store_true",
                        help="Run the native geometry, draft, and drop checks")
    options = parser.parse_args()
    assert os.environ.get("DBUS_SESSION_BUS_ADDRESS") and private_display(), "Use private Xvfb and D-Bus"
    release = options.side == "release"
    if release and options.through_drops:
        parser.error("--through-drops needs the native driver")
    desktop = Path("/opt/AmpleFile/amplefile-desktop") if release else options.build.resolve() / "amplefile-desktop"
    output = options.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    scratch = Path(tempfile.mkdtemp(prefix=f"{options.side}-", dir=output))
    for folder in ("home", "config", "data", "cache", "runtime", "state/native-window"):
        (scratch / folder).mkdir(parents=True, mode=0o700)
    state = scratch / "state"
    (state / "native-window/tour-done.json").write_text("true\n")
    folder = scratch / "home" / "Agent Observation"
    folder.mkdir()
    if not release:
        programs = scratch / "bin"
        programs.mkdir()
        shutil.copy(Path(__file__).resolve().parent.parent / "worker-chat/pi-fixture.py", programs / "pi")
        (programs / "pi").chmod(0o700)
        logs = state / "management/.amplefile/conversations"
        logs.mkdir(parents=True)
        for chat, title, date in [
            ("conversation-agenda", "Project Agenda", "2026-11-25T16:00:00Z"),
            ("conversation-shopping", "Shopping List", "2026-11-24T16:00:00Z"),
        ]:
            (logs / f"{chat}.jsonl").write_text("\n".join(map(json.dumps, [
                {"id": f"{chat}-first", "role": "user", "content": title, "createdAt": date},
                {"id": f"{chat}-title", "role": "system", "kind": "conversation_title",
                 "content": title, "createdAt": date},
            ])) + "\n")

    env = dict(os.environ, HOME=str(scratch / "home"), XDG_CONFIG_HOME=str(scratch / "config"),
               XDG_DATA_HOME=str(scratch / "data"), XDG_CACHE_HOME=str(scratch / "cache"),
               XDG_RUNTIME_DIR=str(scratch / "runtime"), AMPLEFILE_DESKTOP_STATE_DIR=str(state),
               AMPLEFILE_STATE_DIR=str(state), AMPLEFILE_CLI_STATE_DIR=str(state),
               AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1", XDG_SESSION_TYPE="x11",
               PATH=f"{scratch / 'bin'}:/usr/bin:/bin", GSETTINGS_BACKEND="memory",
               PI_CODING_AGENT_DIR=str(scratch / "pi"))
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("WAYLAND_SOCKET", None)
    drag_source = None
    retry_process = None
    retry_desktop = None
    retry_env = None
    flags = ["--ozone-platform=x11", "--disable-gpu", "--force-dark-mode",
             "--password-store=basic", "--disable-gpu-sandbox"] if release else []
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    accessibility_processes = []
    if not release:
        # Fedora's dbus-broker can return an empty abstract accessibility
        # address in a headless session. Use a separate, private registry bus.
        address = f"unix:abstract=amplefile-parity-atspi-{uuid.uuid4()}"
        env["AT_SPI_BUS_ADDRESS"] = address
        for key in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME",
                    "XDG_RUNTIME_DIR", "GSETTINGS_BACKEND", "AT_SPI_BUS_ADDRESS"):
            os.environ[key] = env[key]
        with (scratch / "accessibility.log").open("w") as log:
            accessibility_processes.append(subprocess.Popen([
                "dbus-daemon", "--session", "--nofork", f"--address={address}",
            ], env=env, stdout=log, stderr=log))
            until(lambda: subprocess.run([
                "gdbus", "call", "--address", address, "--dest", "org.freedesktop.DBus",
                "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.ListNames",
            ], env=env, capture_output=True, check=False, timeout=3).returncode == 0,
                  "the private accessibility bus")
            accessibility_processes.append(subprocess.Popen([
                "/usr/libexec/at-spi2-registryd",
            ], env=dict(env, DBUS_SESSION_BUS_ADDRESS=address), stdout=log, stderr=log))
            accessibility_processes.append(subprocess.Popen([
                "/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1",
            ], env=env, stdout=log, stderr=log))
        time.sleep(.5)
        import gi
        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi, GLib

        agent_controls = False
        agent_pid = None

        def accessibility_nodes(scope=None):
            root = Atspi.get_desktop(0) if scope is None else scope
            root.clear_cache()
            todo = [root]
            visited = 0
            while todo and visited < 1000:
                node = todo.pop()
                visited += 1
                try:
                    if node.get_role() == Atspi.Role.APPLICATION:
                        node.clear_cache()
                    yield node
                    todo.extend(child for i in range(node.get_child_count())
                                if (child := node.get_child_at_index(i)) is not None)
                except GLib.Error:
                    continue

        def find_accessible(label, actionable=False, role=None, scope=None, pid=None):
            for node in accessibility_nodes(scope):
                try:
                    if (node.get_name() == label
                            and (role is None or node.get_role() == role)
                            and (pid is None or node.get_process_id() == pid)
                            and (not actionable or node.get_action_iface() is not None)):
                        return node
                except GLib.Error:
                    continue
            return None

        def find_control(label, actionable=False, role=None):
            scope = None
            if agent_controls:
                scope = find_accessible("AmpleFile Agent", role=Atspi.Role.FRAME, pid=agent_pid)
                if scope is None:
                    return None
            return find_accessible(label, actionable, role=role, scope=scope)

        def accessible(label, actionable=False, role=None):
            return until(lambda: find_control(label, actionable, role), f"AT-SPI control {label!r}")

        def text_value(label):
            text = accessible(label).get_text_iface()
            assert text is not None, label
            return Atspi.Text.get_text(text, 0, Atspi.Text.get_character_count(text))

        def activate(label):
            control = accessible(label, actionable=True)
            action = control.get_action_iface()
            assert action.do_action(0), label

    with (scratch / "app.log").open("w") as log:
        child = subprocess.Popen([desktop, *flags, folder], env=env, stdout=log, stderr=log, start_new_session=True)
    x11 = Display()
    checks = {}

    def cli_act(*args):
        cli = options.build.resolve() / "amplefile"
        result = subprocess.run([cli, *args, "--request-id", str(uuid.uuid4()), "--json"],
                                env=env, capture_output=True, text=True, timeout=12)
        assert result.returncode == 0, result.stdout + result.stderr
        return json.loads(result.stdout)["data"]

    def engine_pid():
        # Match only the Engine this journey launched for its disposable profile.
        for entry in Path("/proc").glob("[0-9]*/cmdline"):
            try:
                invocation = entry.read_bytes().split(b"\0")
                if invocation == [os.fsencode(desktop.with_name("amplefile-engine")),
                                  b"--desktop-state-root", os.fsencode(state), b""]:
                    return int(entry.parent.name)
            except OSError:
                continue
        return None

    def popover_receipt(command, chat):
        journal = state / "cli/receipts/act.jsonl"
        rows = (json.loads(line) for line in journal.read_text().splitlines())
        return next((row for row in rows if row["command"] == command and row["outcome"] == "ok"
                     and row["surface"] == "popover" and row.get("conversationId") == chat), None)

    def attrs(window):
        result = WindowAttributes()
        x11.attributes(x11.display, window, ctypes.byref(result))
        return result

    def agent_window():
        root, parent, count = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_uint()
        children = ctypes.POINTER(ctypes.c_ulong)()
        x11.tree(x11.display, x11.root, ctypes.byref(root), ctypes.byref(parent),
                 ctypes.byref(children), ctypes.byref(count))
        try:
            return next((w for w in children[:count.value]
                         if (a := attrs(w)).map_state == 2 and (a.width, a.height) == (400, 560)), None)
        finally:
            if children:
                x11.free(children)

    def capture(window, name, popup=False):
        if popup:
            frame = attrs(window)
            args = ["-window", "root", "-crop", f"{frame.width}x{frame.height}+{frame.x}+{frame.y}", "+repage"]
        else:
            args = ["-window", str(window)]
        subprocess.run(["import", *args, str(output / f"{options.side}-{name}.png")],
                       check=True, timeout=8, env=env)

    def ocr(name):
        result = subprocess.run([options.ocr.resolve(), output / f"{options.side}-{name}.png",
                                 "stdout", "--psm", "11", "tsv"],
                                check=True, capture_output=True, text=True, timeout=8)
        words = []
        for line in result.stdout.splitlines():
            fields = line.split("\t", 11)
            if len(fields) == 12 and fields[0] == "5":
                x, y, width, height = map(int, fields[6:10])
                words.append((fields[11], x + width // 2, y + height // 2))
        return words

    def click(window, x, y):
        frame = attrs(window)
        x11.click(frame.x + x, frame.y + y)

    def taskbar_hints(window):
        hints = subprocess.check_output(["xprop", "-id", hex(window), "_NET_WM_STATE"], env=env, text=True)
        return "_NET_WM_STATE_SKIP_TASKBAR" in hints and "_NET_WM_STATE_SKIP_PAGER" in hints

    def show(main_window):
        x11.focus(main_window)
        time.sleep(.2)
        x11.key("Control_L+j")
        window = until(agent_window, "the 400×560 popover")
        if not release:
            until(lambda: taskbar_hints(window), "the asynchronously applied X11 taskbar hints")
        return window

    def stop_desktop(process, executable, profile_env, native):
        def quit_native():
            try:
                subprocess.run([executable, "--quit"], env=profile_env,
                               capture_output=True, check=False, timeout=10)
            except subprocess.TimeoutExpired:
                pass

        if native:
            quit_native()
            try:
                process.wait(timeout=6)
            except subprocess.TimeoutExpired:
                pass
        if process.poll() is None:
            os.killpg(process.pid, signal.SIGTERM)
            try:
                process.wait(timeout=6)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
        # The first Quit can reach the UI while its Engine is already
        # backgrounded. With the owner exited, Quit reaches the host directly.
        if native:
            quit_native()

    try:
        main_window = until(lambda: x11.client(None, (800, 600)), "the file manager")
        if not release:
            until(lambda: (state / "native-host/cli-session").exists(), "the native host")
            research = scratch / "home" / "Research"
            research.mkdir()
            registered = cli_act("connected-folders", "register", "--path", str(research))["connectedFolder"]["id"]
            (research / ".amplefile/role.json").write_text(json.dumps({
                "version": 1, "purpose": "Collect the source documents.",
            }))
            seen = cli_act("agent", "overview")["seen"]
        if not release:
            x11.focus(main_window)
            activate("File")
            file_menu = until(lambda: find_accessible("File", role=Atspi.Role.MENU), "File menu")
            until(lambda: find_accessible("Refresh", role=Atspi.Role.MENU_ITEM, scope=file_menu),
                  "Refresh in the File menu")
            x11.key("Escape")
            activate("View")
            view = until(lambda: find_accessible("View", role=Atspi.Role.MENU), "View menu")
            toggle = until(
                lambda: find_accessible("Toggle AmpleFile Agent", role=Atspi.Role.MENU_ITEM, scope=view),
                "Toggle AmpleFile Agent in the View menu",
            )
            capture(main_window, "view-menu", popup=True)
            assert toggle.get_index_in_parent() == 0, "Toggle AmpleFile Agent is the first View item"
            assert toggle.get_action_iface().do_action(0)
            via_menu = until(agent_window, "the View menu command opening the Agent")
            x11.focus(via_menu)
            x11.key("Control_L+j")
            until(lambda: not agent_window(), "Ctrl+J closing the Agent opened from View")
            checks["viewMenuToggleFirst"] = True
        agent_controls = True
        agent_pid = child.pid
        window = show(main_window)
        x11.focus(window)
        time.sleep(.5)
        capture(window, "chat")
        a, main = attrs(window), attrs(main_window)
        checks["geometry"] = [a.x, a.y, a.width, a.height]
        assert abs((a.x + a.width) - (main.x + main.width - 12)) <= 16, checks
        assert abs(a.y - (main.y + 46)) <= 3, checks
        if not release:
            checks["taskbarHints"] = True

        x11.key("Control_L+j")
        until(lambda: not agent_window(), "Ctrl+J dismissal")
        checks["toggle"] = True
        window = show(main_window)
        x11.focus(window)
        time.sleep(.2)
        x11.key("Escape")
        until(lambda: not agent_window(), "Escape dismissal")
        checks["escape"] = True
        window = show(main_window)
        x11.focus(window)
        time.sleep(.25)
        x11.focus(main_window)
        until(lambda: not agent_window(), "focus loss dismissal")
        checks["blur"] = True

        time.sleep(.6)
        window = show(main_window)
        x11.focus(window)
        time.sleep(.3)
        if release:
            click(window, 346, 21)
        else:
            activate("Chats")
        time.sleep(.2)
        capture(window, "chats")
        if not release:
            x11.type("shopping")
            time.sleep(.25)
            capture(window, "filtered")
            activate("Shopping List")
            selected = state / "native-window/agent-chat.json"
            until(lambda: json.loads(selected.read_text()) == "conversation-shopping", "AT-SPI saved Chat selection")
            checks["accessibleSavedChat"] = True
            x11.type("draft about groceries")
            activate("Chats")
            accessible("Shopping List · Draft")
            checks["savedChatDraftStatus"] = True
            x11.type("shopping")
            time.sleep(.25)
            activate("Actions for Shopping List")
            time.sleep(.2)
            capture(window, "chat-actions")
            activate("Rename")
            time.sleep(.15)
            x11.key("Control_L+a", "BackSpace")
            def save_disabled():
                save = find_control("Save", role=Atspi.Role.PUSH_BUTTON)
                return save is not None and not save.get_state_set().contains(Atspi.StateType.ENABLED)

            until(save_disabled, "Save disabled with an empty title")
            x11.key("Return")
            assert text_value("Chat Title") == ""
            assert popover_receipt("agent.chat.rename", "conversation-shopping") is None
            x11.type("new shopping title")
            x11.focus(main_window)
            until(lambda: not agent_window(), "dismissal while editing a title")
            window = show(main_window)
            x11.focus(window)
            assert text_value("Search Chats") == "shopping"
            assert text_value("Chat Title") == "new shopping title"
            checks["historyEditorSurvivesDismissal"] = True
            x11.key("Return")
            transcript = logs / "conversation-shopping.jsonl"
            until(lambda: "new shopping title" in transcript.read_text(), "the persisted Chat rename")
            rename_receipt = until(lambda: popover_receipt("agent.chat.rename", "conversation-shopping"),
                                   "a successful rename receipt")
            assert rename_receipt["undoRef"] == {"kind": "chat-title", "value": "Shopping List"}, rename_receipt
            checks["rename"] = True
            checks["renameReceipt"] = True
            checks["emptyTitleCannotSave"] = True
            activate("Actions for new shopping title")
            activate("Delete Chat")
            until(lambda: not transcript.exists(), "Chat moved to Recently Deleted")
            manifests = list((state / "recently-deleted/entries").glob("*/manifest.json"))
            assert len(manifests) == 1
            manifest = json.loads(manifests[0].read_text())
            assert manifest["reason"] == "agent.chat.delete", manifest
            deletion = until(lambda: popover_receipt("agent.chat.delete", "conversation-shopping"),
                             "a successful delete receipt")
            assert deletion["undoRef"] == {"kind": "recently-deleted-entry", "value": manifest["id"]}, deletion
            checks["deleteReceipt"] = True
            cli_act("recently-deleted", "restore", "--entry", manifest["id"])
            assert "new shopping title" in transcript.read_text()
            checks["deleteAndRestore"] = True
            x11.key("Control_L+a")
            x11.type("missing")
            time.sleep(.25)
            capture(window, "no-match")
            if (output / "native-filtered.png").read_bytes() == (output / "native-no-match.png").read_bytes():
                raise AssertionError("Matching and no-match states rendered the same")
            x11.key("Escape")
            accessible("Search Chats")
            x11.key("Escape")
            accessible("Chats")
            assert agent_window(), "Escape should return to the Chat first"
            activate("New Chat")
            checks["accessibleNewChat"] = True
            time.sleep(.2)
            capture(window, "new-chat")
            x11.type("saved draft")
            x11.key("Escape")
            until(lambda: not agent_window(), "dismissal after writing a draft")
            draft_files = state / "native-window/chat-drafts"
            until(lambda: draft_files.exists() and any("saved draft" in path.read_text() for path in draft_files.iterdir()),
                  "the saved Agent draft")
            window = show(main_window)
            x11.focus(window)
            time.sleep(.3)
            capture(window, "restored-draft")
            assert text_value("Message the AmpleFile Agent") == "saved draft"
            checks["draftPersisted"] = True
            # Stage a clipboard URL and a real Xdnd URI without sending either.
            # Start the source before focusing the Agent so it cannot dismiss it.
            reference = folder / "Attachment fixture.txt"
            reference.write_text("This file remains in its original folder.\n")
            reference_folder = folder / "Attachment folder"
            reference_folder.mkdir()
            with (scratch / "drag-source.log").open("w") as log:
                drag_source = subprocess.Popen([
                    sys.executable, str(Path(__file__).with_name("drag-source.py")),
                    str(reference), str(reference_folder),
                ], env=env, stdout=log, stderr=log)
            source = until(lambda: x11.client("Agent Drop Fixture", (100, 40)), "the Xdnd source")
            if not agent_window():
                window = show(main_window)
            x11.focus(window)
            time.sleep(.35)
            frame = attrs(window)
            click(window, 130, 509)
            x11.key("Control_L+a", "BackSpace", "Control_L+v")
            activate("Remove https://example.test/agent-reference")
            checks["loneLinkAsChip"] = True
            source_frame = attrs(source)
            x11.move(source_frame.x + 70, source_frame.y + 32)
            x11.mouse(x11.display, 1, 1, 0)
            x11.sync(x11.display, 0)
            x11.move(source_frame.x + 90, source_frame.y + 34)
            time.sleep(.2)
            x11.move(frame.x + 115, frame.y + 240)
            time.sleep(.45)
            x11.move(frame.x + 130, frame.y + 245)
            time.sleep(.35)
            capture(window, "drop-overlay")
            assert accessible("Drop to Add. Files, folders, or links").get_role_name() == "status bar"
            checks["accessibleDropOverlay"] = True
            if options.ocr:
                words = " ".join(word[0] for word in ocr("drop-overlay"))
                assert "Drop to Add" in words and "Files, folders, or links" in words, words
                checks["dropOverlayCopy"] = True
            x11.mouse(x11.display, 1, 0, 0)
            x11.sync(x11.display, 0)
            activate("Remove Attachment fixture.txt")
            activate("Remove Attachment folder")
            assert reference_folder.is_dir()
            assert reference.read_text() == "This file remains in its original folder.\n"
            checks["fileDroppedAsReference"] = True
            checks["folderDroppedAsReference"] = True
            if options.through_drops:
                (output / "native-drops.json").write_text(json.dumps(checks, indent=2) + "\n")
                print(json.dumps(checks))
                return
            x11.type("@res")
            time.sleep(.35)
            capture(window, "worker-mention")
            x11.key("Return")
            until(lambda: text_value("Message the AmpleFile Agent") == "@Research ",
                  "the selected Worker mention in the draft")
            x11.type("gather")
            mention_message = "@Research gather"
            until(lambda: text_value("Message the AmpleFile Agent") == mention_message,
                  "the complete Worker mention message before sending")
            x11.key("Return")
            draft_id = json.loads((state / "native-window/agent-chat.json").read_text())
            agent_log = logs / f"{draft_id}.jsonl"

            def agent_messages():
                return [json.loads(line) for line in agent_log.read_text().splitlines()] if agent_log.exists() else []

            def accepted_mention():
                journal = state / "cli/receipts/act.jsonl"
                rows = [json.loads(line) for line in journal.read_text().splitlines()]
                accepted = next((row for row in rows if row.get("command") == "agent.send"
                                 and row.get("surface") == "popover"
                                 and row.get("outcome") == "accepted"), None)
                if accepted is None:
                    return None
                problems = [row for row in rows if row["requestId"] == accepted["requestId"]
                            and row["outcome"] not in ("accepted", "ok")]
                assert not problems, problems
                return accepted

            admission = until(accepted_mention, "the issued Worker mention admitted by the Engine")

            def persisted_mention():
                accepted_mention()
                return any(row.get("id") == admission["requestId"] + "-user"
                           and row.get("addressedConnectedFolderIds") == [registered]
                           and row.get("content") == mention_message for row in agent_messages())

            until(persisted_mention, "the exact persisted Agent message with a host-resolved Worker id",
                  timeout=45)
            until(lambda: any(row.get("role") == "assistant" for row in agent_messages()), "the fixture reply")
            checks["workerMentionDelivered"] = True

            # Hold this profile's Engine so the dismissal cannot race admission.
            x11.type("send and dismiss fixture waiting")
            daemon = until(engine_pid, "the disposable profile's Engine process")
            engine = os.pidfd_open(daemon)
            try:
                signal.pidfd_send_signal(engine, signal.SIGSTOP)
                try:
                    x11.key("Return")
                    until(lambda: not find_control("New Chat", actionable=True), "New Chat disabled during the send")
                    assert text_value("Message the AmpleFile Agent") == ""
                    x11.key("Control_L+n")
                    assert json.loads((state / "native-window/agent-chat.json").read_text()) == draft_id
                    assert not any(row.get("content") == "send and dismiss fixture waiting" for row in agent_messages())
                    x11.focus(main_window)
                    until(lambda: not agent_window(), "dismissal before the Engine accepts the message")
                finally:
                    signal.pidfd_send_signal(engine, signal.SIGCONT)
            finally:
                os.close(engine)
            checks["noNewChatDuringSend"] = True
            window = show(main_window)
            x11.focus(window)
            accessible("send and dismiss fixture waiting", role=Atspi.Role.PARAGRAPH)
            assert text_value("Message the AmpleFile Agent") == ""
            submitted = [row for row in agent_messages()
                         if row.get("role") == "user" and row.get("content") == "send and dismiss fixture waiting"]
            assert len(submitted) == 1, submitted
            x11.key("Return")
            assert len([row for row in agent_messages() if row.get("content") == "send and dismiss fixture waiting"]) == 1
            checks["sentDraftCannotReplay"] = True
            calls = scratch / "home/peer/calls.jsonl"
            until(lambda: calls.exists() and "fixture waiting" in calls.read_text(), "a running turn")
            time.sleep(.4)
            x11.key("Control_L+v")
            accessible("Remove https://example.test/agent-reference")
            x11.type("steer this reply")
            x11.key("Return")
            assert text_value("Message the AmpleFile Agent") == "steer this reply"
            assert not any(row.get("delivery") == "steer" for row in agent_messages())
            activate("Remove https://example.test/agent-reference")
            until(lambda: not find_control("Remove https://example.test/agent-reference"),
                  "the reference chip removed")
            composer = accessible("Message the AmpleFile Agent")
            assert composer.get_component_iface().grab_focus()
            until(lambda: Atspi.StateType.FOCUSED in
                  accessible("Message the AmpleFile Agent").get_state_set().get_states(),
                  "the composer regaining focus")
            x11.key("Return")
            until(lambda: any(row.get("delivery") == "steer" and row.get("content") == "steer this reply"
                              for row in agent_messages()), "the saved live steer")
            checks["agentSteering"] = True
            steered_task = next(row["turnId"] for row in agent_messages()
                                if row.get("delivery") == "steer" and row.get("content") == "steer this reply")
            until(lambda: cli_act("agent", "status", "--task", steered_task)["waitState"] == "settled",
                  "the steered turn finishing")
            assert cli_act("agent", "overview")["seen"] == seen, "The popover advanced an overview marker"
            checks["overviewMarkersUnchanged"] = True
            trail = cli_act("agent", "send", "--conversation", draft_id, "--message", "fixture waiting",
                            "--attach", str(reference))
            parent = trail["taskId"]
            cli_act("files", "add", "--connected-folder", registered, "--from", str(reference),
                    "--parent-task", parent)
            delegated = cli_act("chat", "send", "--connected-folder", registered, "--new",
                                "--message", "Review the copy", "--parent-task", parent)
            assert (research / reference.name).read_bytes() == reference.read_bytes()
            x11.key("Control_L+n")
            until(lambda: json.loads((state / "native-window/agent-chat.json").read_text()) != draft_id,
                  "Ctrl+N selecting a different Agent Chat")
            time.sleep(.35)
            capture(window, "background-work")
            click(window, 210, 62)
            until(lambda: json.loads((state / "native-window/agent-chat.json").read_text()) == draft_id,
                  "the background-work strip reopening the running Chat")
            checks["backgroundWorkNavigation"] = True
            # The parent is still working, so the stop button is the normal
            # popover control and the recorded child has time to settle.
            child_status = until(lambda: (
                row if (row := cli_act("chat", "status", "--connected-folder", registered,
                                       "--task", delegated["taskId"]))["waitState"] == "settled" else None
            ), "the delegated Worker outcome")
            assert child_status["task"]["state"] == "succeeded", child_status
            x11.key("Control_L+period")
            stopped = until(lambda: (
                row if (row := cli_act("agent", "status", "--task", parent))["waitState"] == "settled" else None
            ), "the stopped Agent request and its placements")
            assert stopped["dispositions"][0]["status"] == "placed", stopped
            receipt_log = state / "cli/receipts/act.jsonl"
            receipts = [json.loads(line) for line in receipt_log.read_text().splitlines()]
            assert any(row.get("command") == "agent.stop" and row.get("surface") == "popover"
                       for row in receipts)
            time.sleep(.45)
            capture(window, "work-trail")
            placement = accessible("Copied Attachment fixture.txt to Research")
            delegated_row = accessible("Research, Finished", role=Atspi.Role.LABEL)
            assert accessible("Files and Connected Folders").get_index_in_parent() < placement.get_index_in_parent()
            assert placement.get_index_in_parent() < delegated_row.get_index_in_parent()
            checks["delegationAndPlacement"] = True
            pending = cli_act("agent", "send", "--conversation", "conversation-agenda",
                              "--message", "Choose a draft fixture waiting")
            cli_act("agent", "ask", "--task", pending["taskId"], "--question", "Which draft should I use?")
            until(lambda: cli_act("agent", "status", "--task", pending["taskId"])["waitState"] == "waiting",
                  "the durable question")
            activate("Chats")
            accessible("Project Agenda · Needs Your Answer")
            assert not find_control("Project Agenda · New Reply")
            checks["needsYourAnswerStatus"] = True
            cli_act("agent", "stop", "--task", pending["taskId"])
            # Run the same desktop with a temporarily absent sibling Engine.
            subprocess.run([desktop, "--quit"], env=env, capture_output=True, check=True, timeout=10)
            child.wait(timeout=12)
            retry_dir = scratch / "retry-bin"
            retry_dir.mkdir()
            retry_desktop = retry_dir / "amplefile-desktop"
            os.link(desktop, retry_desktop)
            retry_state = str(scratch / "retry-state")
            retry_env = dict(env, AMPLEFILE_DESKTOP_STATE_DIR=retry_state,
                             AMPLEFILE_STATE_DIR=retry_state, AMPLEFILE_CLI_STATE_DIR=retry_state)
            with (scratch / "retry.log").open("w") as log:
                retry_process = subprocess.Popen([retry_desktop, "--agent"], env=retry_env,
                                                 stdout=log, stderr=log, start_new_session=True)
            agent_pid = retry_process.pid
            window = until(agent_window, "the Agent launched with its Engine absent")
            x11.focus(window)
            try:
                accessible("Try Again")
            except AssertionError:
                capture(window, "unavailable-failure")
                print("Reopened Agent accessibility tree:", flush=True)
                for node in accessibility_nodes():
                    try:
                        print(node.get_process_id(), node.get_role_name(), node.get_name(), flush=True)
                    except GLib.Error:
                        continue
                raise
            time.sleep(.4)
            capture(window, "unavailable")
            os.link(desktop.with_name("amplefile-engine"), retry_dir / "amplefile-engine")
            activate("Try Again")
            accessible("Message the AmpleFile Agent")
            checks["unavailableAndRetry"] = True

            # Exercise GPUI's last-window exit with an accepted turn still running.
            active_state = Path(retry_state)
            pointer_properties = [
                ("_NET_CURRENT_DESKTOP", "0"),
                ("_NET_WORKAREA", "0, 0, 1280, 860"),
            ]
            for name, value in pointer_properties:
                subprocess.run(["xprop", "-root", "-f", name, "32c", "-set", name, value],
                               env=retry_env, check=True, timeout=5)
            isolated_message = "popover only fixture waiting"
            field = accessible("Message the AmpleFile Agent").get_editable_text_iface()
            assert field is not None and Atspi.EditableText.set_text_contents(field, isolated_message)
            until(lambda: text_value("Message the AmpleFile Agent") == isolated_message,
                  "the exact popover-only draft")
            isolated_chat = json.loads((active_state / "native-window/agent-chat.json").read_text())
            isolated_log = active_state / f"management/.amplefile/conversations/{isolated_chat}.jsonl"

            def isolated_messages():
                return [json.loads(line) for line in isolated_log.read_text().splitlines()] if isolated_log.exists() else []

            activate("Send Message")
            until(lambda: isolated_message in calls.read_text(), "the popover-only turn running")
            assert not any(row["role"] == "assistant" for row in isolated_messages())
            x11.key("Control_L+j")
            retry_process.wait(timeout=12)
            until(lambda: not agent_window(), "the popover-only window closing")
            preferences = active_state / "desktop-preferences.json"
            assert not (preferences.exists() and json.loads(preferences.read_text()).get("trayNoticeShown"))
            (calls.parent / "settle").touch()
            until(lambda: any(row["role"] == "assistant" and row["content"] == "The first reply is finished."
                              for row in isolated_messages()), "the saved reply after the only window closes")

            # Retain the same pending batch a dismissal can write before the
            # read-only validation finishes and verify it resumes on reopen.
            saved_popup = active_state / "native-window/agent-popover.json"
            snapshot = json.loads(saved_popup.read_text())
            snapshot["references"] = [{"id": str(uuid.uuid4()), "chat": isolated_chat, "items": [str(reference)]}]
            saved_popup.write_text(json.dumps(snapshot))
            with (scratch / "retry.log").open("a") as log:
                retry_process = subprocess.Popen([retry_desktop, "--agent"], env=retry_env,
                                                 stdout=log, stderr=log, start_new_session=True)
            agent_pid = retry_process.pid
            window = until(agent_window, "the popover-only session reopening")
            x11.focus(window)
            try:
                accessible("Message the AmpleFile Agent", role=Atspi.Role.ENTRY)
                accessible("The first reply is finished.", role=Atspi.Role.PARAGRAPH)
            except AssertionError:
                capture(window, "popover-only-reopened")
                frame = find_accessible("AmpleFile Agent", role=Atspi.Role.FRAME, pid=agent_pid)
                if frame is not None:
                    nodes = []
                    for node in accessibility_nodes(frame):
                        try:
                            nodes.append((node.get_role_name(), node.get_name()))
                        except GLib.Error:
                            continue
                    (output / "native-popover-only-accessibility.json").write_text(json.dumps(nodes, indent=2))
                raise
            accessible("Remove Attachment fixture.txt")
            checks["pendingReferenceResumes"] = True
            assert text_value("Message the AmpleFile Agent") == ""
            assert len([row for row in isolated_messages() if row["role"] == "user"]) == 1
            frame = attrs(window)
            assert abs(frame.x - 874) <= 2 and frame.y == 294, (frame.x, frame.y)
            checks["popoverOnlyTurnSurvivesDismissal"] = True
            checks["popoverOnlyDoesNotNotify"] = True
            checks["bottomPanelWithoutFileWindow"] = True

        (output / f"{options.side}-checks.json").write_text(json.dumps(checks, indent=2) + "\n")
        print(json.dumps(checks))
    finally:
        stop_desktop(child, desktop, env, not release)
        if retry_process is not None:
            stop_desktop(retry_process, retry_desktop, retry_env, True)
        if drag_source is not None and drag_source.poll() is None:
            drag_source.terminate()
            drag_source.wait(timeout=6)
        for process in reversed(accessibility_processes):
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=6)


if __name__ == "__main__":
    main()
