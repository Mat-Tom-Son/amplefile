"""Exercise a real X11 file window while its Worker holds a turn open."""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "settings"))
from x11 import button, display, focused_window, front, keys, motion, sync, wait_window


def wait_for(read, description):
    until = time.monotonic() + 18
    while time.monotonic() < until:
        value = read()
        if value:
            return value
        time.sleep(0.08)
    raise AssertionError(f"Timed out waiting for {description}")


def type_name(text):
    symbols = {" ": "space", ".": "period", "-": "minus"}
    keys(*(symbols.get(char, char) for char in text))


def click(x, y, which=1):
    motion(display, 0, x, y, 0)
    sync(display, 0)
    time.sleep(0.08)
    button(display, which, 1, 0)
    sync(display, 0)
    time.sleep(0.08)
    button(display, which, 0, 0)
    sync(display, 0)
    time.sleep(0.15)


def drag(source, target):
    x, y = source
    to_x, to_y = target
    motion(display, 0, x, y, 0)
    sync(display, 0)
    time.sleep(0.08)
    button(display, 1, 1, 0)
    sync(display, 0)
    time.sleep(0.08)
    try:
        for point_x, point_y in ((x + 30, y), (to_x + 30, to_y), (to_x, to_y)):
            motion(display, 0, point_x, point_y, 0)
            sync(display, 0)
            time.sleep(0.09)
    finally:
        button(display, 1, 0, 0)
        sync(display, 0)


def saved_acts(profile):
    return [json.loads(line) for line in (profile / "cli/receipts/act.jsonl").read_text().splitlines()]


def accessible(label, role):
    import pyatspi as at
    from gi.repository import GLib
    expected_role = {"button": at.ROLE_PUSH_BUTTON, "entry": at.ROLE_ENTRY,
                     "dialog": at.ROLE_DIALOG, "toggle": at.ROLE_TOGGLE_BUTTON}[role]

    def find():
        todo = [at.Registry.getDesktop(0)]
        while todo:
            item = todo.pop()
            try:
                if item.name == label and item.getRole() == expected_role:
                    item.clearCache()
                    return item
                todo.extend(child for child in item if child is not None)
            except GLib.Error:
                continue

    return wait_for(find, label)


def activate(label, role="button"):
    assert accessible(label, role).queryAction().doAction(0)


def role_editor(cli, work, profile, folder, scope):
    cli("connected-folders", "role", "set", "--connected-folder", scope,
        "--purpose", "summarize notes", "--produces", "Briefs")
    def open_role():
        activate("Customize")
        accessible("Customize Connected Folder", "dialog")
        activate("Edit Role")

    manifest = folder / ".amplefile/connected-folder.json"
    identity = json.loads(manifest.read_text())
    identity["x"] = {"keep": "foreign field"}
    manifest.write_text(json.dumps(identity))
    open_role()
    cli("connected-folders", "role", "set", "--connected-folder", scope, "--purpose", "review notes")
    purpose = accessible("Purpose", "entry")
    assert purpose.queryEditableText().setTextContents("write notes")
    wait_for(lambda: purpose.queryText().getText(0, -1) == "write notes", "the edited Role Purpose")
    activate("Save")
    wait_for(lambda: any(act["command"] == "connected-folders.role.set"
                         and act["surface"] == "main-window" and act["outcome"] == "error"
                         for act in saved_acts(profile)), "the Role's field conflict")
    subprocess.run(["import", "-window", "root", work / "role-conflict.png"], check=True)
    path = folder / ".amplefile/role.json"
    assert json.loads(path.read_text())["purpose"] == "review notes"
    activate("Cancel")
    activate("Close Customize Connected Folder")
    accessible("Settings", "button")
    open_role()
    activate("Remove Produces entry 1")
    activate("Save")
    role = wait_for(lambda: (row if "produces" not in (row := json.loads(path.read_text())) else None),
                    "Produces to clear")
    assert role["purpose"] == "review notes"
    name = accessible(f"Connected Folder name for {folder.name}", "entry")
    assert name.queryComponent().grabFocus()
    assert name.queryEditableText().setTextContents("project notes")
    import pyatspi as at
    def name_ready():
        name.clearCache()
        return (name.getState().contains(at.STATE_FOCUSED)
                and name.queryText().getText(0, -1) == "project notes")
    wait_for(name_ready, "the focused Connected Folder name")
    keys("Return")
    renamed = wait_for(
        lambda: (row if (row := json.loads(manifest.read_text()))["name"] == "project notes" else None),
        "the Connected Folder rename",
    )
    assert renamed["x"] == identity["x"]
    print(json.dumps({"fieldConflict": True, "clearedOnlyProduces": True,
                      "renamePreservedForeignFields": True}))


