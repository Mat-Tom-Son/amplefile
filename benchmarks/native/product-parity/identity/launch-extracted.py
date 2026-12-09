#!/usr/bin/env python3
"""Open an extracted package through the released desktop entry on a private X server."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time

root, scratch, receipt = map(Path, sys.argv[1:])
assert os.environ["DISPLAY"] and os.environ["DBUS_SESSION_BUS_ADDRESS"]
assert os.environ["GVFS_DISABLE_FUSE"] == "1"
assert Path(os.environ["HOME"]).is_relative_to(scratch)
assert Path(os.environ["XDG_CONFIG_HOME"]).is_relative_to(scratch)
entry = root / "usr/share/applications/amplefile-desktop.desktop"
data = root / "usr/share"
target = scratch / "Opened from the Released Launcher"
pinned = scratch / "Opened from the Desktop Pin"
shell = scratch / "Opened from the Terminal"
for folder in (target, pinned, shell):
    folder.mkdir()
config = Path(os.environ["XDG_CONFIG_HOME"])
(config / "mimeapps.list").write_text(
    "[Default Applications]\ninode/directory=amplefile-desktop.desktop;\n")
env = os.environ | {"XDG_DATA_DIRS": str(data), "XDG_CURRENT_DESKTOP": "AmpleFileFixture"}
env.pop("AMPLEFILE_DESKTOP_STATE_DIR", None)
env.pop("AMPLEFILE_STATE_DIR", None)
env.pop("AMPLEFILE_CLI_STATE_DIR", None)
namespace = [
    "bwrap", "--die-with-parent", "--ro-bind", "/", "/", "--dev-bind", "/dev", "/dev",
    # Keep the session sockets visible and allow the Engine's private singleton socket.
    "--bind", "/tmp", "/tmp",
    "--bind", scratch, scratch, "--ro-bind", root / "opt/AmpleFile", "/opt/AmpleFile", "--",
]
desktop = "/opt/AmpleFile/amplefile-desktop"
# The directory is visible only in this process's mount namespace. The OS
# desktops files, handler database and installed releases remain untouched.
selected = subprocess.check_output(namespace + ["xdg-mime", "query", "default", "inode/directory"],
                                  env=env, text=True, timeout=10).strip()
assert selected == entry.name, selected


def wait_for_tab(folder):
    # An ordinary folder can keep the generic title. Verify the selected
    # tabs in the same profile the package created at the released location.
    windows = config / "AmpleFile/native-window"
    for _ in range(60):
        for session in windows.glob("tabs*.json"):
            tabs = json.loads(session.read_text())
            if Path(os.fsdecode(bytes(tabs["tabs"][tabs["active"]]["location"]))) == folder:
                return
        time.sleep(0.2)
    raise AssertionError(f"The package did not open {folder.name} in the released profile")


try:
    subprocess.run(namespace + ["gio", "open", target], env=env, timeout=10, check=True)
    window = None
    for _ in range(60):
        found = subprocess.run(["xdotool", "search", "--onlyvisible", "--class", "^amplefile-desktop$"],
                               capture_output=True, text=True)
        if found.stdout.strip():
            window = found.stdout.split()[0]
            break
        time.sleep(0.2)
    assert window, "The retained folder default did not open the package's window"
    wait_for_tab(target)
    pin_launcher = """
import sys
from gi.repository import Gio
app = Gio.DesktopAppInfo.new(sys.argv[1])
assert app.launch([Gio.File.new_for_path(sys.argv[2])], None)
"""
    subprocess.run(namespace + ["/usr/bin/python3", "-c", pin_launcher, entry.name, pinned],
                   env=env, timeout=10, check=True)
    wait_for_tab(pinned)
    subprocess.run(namespace + [root / "usr/bin/amplefile-desktop", shell],
                   env=env, timeout=10, check=True)
    wait_for_tab(shell)
    receipt.write_text(json.dumps({
        "checks": ["retained XDG folder default", "existing desktop pin launches by entry ID",
                   "released WM class", "extracted shell command opens the requested folder",
                   "released default profile"],
    }, indent=2) + "\n")
finally:
    subprocess.run(namespace + [desktop, "--quit"], env=env, timeout=10, check=False)
