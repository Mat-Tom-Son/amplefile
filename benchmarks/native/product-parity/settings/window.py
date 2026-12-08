"""Drive Settings and its file window with XTest in a disposable X11 session."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time
import uuid

from x11 import capture, click, front, keys, wait_window, windows

WORK = Path(sys.argv[1])
STATE = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
REPO = Path(sys.argv[3])
PAGES = (
    "appearance", "providers", "models", "computer-control", "search",
    "automations", "command-line", "file-manager", "recently-deleted",
    "shortcut-keys", "about",
)


def settle(check, context):
    for _ in range(80):
        if check():
            return
        time.sleep(0.1)
    raise AssertionError(context)


def pages(window, prefix):
    for index, page in enumerate(PAGES):
        click(284, 132 + 29 * index)
        time.sleep(0.6)
        capture(window, f"{prefix}-{page}")


def terminate(app, window=None):
    if app.poll() is not None:
        return
    if window is not None:
        front(window)
        keys("Escape", "Control_L+q")
        try:
            app.wait(5)
            return
        except subprocess.TimeoutExpired:
            pass
    try:
        os.killpg(app.pid, signal.SIGTERM)
        app.wait(5)
    except subprocess.TimeoutExpired:
        os.killpg(app.pid, signal.SIGKILL)
        app.wait()


def observe_release():
    with (WORK / "release.log").open("w") as log:
        app = subprocess.Popen(
            ["/opt/AmpleFile/amplefile-desktop", "--disable-gpu"],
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
        text=True, capture_output=True, check=True, timeout=15,
    )
    return json.loads(result.stdout)


def prepare_standard_window():
    preferences = STATE / "native-window"
    preferences.mkdir()
    (preferences / "tour-done.json").write_text("true")
    (preferences / "windows.json").write_text(json.dumps({
        "windows": [{"id": "primary", "bounds": [0, 0, 1280, 800], "maximized": False}],
        "front": "primary",
    }))
    return preferences


def launch(path):
    with (WORK / "native.log").open("a") as log:
        app = subprocess.Popen(
            [REPO / "target/debug/amplefile-desktop", path], start_new_session=True,
            stdout=log, stderr=subprocess.STDOUT,
        )
    try:
        win = wait_window("AmpleFile")
        front(win)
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


def enter_path(name):
    keys("Control_L+Shift_L+g")
    time.sleep(0.3)
    symbols = {".": "period", "/": "slash", "-": "minus"}
    keys(*(f"Shift_L+{char.lower()}" if char.isupper() else symbols.get(char, char) for char in name))


def prepare_transfer(scratch):
    incoming, destination = scratch / "z-incoming", scratch / "z-destination"
    incoming.mkdir()
    destination.mkdir()
    for index in range(3):
        (incoming / f"{index}.txt").write_text(f"copy {index}")
        (destination / f"{index}.txt").write_text(f"existing {index}")


def transfer_journey(win, scratch):
    destination = scratch / "z-destination"

    def go(name):
        enter_path(name)
        keys("Return")
        time.sleep(0.6)

    go("z-incoming/")
    keys("Control_L+a", "Control_L+c")
    go("../z-destination/")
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
    settle(lambda: len(list(destination.iterdir())) == 6, "The three Keep Both answers did not copy all files")
    assert sorted(path.read_text() for path in destination.iterdir()) == [
        "copy 0", "copy 1", "copy 2", "existing 0", "existing 1", "existing 2",
    ]
    keys("Control_L+v")
    time.sleep(0.6)
    click(414, 440)
    click(724, 479)
    settle(lambda: len(list(destination.iterdir())) == 9, "Apply to all did not copy all three files")
    assert [(destination / f"{index}.txt").read_text() for index in range(3)] == [
        "existing 0", "existing 1", "existing 2",
    ]
    print("Stop, sequential Keep Both and Apply to all preserved originals", flush=True)


def exercise_native():
    prefs = prepare_standard_window()
    scratch = WORK / "Files"
    victim = scratch / "A Review Me"
    victim.mkdir(parents=True)
    (victim / "example.txt").write_text("restorable content")
    inbox = scratch / "Inbox"
    inbox.mkdir()
    for name in ("report.pdf", "script.py", "letter.docx"):
        (scratch / name).write_text("fixture for the file icon")
    prepare_transfer(scratch)
    app, win = launch(scratch)
    try:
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

    app, win = launch(scratch)
    try:
        capture(win, "native-file-icons")
        click(310, 135)
        keys("Delete")
        time.sleep(0.4)
        capture(win, "native-delete")
        assert victim.exists(), "Opening the confirmation deleted the directory"
        keys("Return")
        assert victim.exists(), "The default Return should cancel"
        keys("Delete")
        time.sleep(0.4)
        keys("Tab", "Return")
        settle(lambda: not victim.exists(), "Explicit confirmation did not delete the folder")
        print("Connected Folder delete default-cancel and explicit confirmation passed", flush=True)

        click(310, 135)
        keys("F2")
        time.sleep(0.4)
        capture(win, "native-rename")
        keys("w", "a", "t", "c", "h", "e", "d", "Return")
        renamed = scratch / "watched"
        settle(renamed.exists, "Typing in Rename did not replace the selected name")
        assert not inbox.exists()
        print("Rename selected and replaced the existing name", flush=True)
        renamed.rename(inbox)

        keys("Control_L+comma")
        settle(lambda: len(windows()) == 1, "Settings created an extra window")
        time.sleep(0.5)
        capture(win, "native-modal-first")
        keys("Control_L+t")
        keys("Control_L+comma")
        time.sleep(0.5)
        capture(win, "native-modal-reopened")
        assert len(windows()) == 1, "A repeated Settings request created a window"
        assert (WORK / "native-modal-first.png").read_bytes() == (
            WORK / "native-modal-reopened.png"
        ).read_bytes(), "The tab shortcut changed the file window behind Settings"
        pages(win, "native")
        click(286, 278)
        time.sleep(0.7)
        capture(win, "native-watching")
        inbox.rename(renamed)
        time.sleep(2.5)
        capture(win, "native-watch-error")
        renamed.rename(inbox)
        time.sleep(2.5)
        capture(win, "native-watch-recovered")
        keys("Escape", "Control_L+Shift_L+g")
        time.sleep(0.5)
        capture(win, "native-go-to-folder")
        keys("Escape")
        enter_path("Inbox/")
        time.sleep(0.5)
        capture(win, "native-go-to-folder-resolved")
        keys("Return")
        time.sleep(0.6)
        capture(win, "native-empty-folder")
        click(596, 455)
        settle(lambda: (inbox / "untitled folder").is_dir(), "New Folder did not use the released default name")
        capture(win, "native-new-folder")
        keys("f", "i", "n", "a", "l", "Return")
        settle(lambda: (inbox / "final").is_dir(), "New Folder did not enter Rename")
        print("New Folder created untitled folder and offered Rename", flush=True)
        click(63, 242)
        time.sleep(0.5)
        transfer_journey(win, scratch)
    finally:
        terminate(app, win)

    (prefs / "appearance.json").write_text('{"mode":"light"}')
    app, win = launch(scratch)
    try:
        keys("Control_L+comma")
        time.sleep(0.5)
        capture(win, "native-appearance-light")
    finally:
        terminate(app, win)


if __name__ == "__main__":
    (observe_release if sys.argv[2] == "release" else exercise_native)()
