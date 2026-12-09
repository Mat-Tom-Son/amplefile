#!/usr/bin/env python3
"""Create the takeover's non-secret profile fixtures with the installed 0.4.1."""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

assert os.environ["DISPLAY"] and os.environ["DBUS_SESSION_BUS_ADDRESS"]
assert os.environ["GVFS_DISABLE_FUSE"] == "1"
scratch = Path(os.environ["HOME"])
assert scratch.parent == Path("/tmp") and scratch.name.startswith("afseed.")
for name in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR"):
    assert Path(os.environ[name]).is_relative_to(scratch)
for name in ("AMPLEFILE_DESKTOP_STATE_DIR", "AMPLEFILE_CLI_STATE_DIR", "AMPLEFILE_STATE_DIR"):
    assert name not in os.environ

profile = scratch / "config/AmpleFile"
folder = scratch / "Released Connected Folder"
folder.mkdir()
(folder / "Show This.txt").write_text("Ordinary fixture file\n")
applications = scratch / "data/applications"
applications.mkdir()
(applications / "fixture-files.desktop").write_text("""[Desktop Entry]
Name=Fixture File Manager
Type=Application
Exec=/usr/bin/true %U
MimeType=inode/directory;
""")
(scratch / "config/mimeapps.list").write_text(
    "[Default Applications]\ninode/directory=fixture-files.desktop;\n"
)
desktop = "/opt/AmpleFile/amplefile-desktop"
driver = Path(__file__).resolve().with_name("release-desktop.mjs")
node = sys.argv[1]
port = str(profile / "DevToolsActivePort")
registration = scratch / "data/dbus-1/services/org.freedesktop.FileManager1.service"


def run(*args):
    result = subprocess.run(args, text=True, capture_output=True, timeout=45)
    if result.returncode:
        raise RuntimeError(f"{args[0]} exited {result.returncode}\n{result.stdout}{result.stderr}")
    return result.stdout


def cli(*args):
    return json.loads(run("/opt/AmpleFile/bin/amplefile", *args, "--json"))["data"]


app = subprocess.Popen([desktop, "--disable-gpu", "--ozone-platform=x11",
                        "--remote-debugging-port=0", folder], start_new_session=True)
try:
    updates = json.loads(run(node, driver, port, "updates"))
    assert updates["currentVersion"] == "0.4.1", updates
    run(node, driver, port, "file-manager")
    for _ in range(100):
        if registration.is_file():
            break
        time.sleep(0.1)
    assert f"Exec={desktop}" in registration.read_text()
    cli("connected-folders", "register", "--path", str(folder))
    folder_id = json.loads((folder / ".amplefile/connected-folder.json").read_text())["id"]
    chat = cli("chat", "create", "--connected-folder", folder_id)["conversation"]["id"]
    cli("chat", "rename", "--connected-folder", folder_id, "--conversation", chat,
        "--title", "Chat written by Linux 0.4.1")
finally:
    app.terminate()
    try:
        app.wait(timeout=12)
    except subprocess.TimeoutExpired:
        os.killpg(app.pid, signal.SIGKILL)
        app.wait()
    try:
        os.killpg(app.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass

# Export only records involved in folder, chat and desktop integration continuity.
handoff = scratch / "handoff"
paths = [
    "config/AmpleFile/connected-folder-registry.json",
    "config/AmpleFile/file-manager-integration.json",
    "config/mimeapps.list",
    "data/applications/fixture-files.desktop",
    "data/dbus-1/services/org.freedesktop.FileManager1.service",
]
handoff.mkdir()
for name in paths:
    dest = handoff / name
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(scratch / name, dest)
shutil.copytree(folder, handoff / folder.name)
(handoff / "seed.json").write_text(json.dumps({
    "version": updates["currentVersion"], "folder": folder_id, "chat": chat,
}) + "\n")
print("Linux 0.4.1 saved the folder, Chat and integration records.", flush=True)