def answer_in_composer(cli, profile, scope, task):
    asked = cli("chat", "ask", "--connected-folder", scope, "--task", task,
                "--question", "Which delivery format?")
    question_id = asked["question"]["questionId"]
    request_id = asked["request"]["id"]

    def status():
        return cli("chat", "status", "--connected-folder", scope, "--task", task)

    wait_for(lambda: status()["waitState"] == "waiting", "the request to wait for the person")
    # Open the sole sidebar Chat and type into its ordinary composer, below the question card.
    click(80, 395)
    time.sleep(0.7)
    click(1060, 739)
    answer = "send it as a text file"
    type_name(answer)
    keys("Return")

    def continuation():
        records = (profile / "requests/questions.jsonl").read_text().splitlines()
        matches = [row for line in records if (row := json.loads(line))["questionId"] == question_id]
        return matches[-1] if matches and matches[-1]["continuationTaskId"] else None

    question = wait_for(continuation, "the ordinary Chat reply to create a continuation")
    assert question["state"] == "answered"
    assert question["answer"] == answer
    assert question["requestId"] == request_id
    continued = cli("chat", "status", "--connected-folder", scope,
                    "--task", question["continuationTaskId"])
    assert continued["request"]["id"] == request_id
    print(json.dumps({"regularComposer": True, "questionState": question["state"],
                      "sameRequest": True, "continuationTaskIdPresent": True}))


def window_deletions(cli, work, profile, folder, scope, start_worker):
    inbox = folder / "Inbox"
    notes = folder / "notes.txt"
    large, link = folder / "z-large.txt", folder / "z-link"
    large_size = 101 * 1024 * 1024
    inbox.chmod(0o755)
    notes.chmod(0o644)
    outline = inbox / "outline.md"
    outline.write_text("Recover this outline.\n")
    outline.chmod(0o644)
    with large.open("wb") as file:
        file.write(b"Keep these bytes.\n")
        file.truncate(large_size)
    large.chmod(0o600)
    link.symlink_to("notes.txt")
    time.sleep(0.6)
    click(308, 134)
    keys("Shift_L+Down", "Delete")
    time.sleep(0.4)
    keys("Tab", "Return")
    wait_for(lambda: not inbox.exists() and not notes.exists(), "the window's two History deletes")

    wait_for(lambda: any(row["command"] == "files.trash" and row["outcome"] == "ok"
                         for row in saved_acts(profile)), "the completed window deletion")
    history = [row for row in saved_acts(profile) if row["command"] == "files.delete" and row["outcome"] == "ok"]
    assert len(history) == 2
    for row in history:
        looked_up = cli("receipts", "show", "--id", row["requestId"])["receipt"]
        assert looked_up["surface"] == "main-window"
        assert looked_up["connectedFolderId"] == scope
        assert looked_up["undoRef"]["kind"] == "safety-checkpoint"
    assert not cli("recently-deleted", "list")["entries"]
    keys("Control_L+z")
    wait_for(lambda: (inbox / "outline.md").is_file() and notes.is_file(), "Undo of both History deletes")
    assert notes.read_text() == "Original project notes.\n"
    assert (inbox / "outline.md").read_text() == "Recover this outline.\n"

    time.sleep(0.5)
    click(308, 186)
    keys("Shift_L+Down", "Delete")
    wait_for(lambda: not large.exists() and not link.is_symlink(), "the two Recently Deleted moves")
    wait_for(lambda: sum(row["command"] == "files.trash" and row["outcome"] == "ok"
                         for row in saved_acts(profile)) == 2, "both completed window deletions")
    entries = cli("recently-deleted", "list")["entries"]
    assert len(entries) == 2
    for entry in entries:
        row = cli("receipts", "show", "--id", entry["receiptId"])["receipt"]
        assert row["undoRef"] == {"kind": "recently-deleted-entry", "value": entry["id"]}
    task = start_worker()
    restore = next(entry for entry in entries if entry["name"] == large.name)
    result = cli("recently-deleted", "restore", "--entry", restore["id"])
    assert result["restored"]["path"] == large.name
    assert large.stat().st_size == large_size
    assert large.stat().st_mode & 0o777 == 0o600
    with large.open("rb") as file:
        assert file.readline() == b"Keep these bytes.\n"
    assert cli("chat", "status", "--connected-folder", scope, "--task", task)["task"]["state"] == "running"

    keys("Control_L+comma")
    time.sleep(0.6)
    click(284, 364)
    time.sleep(0.6)
    subprocess.run(["import", "-window", "root", work / "settings-delete.png"], check=True)
    click(989, 209)
    time.sleep(0.4)
    subprocess.run(["import", "-window", "root", work / "delete-confirmation.png"], check=True)
    assert len(cli("recently-deleted", "list")["entries"]) == 1
    keys("Tab", "Return")
    wait_for(lambda: not cli("recently-deleted", "list")["entries"], "the confirmed permanent deletion")
    deletion = [row for row in saved_acts(profile) if row["command"].startswith("recently-deleted.")
                and row["outcome"] == "ok"]
    assert [row["command"] for row in deletion].count("recently-deleted.delete-now") == 1
    assert all(row["command"] != "recently-deleted.review" for row in deletion)
    print(json.dumps({"historyRestored": 2, "rowReceipts": 4,
                      "restoredDuringWorker": True, "directDeleteNow": True}))


