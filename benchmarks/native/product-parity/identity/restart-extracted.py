#!/usr/bin/env python3
"""Exercise the installed restart flow with a disposable extracted RPM."""
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys

payload, scratch, evidence = (Path(value).resolve() for value in sys.argv[1:])
assert payload.is_relative_to(scratch)
assert Path(os.environ["HOME"]).resolve().is_relative_to(scratch)
assert Path(os.environ["XDG_CONFIG_HOME"]).resolve().is_relative_to(scratch)
assert os.environ["GVFS_DISABLE_FUSE"] == "1"
assert os.environ["DISPLAY"] and os.environ["DBUS_SESSION_BUS_ADDRESS"]

installation = payload / "opt/AmpleFile"
profile = Path(os.environ["XDG_CONFIG_HOME"]) / "AmpleFile"
folder = scratch / "Restart Fixture Folder"
folder.mkdir(exist_ok=True)
session = profile / "native-window"
session.mkdir(parents=True, exist_ok=True)
(session / "tour-done.json").write_text("true\n")

namespace = [
    "bwrap", "--die-with-parent", "--ro-bind", "/", "/", "--dev-bind", "/dev", "/dev",
    # Keep the session sockets visible and allow the Engine's private singleton socket.
    "--bind", "/tmp", "/tmp",
    "--bind", scratch, scratch, "--ro-bind", installation, "/opt/AmpleFile", "--",
]
desktop = "/opt/AmpleFile/amplefile-desktop"
walk = runpy.run_path(str(Path(__file__).resolve().parents[2] / "accessibility/parity.py"))
activate, named, eventually, tree, process = (walk[key] for key in
                                              ("activate", "named", "eventually", "tree", "process"))


def replace(name):
    current = installation / name
    stage = current.with_suffix(".replacement")
    shutil.copy2(current, stage)
    stage.replace(current)


def selected_folder():
    tabs = json.loads((session / "tabs.json").read_text())
    return Path(os.fsdecode(bytes(tabs["tabs"][tabs["active"]]["location"])))


def running_window_executable():
    windows = subprocess.run(["xdotool", "search", "--onlyvisible", "--class", "^amplefile-desktop$"],
                             capture_output=True, text=True, timeout=5)
    for window in windows.stdout.split():
        owner = subprocess.run(["xprop", "-id", window, "_NET_WM_PID"], capture_output=True,
                               text=True, timeout=5)
        _key, _separator, pid = owner.stdout.rpartition("=")
        if owner.returncode == 0 and pid.strip().isdecimal():
            return Path(f"/proc/{int(pid)}/exe").stat().st_ino
    return None


with (walk["private_accessibility"](walk["portal_frontend"]()),
      process(*namespace, desktop, folder, fresh_tree=True) as app):
    try:
        original = eventually("the initial packaged window", running_window_executable, timeout=20)
        eventually("the startup folder is saved", lambda: selected_folder() == folder)
        native = profile / "native-host/session"
        original_session = eventually("the initial Engine session", native.read_bytes, timeout=35)
        activate(named("Settings", "button"))
        activate(named("About", "page tab"))

        for name in ("amplefile-desktop", "amplefile-engine", "installed-update.json"):
            replace(name)
        expected = (installation / "amplefile-desktop").stat().st_ino
        assert expected != original

        def restart_button():
            return next((node for node in tree() if node.name == "Restart to Update"), None)

        activate(eventually("the same-version replacement is offered", restart_button, timeout=40))
        activate(named("Restart", "button", named("Restart AmpleFile to Update?", "dialog")))
        eventually("the old Engine session is replaced", lambda: native.read_bytes() != original_session,
                   timeout=30)
        eventually("the new executable owns the window", lambda: running_window_executable() == expected,
                   timeout=30)
        eventually("the restored window kept its saved folder", lambda: selected_folder() == folder)
        subprocess.run(namespace + [desktop, "--quit"], timeout=15, check=True)
        assert app.wait(timeout=15) == 0
    finally:
        if app.poll() is None:
            subprocess.run(namespace + [desktop, "--quit"], timeout=15, check=False)

evidence.write_text(json.dumps({
    "checks": ["same-version installation marker and executables replaced",
               "Restart to Update confirmed through AT-SPI", "Engine session retired and restarted",
               "replacement executable reopened the saved folder tab"],
}, indent=2) + "\n")
