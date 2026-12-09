#!/usr/bin/env python3
"""Read About in a private session for package formats without system updates."""
import os
from pathlib import Path
import runpy
import subprocess
import sys

assert os.environ["DISPLAY"] and os.environ["DBUS_SESSION_BUS_ADDRESS"]
assert os.environ["GVFS_DISABLE_FUSE"] == "1"
scratch = Path(os.environ["HOME"]).parent
for variable in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR"):
    assert Path(os.environ[variable]).is_relative_to(scratch)
mode, candidate = sys.argv[1:]
candidate = Path(candidate).resolve()
profile = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
assert profile.is_relative_to(scratch)
session = profile / "native-window"
session.mkdir(parents=True)
(session / "tour-done.json").write_text("true\n")
if mode == "deb":
    launcher = ["/opt/AmpleFile/amplefile-desktop"]
    prefix = [
        "bwrap", "--die-with-parent", "--ro-bind", "/", "/", "--dev-bind", "/dev", "/dev",
        "--bind", "/tmp", "/tmp", "--bind", scratch, scratch,
        "--ro-bind", candidate / "opt/AmpleFile", "/opt/AmpleFile", "--",
    ]
elif mode == "appimage":
    prefix = ["unshare", "-Ur", "-m", "--"]
    launcher = [str(candidate)]
else:
    assert mode == "development"
    prefix = []
    launcher = [str(candidate)]

driver = Path(__file__).resolve().parents[2] / "accessibility/parity.py"
walk = runpy.run_path(str(driver))
process = walk["process"]
with walk["private_accessibility"](walk["portal_frontend"]()), process(
    *prefix, *launcher, str(scratch), fresh_tree=True
) as app:
    walk["activate"](walk["named"]("Settings", "button"))
    walk["activate"](walk["named"]("About", "page tab"))
    walk["named"]("Updates are not available in this build.", "label")
    assert not any("Restart to Update" in node.name for node in walk["tree"]())
    subprocess.run([*prefix, *launcher, "--quit"], timeout=20, check=True)
    assert app.wait(timeout=20) == 0
print(f"{mode} About reports that updates are unavailable.", flush=True)
