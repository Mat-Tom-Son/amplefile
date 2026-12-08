"""Exercise the file window with a private X11 display, bus and profile."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "settings"))
from x11 import capture, click, front, keys, wait_window

work = Path(sys.argv[1])
root = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
release = sys.argv[2] == "release"
bins = Path(sys.argv[3])
command = ["/opt/AmpleFile/amplefile-desktop", "--disable-gpu"] if release else [
    str(bins / "amplefile-desktop")
]


def settle(check):
    for _ in range(100):
        if check():
            return
        time.sleep(0.1)
    raise AssertionError("Expected window effect did not occur")


def path_keys(path):
    symbols = {"/": "slash", "-": "minus", ".": "period"}
    keys(*(f"Shift_L+{c.lower()}" if c.isupper() else symbols.get(c, c) for c in str(path)))


def go(path):
    keys("Control_L+Shift_L+g", "Control_L+a")
    path_keys(path)
    keys("Return")
    time.sleep(0.7)


def run_cli(*args):
    cmd = subprocess.run([bins / "amplefile", *args, "--json"],
                         check=True, text=True, capture_output=True, timeout=15)
    return json.loads(cmd.stdout)["data"]


source, target = work / "incoming", work / "outgoing"
project = source / "project"
for name, content in (
    (".pi/settings.json", "harness settings"),
    ("sub/.work-fold/config", "project settings"),
    ("sub/.AmpleFile/manifest", "portable metadata"),
    ("notes.txt", "plain notes"),
):
    path = project / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content)
target.mkdir()
if not release:
    prefs = root / "native-window"
    prefs.mkdir(parents=True)
    (prefs / "tour-done.json").write_text("true")
    (prefs / "windows.json").write_text(json.dumps({
        "windows": [{"id": "primary", "bounds": [0, 0, 1280, 800], "maximized": False}],
        "front": "primary",
    }))

with (work / "window.log").open("w") as log:
    app = subprocess.Popen([*command, source], stdout=log, stderr=subprocess.STDOUT,
                           start_new_session=True)
    try:
        window = wait_window("AmpleFile" if release else "incoming")
        front(window, resize=release)
        time.sleep(1.5)
        if release:
            click(668, 457)
            keys("Escape")
        if release:
            go(source)
            capture(window, "source")
            click(295, 139)
        keys("Control_L+a", "Control_L+c")
        go("../outgoing/")
        if release:
            capture(window, "destination")
            click(430, 181)
        keys("Control_L+v")
        copied = target / "project"
        settle((copied / "notes.txt").is_file)
        assert (copied / ".pi/settings.json").read_text() == "harness settings"
        assert (copied / "sub/.work-fold/config").read_text() == "project settings"
        assert not (copied / "sub/.AmpleFile").exists()
        capture(window, "copy")
        evidence = {"release": release, "configurationCopied": True, "identityOmitted": True}
        if not release:
            defaults = ["#60646c", "#ce2c31", "#cc4e00", "#ab6400", "#5c7c2e", "#1a7f37",
                        "#0e7490", "#0d74ce", "#6550b9", "#953ea3", "#c2298a", "#815e46"]
            colors = set()
            for n in range(12):
                folder = work / f"accent-{n}"
                folder.mkdir()
                record = run_cli("connected-folders", "register", "--path", str(folder))
                folder_id = record["connectedFolder"]["id"]
                saved = root / "appearance.json"
                customizations = json.loads(saved.read_text())["customizations"] if saved.is_file() else {}
                hashed = 0
                for letter in folder_id:
                    hashed = (hashed * 31 + ord(letter)) & 0xffffffff
                color = customizations.get(folder_id, {}).get("primary", {}).get(
                    "referenceHex", defaults[hashed % 12])
                colors.add(color)
            assert colors == set(defaults)
            evidence["distinctRegisteredAccents"] = len(colors)
            (folder / "notes.txt").write_text("portable notes")
            go("../accent-11/")
            capture(window, "accents")
            manifest = folder / ".amplefile/connected-folder.json"
            previous = json.loads(manifest.read_text())["updatedAt"]
            click(305, 134)
            keys("F2", "Control_L+a")
            path_keys("renamed.txt")
            keys("Return")
            def updated():
                record = json.loads(manifest.read_text())
                registry = json.loads((root / "connected-folder-registry.json").read_text())
                row = next(item for item in registry["connectedFolders"] if item["id"] == folder_id)
                return (folder / "renamed.txt").is_file() and previous < record["updatedAt"] == row["updatedAt"]
            settle(updated)
            assert (folder / "renamed.txt").read_text() == "portable notes"
            evidence["windowRenameRefreshedPortableAndRegistryTimes"] = True
        print(json.dumps(evidence))
        keys("Escape", "Control_L+q")
        app.wait(timeout=10)
    finally:
        try:
            os.killpg(app.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(app.pid, signal.SIGKILL)
            app.wait()