def run(work, bins, action):
    home, profile, folder, fixtures = (work / name for name in ("home", "profile", "Projects", "bin"))
    for directory in (home, profile, folder, fixtures):
        directory.mkdir()
    preferences = profile / "native-window"
    preferences.mkdir()
    (preferences / "tour-done.json").write_text("true")
    (preferences / "windows.json").write_text(json.dumps({
        "windows": [{"id": "primary", "bounds": [0, 0, 1280, 800], "maximized": False}],
        "front": "primary",
    }))
    peer = Path(__file__).with_name("suggestion-peer.py").resolve() if action == "templates" else (
        bins / "examples/window-smoke"
    )
    (fixtures / "claude").symlink_to(peer)
    source = folder / "notes.txt"
    source.write_text("Original project notes.\n")
    inbox = folder / "Inbox"
    inbox.mkdir()
    env = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(home / "config"),
               XDG_CACHE_HOME=str(home / "cache"), XDG_DATA_HOME=str(home / "data"),
               AMPLEFILE_DESKTOP_STATE_DIR=str(profile), AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1",
               PATH=os.pathsep.join((str(fixtures), "/usr/bin", "/bin")))
    env.pop("WAYLAND_DISPLAY", None)

    def cli(*arguments):
        called = subprocess.run([bins / "amplefile", *arguments, "--json"], env=env, cwd=folder,
                                capture_output=True, text=True, timeout=15)
        assert called.returncode == 0, called.stderr or called.stdout
        return json.loads(called.stdout)["data"]

    with (work / "window.log").open("w") as log:
        app = subprocess.Popen([bins / "amplefile-desktop", home], env=env,
                               stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
        try:
            wait_window("AmpleFile")
            wait_for((profile / "native-host/cli-session").is_file, "the Engine's CLI session")
            if action == "identity":
                identity = "space-0000000000000042"
                manifest = folder / ".amplefile/connected-folder.json"
                manifest.parent.mkdir()
                manifest.write_text(json.dumps({
                    "version": 2, "id": identity, "name": folder.name,
                    "createdAt": "2024-05-01", "updatedAt": "2024-05-02",
                    "x": {"keep": "portable field"},
                }))
            registration = cli("connected-folders", "register", "--path", str(folder))
            scope = registration["connectedFolder"]["id"]
            if action == "identity":
                adopted = json.loads(manifest.read_text())
                assert adopted["id"] == scope == identity
                assert adopted["version"] == 2 and adopted["createdAt"] == "2024-05-01"
                adopted["id"] = "space-0000000000000043"
                manifest.write_text(json.dumps(adopted))
                registration = cli("connected-folders", "register", "--path", str(folder))
                assert registration["connectedFolder"]["id"] == identity
                repaired = json.loads(manifest.read_text())
                assert repaired["id"] == identity and repaired["x"] == adopted["x"]
                assert repaired["version"] == 2
            if action == "templates":
                cli("connected-folders", "worker", "model", "--connected-folder", scope,
                    "--provider", "claude", "--model", "smoke-model")
            subprocess.run([bins / "amplefile-desktop", folder],
                           env=env, check=True, timeout=10)
            win = wait_window("Projects")
            front(win)
            if action == "identity":
                click(1063, 67)
                folders = cli("connected-folders", "list")["connectedFolders"]
                assert [row["id"] for row in folders] == [identity]
                assert source.read_text() == "Original project notes.\n"
                print(json.dumps({"adoptedVersion2": True, "adoptedDateOnly": True,
                                  "repairedRegisteredIdentity": True}))
                return
            if action == "disconnect":
                click(1063, 67)
                shutil.rmtree(folder / ".amplefile")
                click(94, 242, 3)
                time.sleep(0.4)
                click(150, 402)
                time.sleep(0.4)
                subprocess.run(["import", "-window", "root", work / "disconnect-confirmation.png"],
                               check=True)
                click(783, 440)
                wait_for(lambda: any(row.get("command") == "connected-folders.unregister"
                                     and row.get("connectedFolderId") == scope
                                     and row.get("outcome") == "ok"
                                     for row in saved_acts(profile)), "the Disconnect receipt")
                assert cli("connected-folders", "list")["connectedFolders"] == []
                assert not (folder / ".amplefile").exists()
                assert source.read_text() == "Original project notes.\n"
                print(json.dumps({"disconnected": True, "contentPreserved": True}))
                return
            if action == "templates":
                click(1063, 67)
                subprocess.run(["import", "-window", "root", work / "recommendations-before.png"],
                               check=True)
                wait_for((home / "template-response").exists, "the model's template recommendations")
                time.sleep(0.7)
                subprocess.run(["import", "-window", "root", work / "recommendations.png"], check=True)
                weekly = accessible("Weekly Tidy-Up", "toggle")
                screenshots = accessible("Keep Screenshots Together", "toggle")
                assert weekly.parent == screenshots.parent
                assert weekly.getIndexInParent() < screenshots.getIndexInParent()
                assert weekly.queryAction().doAction(0)
                store = profile / "automations/automations.json"
                expected = f"automation-ready-weekly-tidy-{scope}"
                def enabled():
                    if store.exists():
                        return any(row["declaration"]["id"] == expected and row["health"] == "enabled"
                                   for row in json.loads(store.read_text())["automations"])
                wait_for(enabled, "the first recommended Automation to be Weekly Tidy-Up")
                print(json.dumps({"firstRecommendation": "weekly-tidy", "windowSwitchEnabled": True}))
                return
            def start_worker():
                started = cli("chat", "send", "--connected-folder", scope, "--new", "--harness",
                              "claude", "--model", "smoke-model", "--message",
                              "Crash continuity Wait across closed windows")
                wait_for((home / "turn-started").exists, "the Worker protocol peer")
                return started["taskId"]

            if action == "recovery":
                window_deletions(cli, work, profile, folder, scope, start_worker)
                return
            if action == "role":
                role_editor(cli, work, profile, folder, scope)
                return
            task = start_worker()
            if action == "answer":
                answer_in_composer(cli, profile, scope, task)
                return
            if action == "rename":
                renamed = cli("files", "rename", "--connected-folder", scope,
                              "--path", source.name, "--name", "cli-notes.txt")
                time.sleep(0.5)
                front(win)
                assert focused_window() == win
                click(305, 134)
                keys("F2")
                time.sleep(0.25)
                subprocess.run(["import", "-window", "root", work / "rename-dialog.png"], check=True)
                keys("Control_L+a")
                type_name("window-notes.txt")
                keys("Return")
                destination = folder / "window-notes.txt"
                reason = "pre_rename"
            else:
                moved = cli("files", "move", "--connected-folder", scope,
                            "--path", source.name, "--to", "Inbox")
                assert (inbox / source.name).read_text() == "Original project notes.\n"
                # Move a different file with the pointer in the same turn.
                pointer_source = folder / "drag.txt"
                pointer_source.write_bytes((inbox / source.name).read_bytes())
                time.sleep(0.4)
                front(win)
                drag((305, 134), (305, 160))
                destination = inbox / pointer_source.name
                reason = "pre_move"
            wait_for(destination.is_file, f"the window {action}")
            assert not source.exists()
            assert destination.read_text() == "Original project notes.\n"
            records = [json.loads(file.read_text()) for file in
                       profile.glob("state/connected-folders/*/history/checkpoints/*.json")]
            points = [record for record in records if record["reason"] == reason]
            if action == "rename":
                assert len(points) == 2, points
                assert renamed["safetyCheckpointId"] in {point["checkpointId"] for point in points}
            else:
                assert moved["safetyCheckpointId"] in {point["checkpointId"] for point in points}
                assert not pointer_source.exists()
            status = cli("chat", "status", "--connected-folder", scope, "--task", task)
            assert status["task"]["state"] in ("running", "working"), status
            print(json.dumps({"action": action, "worker": status["task"]["state"],
                              "restorePoints": len(points), "bytesPreserved": True}))
        except Exception:
            subprocess.run(["import", "-window", "root", work / "failure.png"], check=False)
            raise
        finally:
            try:
                subprocess.run([bins / "amplefile-desktop", "--quit"], env=env,
                               stdout=log, stderr=subprocess.STDOUT, timeout=10)
                app.wait(10)
            finally:
                try:
                    os.killpg(app.pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
                try:
                    app.wait(5)
                except subprocess.TimeoutExpired:
                    os.killpg(app.pid, signal.SIGKILL)
                    app.wait()


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
