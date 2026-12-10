"""Drive Settings and its file window with XTest in a disposable X11 session."""
import json
import os
import shutil
from pathlib import Path
import signal
import subprocess
import sys
import time
import uuid

from x11 import attributes, capture, click, focused_window, front, keys, move, title, wait_window, windows

WORK = Path(sys.argv[1])
STATE = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
REPO = Path(sys.argv[3])
PAGES = (
    ("appearance", "Appearance"), ("providers", "AI Providers"), ("models", "AI Models"),
    ("computer-control", "Computer Control"), ("search", "Search"), ("automations", "Automations"),
    ("command-line", "Command Line"), ("file-manager", "File Manager"),
    ("recently-deleted", "Recently Deleted"), ("shortcut-keys", "Shortcut Keys"), ("about", "About"),
)


def settle(check, context, timeout=8):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.1)
    raise AssertionError(context)


def center_pixels():
    return subprocess.check_output([
        "magick", "import", "-window", "root", "-crop", "80x48+600+374", "rgb:-",
    ])


def pages(window, prefix):
    for index, (page, label) in enumerate(PAGES):
        if prefix == "native":
            accessible_control("--activate", "page tab", label)
            accessible_control("--selected", "page tab", label)
        else:
            click(284, 132 + 29 * index)
        time.sleep(0.6)
        capture(window, f"{prefix}-{page}")


