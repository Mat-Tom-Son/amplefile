#!/usr/bin/python3
"""Verify unmodified F11 in the real X11 file window."""
import ctypes as c
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

root = Path(__file__).resolve().parents[4]
at = runpy.run_path(str(root / "benchmarks/native/accessibility/parity.py"))
desktop = Path(sys.argv[1]).resolve()
work = Path(sys.argv[2]).resolve()
release = desktop == Path("/opt/AmpleFile/amplefile-desktop")
work.mkdir()
environment = os.environ.copy()
for name, part in (
    ("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
    ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime"),
    ("AMPLEFILE_DESKTOP_STATE_DIR", "state"),
):
    (work / part).mkdir(mode=0o700)
    environment[name] = str(work / part)
environment.pop("WAYLAND_DISPLAY", None)
environment.pop("WAYLAND_SOCKET", None)
environment.update(AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1", GSETTINGS_BACKEND="memory",
                   XDG_SESSION_TYPE="x11")
assert environment["DISPLAY"] and environment["DBUS_SESSION_BUS_ADDRESS"]
window_state = work / "state/native-window"
window_state.mkdir()
(window_state / "tour-done.json").write_text("true\n")
folder = work / "Folder"
folder.mkdir()
(folder / "First.txt").touch()

x11 = c.CDLL("libX11.so.6")
xtest = c.CDLL("libXtst.so.6")
x11.XOpenDisplay.restype = c.c_void_p
x11.XCloseDisplay.argtypes = [c.c_void_p]
x11.XKeysymToKeycode.argtypes = [c.c_void_p, c.c_ulong]
x11.XKeysymToKeycode.restype = c.c_uint8
x11.XFlush.argtypes = [c.c_void_p]
xtest.XTestFakeKeyEvent.argtypes = [c.c_void_p, c.c_uint, c.c_int, c.c_ulong]


def press_f11():
    display = x11.XOpenDisplay(None)
    assert display
    try:
        # Name-based xdotool synthesis can add Alt to F11 on the Xvfb keymap.
        key = x11.XKeysymToKeycode(display, 0xffc8)  # XK_F11
        assert key and xtest.XTestFakeKeyEvent(display, key, 1, 0)
        assert xtest.XTestFakeKeyEvent(display, key, 0, 0)
        x11.XFlush(display)
    finally:
        x11.XCloseDisplay(display)


def xd(*args):
    return subprocess.check_output(["xdotool", *args], text=True, timeout=5).strip()


def fullscreen(window):
    status = subprocess.check_output(["xprop", "-id", window, "_NET_WM_STATE"],
                                     text=True, timeout=5)
    return "_NET_WM_STATE_FULLSCREEN" in status


flags = ["--ozone-platform=x11", "--disable-gpu", "--force-dark-mode"] if release else []
with at["process"](desktop, *flags, folder, env=environment,
                   stderr=(work / "desktop.log").open("w")) as child:
    try:
        def mapped():
            lookup = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(child.pid)],
                                    capture_output=True, text=True)
            return next(iter(reversed(lookup.stdout.splitlines())), None)
        id = at["eventually"]("mapped X11 client", mapped, timeout=25)
        xd("windowsize", id, "1280", "800", "windowfocus", "--sync", id)
        time.sleep(1)
        if release:
            xd("mousemove", "--window", id, "688", "460", "click", "1")
            time.sleep(.5)
        else:
            xd("mousemove", "--window", id, "350", "134", "click", "1")
        assert not fullscreen(id)
        press_f11()
        at["eventually"]("F11 enters fullscreen", lambda: fullscreen(id))
        at["eventually"]("fullscreen window retains focus", lambda: xd("getwindowfocus") == id)
        press_f11()
        at["eventually"]("F11 exits fullscreen", lambda: not fullscreen(id))
        print(json.dumps({"app": "linux-0.4.1" if release else "preview",
                          "enteredFullscreen": True, "leftFullscreen": True}))
    finally:
        xd("key", "ctrl+q")
        if not release:
            subprocess.run([desktop, "--quit"], env=environment, timeout=12, check=False)
