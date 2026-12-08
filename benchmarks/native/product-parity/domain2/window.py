"""Exercise a real X11 file window while its Worker holds a turn open."""
import json
import os
from pathlib import Path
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


def click(x, y):
    motion(display, 0, x, y, 0)
    sync(display, 0)
    time.sleep(0.08)
    button(display, 1, 1, 0)
    sync(display, 0)
    time.sleep(0.08)
    button(display, 1, 0, 0)
    sync(display, 0)
    time.sleep(0.15)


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
    (fixtures / "claude").symlink_to(bins / "examples/window-smoke")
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
            registration = cli("connected-folders", "register", "--path", str(folder))
            scope = registration["connectedFolder"]["id"]
            subprocess.run([bins / "amplefile-desktop", folder],
                           env=env, check=True, timeout=10)
            win = wait_window("Projects")
            front(win)
            started = cli("chat", "send", "--connected-folder", scope, "--new", "--harness",
                          "claude", "--model", "smoke-model", "--message",
                          "Crash continuity Wait across closed windows")
            task = started["taskId"]
            wait_for((home / "turn-started").exists, "the Worker protocol peer")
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
            wait_for(destination.is_file, f"the window {action}")
            assert not source.exists()
            assert destination.read_text() == "Original project notes.\n"
            records = [json.loads(file.read_text()) for file in
                       profile.glob("state/connected-folders/*/history/checkpoints/*.json")]
            points = [record for record in records if record["reason"] == reason]
            assert len(points) == 2, points
            assert renamed["safetyCheckpointId"] in {point["checkpointId"] for point in points}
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