def terminate(app, window=None):
    try:
        if app.poll() is None and window is not None and window in dict(windows()):
            front(window)
            keys("Escape", "Control_L+q")
            try:
                app.wait(5)
            except subprocess.TimeoutExpired:
                pass
    finally:
        # Electron may still have children in this group after its main window quits.
        try:
            os.killpg(app.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            app.wait(5)
        except subprocess.TimeoutExpired:
            os.killpg(app.pid, signal.SIGKILL)
            app.wait()


def observe_release():
    with (WORK / "release.log").open("w") as log:
        app = subprocess.Popen(
            [os.environ.get("AMPLEFILE_RELEASE_DESKTOP", "/opt/AmpleFile/amplefile-desktop"),
             "--disable-gpu"],
            start_new_session=True, stdout=log, stderr=subprocess.STDOUT,
        )
        try:
            win = wait_window("AmpleFile")
            front(win, resize=True)
            time.sleep(2)
            click(668, 457)
            keys("Escape", "Control_L+comma")
            time.sleep(0.5)
            pages(win, "release")
            keys("Escape", "Control_L+Shift_L+g")
            time.sleep(0.5)
            capture(win, "release-go-to-folder")
            keys("Escape", "Control_L+comma")
            click(1010, 586)
            keys("Home", "Down", "Return")
            time.sleep(0.5)
            capture(win, "release-appearance-light")
        finally:
            terminate(app, locals().get("win"))


def command(*args):
    result = subprocess.run(
        [REPO / "target/debug/amplefile", *args, "--json"],
        text=True, capture_output=True, timeout=15,
    )
    assert result.returncode == 0, result.stderr or result.stdout
    return json.loads(result.stdout)


def accessible_control(operation, role, name, *args):
    return subprocess.run(
        [sys.executable, REPO / "benchmarks/native/window/activate-control.py", operation, role, name, *args],
        check=True, stdout=subprocess.PIPE, text=True,
    ).stdout

def saved_tabs():
    return json.loads((STATE / "native-window" / "tabs.json").read_text())


def showing(folder):
    try:
        saved = saved_tabs()
    except FileNotFoundError:
        return False
    return bytes(saved["tabs"][saved["active"]]["location"]) == os.fsencode(folder)


def prepare_standard_window():
    preferences = STATE / "native-window"
    preferences.mkdir()
    (preferences / "tour-done.json").write_text("true")
    (preferences / "windows.json").write_text(json.dumps({
        "windows": [{"id": "primary", "bounds": [0, 0, 1280, 800], "maximized": False}],
        "front": "primary",
    }))
    return preferences


def launch(path, wait_for_engine=False):
    with (WORK / "native.log").open("a") as log:
        app = subprocess.Popen(
            [REPO / "target/debug/amplefile-desktop", path], start_new_session=True,
            stdout=log, stderr=subprocess.STDOUT,
        )
    try:
        win = wait_window(pid=app.pid)
        front(win, resize=True)
        if wait_for_engine:
            endpoints = WORK / "runtime" / "amplefile-native"
            settle(lambda: any(path.is_socket() for path in endpoints.glob("*.window.sock")),
                   "The disposable Engine did not publish its interactive socket", timeout=15)
            # An X11 window can be mapped before GPUI submits its first frame.
            # Move the pointer over empty title-bar space to give it input after mapping.
            move(500, 19)
            settle(lambda: any(subprocess.check_output([
                "magick", "import", "-window", str(win), "-crop", "220x38+0+0", "-depth", "8", "rgb:-",
            ])), "The file window never painted", timeout=15)
        time.sleep(1.2)
        return app, win
    except BaseException:
        terminate(app)
        raise


def watch(folder):
    proposal = WORK / "watch.json"
    proposal.write_text(json.dumps({
        "kind": "amplefile.automation", "version": 6, "id": "automation-lane-watch",
        "createdBy": "human", "createdAt": "2025-01-01T00:00:00.000Z",
        "title": "Review New Notes",
        "trigger": {
            "kind": "files-changed", "connectedFolder": folder, "ifMissed": "run",
            "watch": {"kind": "tree", "path": "Inbox", "recursive": True, "extensions": [".md"]},
            "debounceSeconds": 1, "cooldownMinutes": 0,
        },
        "steps": [{"kind": "agent", "id": "note", "message": "Summarize the new notes."}],
    }))
    command("automations", "enable", "--proposal", str(proposal), "--request-id", str(uuid.uuid4()))

    scheduled = WORK / "schedule.json"
    data = json.loads(proposal.read_text())
    data["id"] = "automation-lane-schedule"
    data["title"] = "Scheduled Review"
    data["trigger"] = {"kind": "interval", "intervalMinutes": 1440}
    scheduled.write_text(json.dumps(data))
    command("automations", "enable", "--proposal", str(scheduled), "--request-id", str(uuid.uuid4()))


def enter_path(name):
    field = "Folder or file path"
    keys("Control_L+Shift_L+g")
    accessible_control("--focused", "combo box", field)
    accessible_control("--set-text", "combo box", field, name)
    settle(lambda: accessible_control("--text", "combo box", field) == name,
           f"Could not enter {name}")


def prepare_transfer(scratch):
    incoming, destination = scratch / "z-incoming", scratch / "z-destination"
    incoming.mkdir()
    destination.mkdir()
    for index in range(3):
        (incoming / f"{index}.txt").write_text(f"copy {index}")
        (destination / f"{index}.txt").write_text(f"existing {index}")


def transfer_journey(win, scratch):
    destination = scratch / "z-destination"

    def published(count):
        entries = list(destination.iterdir())
        return len(entries) == count and all(path.is_file() for path in entries)

    def go(location):
        field = "Folder or file path"
        keys("Control_L+Shift_L+g")
        accessible_control("--focused", "combo box", field)
        keys("Control_L+a")
        subprocess.run(["xdotool", "type", "--clearmodifiers", str(location)], check=True)
        settle(lambda: accessible_control("--text", "combo box", field) == str(location),
               f"Could not enter {location.name}")
        keys("Return")
        settle(lambda: showing(location), f"Could not navigate to {location.name}")
        accessible_control("--wait", "list box", f"{location.name} contents")
        accessible_control("--wait", "table row", "0.txt")

    incoming = scratch / "z-incoming"
    go(incoming)
    # Confirm the incoming listing owns the shortcuts. A retained clipboard
    # payload from an earlier journey can otherwise paste unrelated files.
    click(310, 135)
    accessible_control("--focused", "table row", "0.txt")
    keys("Control_L+a", "Control_L+c")
    go(destination)
    accessible_control("--focus", "list box", "z-destination contents")
    file_view = center_pixels()
    keys("Control_L+v")
    time.sleep(0.7)
    capture(win, "native-conflict-first")
    assert len(list(destination.iterdir())) == 3
    keys("Escape")
    assert len(list(destination.iterdir())) == 3, "Stop should leave the destination unchanged"
    keys("Control_L+v")
    time.sleep(0.5)
    keys("Return")
    time.sleep(0.4)
    capture(win, "native-conflict-second")
    assert len(list(destination.iterdir())) == 3, "The first answer must wait for the other conflicts"
    keys("Return", "Return")
    settle(lambda: published(6), "The three Keep Both answers did not copy all files")
    assert sorted(path.read_text() for path in destination.iterdir()) == [
        "copy 0", "copy 1", "copy 2", "existing 0", "existing 1", "existing 2",
    ]
    # Return focus to the file list after the completed transfer's notice.
    accessible_control("--focus", "list box", "z-destination contents")
    keys("Control_L+v")
    checkbox = "Apply to all 3 items with the same name"
    try:
        accessible_control("--wait", "check box", checkbox)
        capture(win, "native-conflict-batch")
        accessible_control("--activate", "check box", checkbox)
        accessible_control("--activate", "push button", "Keep Both")
        capture(win, "native-conflict-batch-answer")
    except subprocess.CalledProcessError:
        capture(win, "native-conflict-apply-to-all-failure")
        raise
    settle(lambda: published(9), "Apply to all did not copy all three files")
    settle(lambda: center_pixels() == file_view, "The copy conflict backdrop did not finish closing")
    assert [(destination / f"{index}.txt").read_text() for index in range(3)] == [
        "existing 0", "existing 1", "existing 2",
    ]
    assert sorted(path.read_text() for path in destination.iterdir()) == [
        "copy 0", "copy 0", "copy 1", "copy 1", "copy 2", "copy 2",
        "existing 0", "existing 1", "existing 2",
    ]
    print("Stop, sequential Keep Both and Apply to all preserved originals", flush=True)


def tab_journey(folder):
    previous_tabs = len(saved_tabs()["tabs"])
    keys("Control_L+t")
    settle(lambda: len(saved_tabs()["tabs"]) == previous_tabs + 1, "The second tab did not open")
    enter_path("Inbox/")
    keys("Return")
    settle(lambda: showing(folder / "Inbox"), "Could not open the second tab at Inbox")
    keys("Control_L+Page_Up")
    settle(lambda: showing(folder), "Ctrl+Page Up did not show the previous tab")
    keys("Control_L+Page_Down")
    settle(lambda: showing(folder / "Inbox"), "Ctrl+Page Down did not show the next tab")
    keys("Control_L+w")
    settle(lambda: showing(folder), "Closing Inbox did not return to Files")


def agent_journey(app, win, folder):
    keys("Control_L+j")
    agent = wait_window("AmpleFile Agent")
    front(agent)
    keys("Control_L+j")
    settle(lambda: agent not in dict(windows()), "Ctrl+J did not hide the Agent")
    front(win)
    keys("Control_L+j")
    agent = wait_window("AmpleFile Agent")
    front(agent)
    capture(agent, "native-agent-before-settings")
    frame = attributes(agent)
    assert frame is not None and (frame.width, frame.height) == (400, 560)
    click(frame.x + 62, frame.y + frame.height - 17)
    settle(lambda: focused_window() == win and len(windows()) == 1,
           "Set Up AI did not raise the Agent's file window")
    time.sleep(0.5)
    capture(win, "native-connect-ai-from-agent")
    keys("Escape", "Control_L+j")
    agent = wait_window("AmpleFile Agent")
    front(agent)
    keys("Control_L+comma")
    settle(lambda: focused_window() == win and len(windows()) == 1,
           "Settings did not raise the Agent's existing file window")
    time.sleep(0.5)
    capture(win, "native-settings-from-agent")
    keys("Escape", "Control_L+j")
    agent = wait_window("AmpleFile Agent")
    front(agent)
    front(win)
    settle(lambda: agent not in dict(windows()), "The Agent did not dismiss on focus loss")
    keys("Control_L+w")
    app.wait(timeout=10)
    with (WORK / "native.log").open("a") as log:
        agent_app = subprocess.Popen(
            [REPO / "target/debug/amplefile-desktop", "--agent"], start_new_session=True,
            stdout=log, stderr=subprocess.STDOUT,
        )
    try:
        agent = wait_window("AmpleFile Agent")
        front(agent)
        settle(lambda: dict(windows()).keys() == {agent}, "The Agent-only launch opened a file window")
        keys("Control_L+comma")
        settle(lambda: len(windows()) == 1 and agent not in dict(windows()) and showing(folder),
               "Settings did not restore the saved folder")
        restored = wait_window("AmpleFile")
        settle(lambda: focused_window() == restored and len(windows()) == 1,
               "Settings did not restore and raise the file window from the Agent")
        time.sleep(0.5)
        capture(restored, "native-settings-from-agent-restored")
        print("Agent Settings focused the existing file window and restored its saved folder after close", flush=True)
    finally:
        terminate(agent_app, locals().get("restored") or locals().get("agent"))


def exercise_native():
    def open_empty_folder_form():
        file_view = center_pixels()

        def opener():
            if center_pixels() != file_view:
                return True
            click(596, 459)
            return False

        settle(opener, "New Folder did not open from the empty folder")

    prefs = prepare_standard_window()
    scratch = WORK / "Files"
    victim = scratch / "A Review Me"
    victim.mkdir(parents=True)
    (victim / "example.txt").write_text("restorable content")
    inbox = scratch / "Inbox"
    inbox.mkdir()
    standard = scratch / "z-standard"
    standard.mkdir()
    for name in ("report.pdf", "script.py", "letter.docx"):
        (scratch / name).write_text("fixture for the file icon")
    prepare_transfer(scratch)
    app, win = launch(scratch, wait_for_engine=True)
    try:
        enter_path("z-standard/")
        capture(win, "native-standard-path-entry")
        keys("Return")
        settle(lambda: showing(standard), "Could not open an ordinary folder")
        open_empty_folder_form()
        time.sleep(0.4)
        capture(win, "native-standard-new-folder")
        keys("Return")
        settle((standard / "untitled folder").is_dir, "Return did not submit Standard New Folder")
        folder = command(
            "connected-folders", "register", "--path", str(scratch), "--request-id", str(uuid.uuid4()),
        )["data"]["connectedFolder"]["id"]
        command(
            "connected-folders", "appearance", "apply", "--connected-folder", folder,
            "--icon", "rocket", "--request-id", str(uuid.uuid4()),
        )
        watch(folder)
    finally:
        terminate(app, win)

    app, win = launch(scratch, wait_for_engine=True)
    try:
        capture(win, "native-file-icons")
        click(310, 135)

        file_view = center_pixels()

        def open_delete():
            if center_pixels() != file_view:
                return True
            keys("Control_L+BackSpace")
            return False

        settle(open_delete, "The Delete confirmation did not paint")
        time.sleep(0.4)
        capture(win, "native-delete")
        assert victim.exists(), "Opening the confirmation deleted the directory"
        keys("Return")
        settle(lambda: center_pixels() == file_view, "Return did not dismiss the Delete confirmation")
        assert victim.exists(), "The default Return should cancel"
        settle(open_delete, "The second Delete confirmation did not paint")
        time.sleep(0.4)
        keys("Tab", "Return")
        settle(lambda: not victim.exists(), "Explicit confirmation did not delete the folder")
        settle(lambda: center_pixels() == file_view, "The Delete backdrop did not finish closing")
        print("Connected Folder delete default-cancel and explicit confirmation passed", flush=True)

        def open_rename():
            if center_pixels() != file_view:
                return True
            # The previous Delete can finish on disk before its refreshed
            # file list is ready for the next selection.
            click(310, 135)
            keys("Return")
            return False

        settle(open_rename, "The Rename dialog did not paint after Delete")
        capture(win, "native-rename")
        keys("w", "a", "t", "c", "h", "e", "d", "Return")
        renamed = scratch / "watched"
        settle(renamed.exists, "Typing in Rename did not replace the selected name")
        settle(lambda: center_pixels() == file_view, "Rename did not close after saving")
        assert not inbox.exists()
        print("Rename selected and replaced the existing name", flush=True)
        renamed.rename(inbox)
        accessible_control("--wait", "table row", "Inbox")

        def open_settings():
            if center_pixels() != file_view:
                return True
            keys("Control_L+comma")
            return False

        settle(open_settings, "Settings did not paint after Rename")
        assert len(windows()) == 1, "Settings created an extra window"
        time.sleep(0.5)
        capture(win, "native-modal-first")

        def tab_state():
            saved = saved_tabs()
            return saved["active"], saved["show_bar"], [tab["location"] for tab in saved["tabs"]]

        before = tab_state()
        assert len(before[2]) == 1, before
        keys("Control_L+t")
        time.sleep(0.5)
        capture(win, "native-modal-after-tab")
        keys("Control_L+comma")
        assert len(windows()) == 1, "A repeated Settings request created a window"
        assert tab_state() == before, "The tab shortcut changed the saved file tabs behind Settings"

        def window_pixels(name):
            return subprocess.check_output([
                "magick", WORK / f"{name}.png", "-depth", "8", "rgb:-"
            ])

        assert window_pixels("native-modal-first") == window_pixels("native-modal-after-tab"), (
            "The tab shortcut changed the file window behind Settings"
        )
        pages(win, "native")
        accessible_control("--activate", "push button", "Icon Credits")
        time.sleep(.35)
        capture(win, "native-icon-credits")
        accessible_control("--activate", "page tab", "Automations")

        def select_automation(title):
            bounds = accessible_control("--bounds", "list item", title)
            x, y, width, height = map(int, bounds.split())
            click(x + width // 2, y + height // 2)
            accessible_control("--selected", "list item", title)
            return x + width, y

        rail_right, _ = select_automation("Scheduled Review")
        time.sleep(0.6)
        capture(win, "native-automation-pointer")
        _, inspector_top = select_automation("Review New Notes")
        keys("Down")
        accessible_control("--selected", "list item", "Scheduled Review")
        time.sleep(0.6)
        capture(win, "native-automation-next")
        keys("Up")
        accessible_control("--selected", "list item", "Review New Notes")
        time.sleep(0.6)
        capture(win, "native-watching")

        def inspector_pixels(name):
            return subprocess.check_output([
                "magick", WORK / f"{name}.png", "-crop",
                f"320x100+{rail_right + 12}+{inspector_top}", "+repage", "rgb:-",
            ])
        scheduled = inspector_pixels("native-automation-pointer")
        assert scheduled == inspector_pixels("native-automation-next"), "Down did not reach the same Automation as pointer selection"
        assert scheduled != inspector_pixels("native-watching"), "Up did not return to the previous Automation"
        inbox.rename(renamed)
        time.sleep(2.5)
        capture(win, "native-watch-error")
        renamed.rename(inbox)
        time.sleep(2.5)
        capture(win, "native-watch-recovered")
        keys("Escape")
        tab_journey(scratch)
        keys("Escape", "Control_L+Shift_L+g")
        time.sleep(0.5)
        capture(win, "native-go-to-folder")
        keys("Escape")
        accessible_control("--wait", "push button", "Go to Folder")
        enter_path("Inbox/")
        time.sleep(0.5)
        capture(win, "native-go-to-folder-resolved")
        accessible_control("--activate", "push button", "Clear")
        keys("Return")
        assert showing(scratch), "Clear opened a destination"
        capture(win, "native-go-to-folder-cleared")
        keys("Shift_L+i", "n", "b", "o", "x", "slash")
        keys("Return")
        time.sleep(0.6)
        capture(win, "native-empty-folder")
        open_empty_folder_form()
        time.sleep(0.4)
        capture(win, "native-new-folder")
        keys("Return")
        assert not list(inbox.iterdir()), "An empty New Folder form created a folder"
        keys("f", "i", "n", "a", "l")
        keys("Return")
        settle(lambda: (inbox / "final").is_dir(), "New Folder did not create the entered name")
        print("New Folder rejected a blank name and created the entered name", flush=True)
        click(63, 242)
        time.sleep(0.5)
        transfer_journey(win, scratch)
        x, y, width, height = map(int, accessible_control("--bounds", "table row", "0.txt").split())
        click(x + width // 2, y + height // 2)
        accessible_control("--focused", "table row", "0.txt")
        keys("Control_L+Alt_L+n")
        accessible_control("--focused", "entry", "Name")
        keys(*(["x"] * 81), delay=.012)
        capture(win, "native-new-connected-folder-limit")
        keys("Return")
        settle(lambda: "x" * 80 in title(win), "The 80-character Connected Folder was not created")
        folders = command("connected-folders", "list")["data"]["connectedFolders"]
        assert any(item["name"] == "x" * 80 for item in folders), folders
        keys("Control_L+bracketleft")
        destination = scratch / "z-destination"
        settle(lambda: showing(destination), "Could not return to the transfer folder")
        print("New Connected Folder capped typing at 80 characters", flush=True)
        agent_journey(app, win, destination)
    finally:
        terminate(app, win)

    (prefs / "appearance.json").write_text('{"mode":"light"}')
    app, win = launch(scratch, wait_for_engine=True)
    try:
        keys("Control_L+comma")
        time.sleep(0.5)
        capture(win, "native-appearance-light")
    finally:
        terminate(app, win)


def exercise_index():
    prepare_standard_window()
    folder = WORK / "Search Fixtures"
    folder.mkdir()
    for i in range(12):
        (folder / f"{i:02}.docx").write_text(f"Searchable fixture {i}")
    app, win = launch(folder, wait_for_engine=True)
    try:
        folder_id = command("connected-folders", "register", "--path", str(folder),
                            "--request-id", str(uuid.uuid4()))["data"]["connectedFolder"]["id"]
    finally:
        terminate(app, win)

    # Scripted processes are used only at the native reader and embedding
    # boundaries. The desktop, index lease, and SQLite writes are real.
    reader = WORK / "reader"
    reader.write_text("""#!/usr/bin/python3
import json, sys, time
text = sys.stdin.read()
time.sleep(.65)
print(json.dumps({"outcome": "read", "passages": [{"text": text, "location": {"kind": "paragraph", "paragraph": 1}}]}))
""")
    embedder = WORK / "embedder"
    embedder.write_text("""#!/usr/bin/python3
import json, sys, time
for line in sys.stdin:
    time.sleep(.65)
    print(json.dumps({"vector": [1.0] + [0.0] * 383}), flush=True)
""")
    for executable in (reader, embedder):
        executable.chmod(0o700)
    (STATE / "smart-search.json").write_text(json.dumps({
        "version": 2, "folders": {folder_id: {"mode": "on", "pictures": False}},
    }))
    os.environ.update(AMPLEFILE_DOCUMENT_READER=str(reader), AMPLEFILE_INDEX_WORKER=str(embedder),
                      AMPLEFILE_INDEX_MODEL=str(WORK / "fixture.gguf"),
                      AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1")

    def work(phase, predicate):
        for path in STATE.glob("state/connected-folders/*/index-progress.json"):
            try:
                snapshot = json.loads(path.read_text())
            except FileNotFoundError:
                continue
            if snapshot["phase"] == phase and predicate(snapshot):
                return True
        return False

    app, win = launch(folder)
    try:
        keys("Control_L+comma")
        accessible_control("--activate", "page tab", "Search")
        settle(lambda: work("readingFiles", lambda s: 0 < s["done"] < s["total"] == 12),
               "The file reader did not report intermediate progress")
        accessible_control("--wait", "progress bar", "Reading Files")
        capture(win, "native-search-progress")
        settle(lambda: work("meaning", lambda s: s["secondsLeft"] is not None),
               "The embedder did not produce an estimate", timeout=20)
        accessible_control("--wait", "progress bar", "Getting Ready for Smart Search")
        capture(win, "native-search-eta")
        settle(lambda: not list(STATE.glob("state/connected-folders/*/index-progress.json")),
               "The finished pass left a progress record")
        accessible_control("--wait", "status", "Search Is Up to Date")
        capture(win, "native-search-finished")
        print("Search read 12 files, reported an embedding estimate, and cleared live work", flush=True)
    finally:
        terminate(app, win)


def exercise_device():
    from x11 import drag, unfocus

    sys.path.insert(0, str(REPO / "benchmarks/native/accessibility"))
    from portal_settings import PortalSettings, GLib

    prefs = prepare_standard_window()
    (prefs / "appearance.json").write_text('{"version":1,"mode":"system","transparency":"opaque"}')
    os.environ["XDG_CURRENT_DESKTOP"] = "GNOME"
    appearance = "org.freedesktop.appearance"
    wm = "org.gnome.desktop.wm.preferences"
    interface = "org.gnome.desktop.interface"
    a11y = "org.gnome.desktop.a11y.interface"
    portal = PortalSettings({
        appearance: {"color-scheme": GLib.Variant("u", 2)},
        wm: {"button-layout": GLib.Variant("s", "close,minimize:")},
        interface: {"font-name": GLib.Variant("s", "Adwaita Sans 11")},
        a11y: {"high-contrast": GLib.Variant("b", False)},
    })
    folder = WORK / "Long List"
    folder.mkdir()
    for i in range(150):
        (folder / f"{i:03}.txt").write_text(f"File {i}")
    for name in ("Match A", "Match B"):
        (folder / name).mkdir()
    app, win = launch(folder)

    def region(x, y, width, height):
        portal.dispatch()
        return subprocess.check_output([
            "magick", "import", "-window", "root", "-crop", f"{width}x{height}+{x}+{y}", "-depth", "8", "rgb:-",
        ])

    try:
        move(500, 19)
        # Close has a diagonal cross at the start of the rail. Minimize has
        # a single horizontal lower stroke in the next 24×24 control.
        try:
            settle(lambda: min(region(46, 20, 12, 6)) < 170
                   and min(region(46, 13, 12, 6)) > 170
                   and min(region(14, 13, 12, 6)) < 170,
                   "The initial portal preference did not place Close and Minimize on the left")
        except AssertionError as error:
            capture(win, "native-gnome-buttons-unexpected")
            colors = [min(region(x, y, 12, 6)) for x, y in [(14, 13), (46, 13), (46, 20)]]
            raise AssertionError(f"{error} ({portal.reads} reads, control ink {colors})") from error
        capture(win, "native-gnome-buttons")
        # The close cross occupies both halves. The minimize stroke sits
        # below the center of the second control.
        assert min(region(14, 13, 12, 6)) < 170, "Close is missing on the left"
        assert min(region(14, 20, 12, 6)) < 170, "Close cross is incomplete"
        assert min(region(46, 13, 12, 6)) > 170, "Minimize has unexpected upper ink"
        assert min(region(46, 20, 12, 6)) < 170, "Minimize is missing after Close"

        def palette_pixels():
            return tuple(region(x, y, 1, 1).hex()
                         for x, y in [(500, 134), (57, 700), (1110, 600)])

        light = ("ffffff", "f1f1f4", "f5f5f7")
        dark = ("1e1e21", "28282c", "19191c")
        assert palette_pixels() == light, palette_pixels()
        portal.change(appearance, "color-scheme", GLib.Variant("u", 1))
        settle(lambda: palette_pixels() == dark, "Original Dark window surfaces differ from the release")
        capture(win, "native-original-dark")
        portal.change(appearance, "color-scheme", GLib.Variant("u", 2))
        settle(lambda: palette_pixels() == light, "Original Light window surfaces differ from the release")

        click(290, 134)
        capture(win, "native-focused-selection")
        ink = region(500, 134, 1, 1).hex()
        assert ink == "0a64d6", f"Focused file selection was #{ink}"
        label = region(275, 124, 45, 18)
        assert (255, 255, 255) in zip(label[0::3], label[1::3], label[2::3]), "Selected text is not white"
        unfocus()
        settle(lambda: region(500, 134, 1, 1).hex() == "e8e8e8",
               "The inactive selection did not use the released grey fill")
        front(win)
        settle(lambda: region(500, 134, 1, 1).hex() == "0a64d6",
               "Refocusing did not restore the active fill")
        before_font = region(275, 124, 65, 18)
        portal.change(interface, "font-name", GLib.Variant("s", "DejaVu Serif 11"))
        settle(lambda: region(275, 124, 65, 18) != before_font,
               "The portal font change did not repaint the file name")
        move(957, 164)
        time.sleep(.2)
        first_rows = region(248, 122, 170, 175)
        drag(957, 164, 957, 650)
        settle(lambda: region(248, 122, 170, 175) != first_rows,
               "Dragging the file scrollbar did not scroll the listing")
        capture(win, "native-file-scrollbar")
        portal.change(wm, "button-layout", GLib.Variant("s", "close:minimize"))
        settle(lambda: min(region(1253, 20, 12, 6)) < 170,
               "The colon did not move Minimize to the right")
        capture(win, "native-gnome-split-buttons")

        keys("Control_L+comma")
        time.sleep(.4)
        before = region(395, 145, 4, 460)
        portal.change(a11y, "high-contrast", GLib.Variant("b", True))
        settle(lambda: region(395, 145, 4, 460) != before,
               "GNOME High Contrast did not repaint the focused window")
        assert focused_window() == win
        capture(win, "native-live-high-contrast")

        move(1075, 160)
        time.sleep(.2)
        original = region(436, 140, 480, 435)
        drag(1075, 195, 1075, 655)
        settle(lambda: region(436, 140, 480, 435) != original,
               "Dragging the Settings scrollbar did not scroll the pane")
        capture(win, "native-settings-scrollbar")
        assert portal.reads == 1, f"Desktop repeated ReadAll {portal.reads} times"
        print("Portal button order, live font and High Contrast, file selection, and both scrollbar drags verified", flush=True)
        keys("Escape")
        portal = portal.restart({appearance: {"color-scheme": GLib.Variant("u", 1)}})
        settle(lambda: palette_pixels()[1:] == dark[1:] and portal.reads == 1,
               "Desktop did not read or apply the replacement portal preferences")
        portal.change(appearance, "color-scheme", GLib.Variant("u", 2))
        settle(lambda: palette_pixels()[1:] == light[1:], "Desktop missed SettingChanged from the replacement portal")
        assert portal.reads == 1, f"Desktop read the replacement portal {portal.reads} times"
        print("Desktop reread and followed the replacement Settings portal", flush=True)
        keys("Control_L+f", "m", "a", "t", "c", "h")
        time.sleep(.6)
        keys("Down", "Down")
        capture(win, "native-search-keyboard")
        keys("Return")
        settle(lambda: showing(folder / "Match B"),
               "Down twice and Return did not open the second search result")
        print("Down and Return opened the second Search result", flush=True)
    finally:
        terminate(app, win)


def exercise_connect():
    prepare_standard_window()
    programs = WORK / "bin"
    programs.mkdir()
    fixture = REPO / "benchmarks/native/product-parity/worker-chat/pi-fixture.py"
    os.environ.update(PATH=f"{programs}:/usr/bin:/bin", AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1",
                      PI_CODING_AGENT_DIR=str(WORK / "pi"))
    folder = WORK / "Model Fixtures"
    folder.mkdir()
    app, win = launch(folder)
    try:
        keys("Control_L+j")
        agent = wait_window("AmpleFile Agent")
        front(agent)
        accessible_control("--activate", "push button", "Choose Model")
        accessible_control("--wait", "heading", "Connect Your AI")
        settle(lambda: focused_window() == win, "The setup dialog did not come forward")
        from x11 import unfocus
        time.sleep(.55)
        subprocess.run(["install", "-m", "0700", fixture, programs / "pi"], check=True)
        unfocus()
        time.sleep(.25)
        front(win)
        time.sleep(1)
        capture(win, "native-ready-ai")
        accessible_control("--activate", "push button", "Use Pi")
        saved = STATE / "engine/harness-choices.json"
        settle(saved.exists, "Connect Your AI did not save a Worker Model")
        assert json.loads(saved.read_text())["default"] == {"id": "pi", "model": "fixture/chat-fixture"}
        time.sleep(.45)
        capture(win, "native-connect-ai-done")
        keys("Return")
        time.sleep(.35)
        capture(win, "native-connect-ai-closed")
        assert (WORK / "native-connect-ai-done.png").read_bytes() != (
            WORK / "native-connect-ai-closed.png").read_bytes()
        print("Connect Your AI saved the ready Pi model and Return accepted Done", flush=True)
    finally:
        terminate(app, win)


if __name__ == "__main__":
    {"release": observe_release, "native": exercise_native, "native-index": exercise_index, "native-device": exercise_device, "native-connect": exercise_connect}[sys.argv[2]]()
