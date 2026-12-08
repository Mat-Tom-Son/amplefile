#!/usr/bin/python3
"""Measure Shift+Down to the rendered Info count in a private X11 window."""
import ctypes as c
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time
from PIL import Image

ROOT = Path(__file__).resolve().parents[4]
at = runpy.run_path(str(ROOT / "benchmarks/native/accessibility/parity.py"))
COUNT = 100_000
INPUTS = 6


def filename(index):
    return f"Item-{index:06}.txt"


def seed_profile(run, folder, identity, count):
    env = os.environ.copy()
    for variable, leaf in (
        ("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime"),
        ("AMPLEFILE_DESKTOP_STATE_DIR", "state"),
    ):
        path = run / leaf
        path.mkdir(mode=0o700, parents=True)
        env[variable] = str(path)
    env.update(AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1", GSETTINGS_BACKEND="memory",
               XDG_SESSION_TYPE="x11", XDG_CURRENT_DESKTOP="KDE", NO_AT_BRIDGE="0")
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("WAYLAND_SOCKET", None)
    state = run / "state"
    prefs = state / "native-window"
    prefs.mkdir()
    (prefs / "tour-done.json").write_text("true\n")
    (state / "connected-folder-registry.json").write_text(json.dumps({
        "version": 1,
        "connectedFolders": [dict(identity, connectedFolderRoot=str(folder),
                                  location={"kind": "local", "storage": "linked"})],
    }))
    paths = [list(os.fsencode(folder / filename(COUNT - count + 1)))]
    (prefs / "tabs.json").write_text(json.dumps({
        "version": 1, "active": 0, "show_bar": False, "tabs": [{
            "location": list(os.fsencode(folder)), "back": [], "forward": [],
            "view": {"panel": True, "selected": paths, "offset": [0, -1e8],
                     "chat": None, "query": None, "history": False},
        }],
    }))
    return env


class XImage(c.Structure):
    _fields_ = [("width", c.c_int), ("height", c.c_int), ("xoffset", c.c_int),
                ("format", c.c_int), ("data", c.c_void_p)]


class WindowPixels:
    HEADER = (975, 89, 275, 63)
    FINAL_ROW = (267, 745, 148, 26)

    def __init__(self, window):
        self.x = c.CDLL("libX11.so.6")
        self.xtest = c.CDLL("libXtst.so.6")
        display, window_id = c.c_void_p, c.c_ulong
        self.x.XOpenDisplay.restype = display
        self.x.XGetImage.argtypes = [display, window_id, c.c_int, c.c_int, c.c_uint,
                                     c.c_uint, c.c_ulong, c.c_int]
        self.x.XGetImage.restype = c.POINTER(XImage)
        self.x.XDestroyImage.argtypes = [c.POINTER(XImage)]
        self.x.XCloseDisplay.argtypes = [display]
        self.x.XWarpPointer.argtypes = [display, window_id, window_id, c.c_int, c.c_int,
                                       c.c_uint, c.c_uint, c.c_int, c.c_int]
        self.x.XKeysymToKeycode.argtypes = [display, c.c_ulong]
        self.x.XKeysymToKeycode.restype = c.c_uint8
        self.x.XFlush.argtypes = [display]
        self.xtest.XTestFakeKeyEvent.argtypes = [display, c.c_uint, c.c_int, c.c_ulong]
        self.xtest.XTestFakeButtonEvent.argtypes = self.xtest.XTestFakeKeyEvent.argtypes
        self.display = self.x.XOpenDisplay(None)
        assert self.display
        self.window = int(window)
        self.shift = self.x.XKeysymToKeycode(self.display, 0xffe1)
        self.x.XWarpPointer(self.display, 0, self.window, 0, 0, 0, 0, 350, 758)
        self.x.XFlush(self.display)

    def close(self):
        self.x.XCloseDisplay(self.display)

    def read(self, region=HEADER):
        x, y, width, height = region
        image = self.x.XGetImage(self.display, self.window, x, y, width, height, 0xffffffff, 2)
        if not image:
            raise RuntimeError("Could not read the Xvfb client")
        try:
            return c.string_at(image.contents.data, width * height * 4)
        finally:
            self.x.XDestroyImage(image)

    def extend_to_end(self):
        self.xtest.XTestFakeKeyEvent(self.display, self.shift, 1, 0)
        self.xtest.XTestFakeButtonEvent(self.display, 1, 1, 0)
        self.xtest.XTestFakeButtonEvent(self.display, 1, 0, 0)
        self.xtest.XTestFakeKeyEvent(self.display, self.shift, 0, 0)
        self.x.XFlush(self.display)

    def extend(self, down):
        key = self.x.XKeysymToKeycode(self.display, 0xff54 if down else 0xff52)
        self.xtest.XTestFakeKeyEvent(self.display, self.shift, 1, 0)
        self.xtest.XTestFakeKeyEvent(self.display, key, 1, 0)
        self.xtest.XTestFakeKeyEvent(self.display, key, 0, 0)
        self.xtest.XTestFakeKeyEvent(self.display, self.shift, 0, 0)
        self.x.XFlush(self.display)


def recognize(reader, pixels, region):
    _, _, width, height = region
    image = Image.frombytes("RGB", (width, height), pixels, "raw", "BGRX")
    image = image.resize((width * 3, height * 3))
    stream = io.BytesIO()
    image.save(stream, format="PNG")
    report = subprocess.run([reader, "picture", "pictures"], input=stream.getvalue(),
                            capture_output=True, timeout=10, check=True)
    return " ".join(p["text"] for p in json.loads(report.stdout)["passages"])


def wait_pixels(view, reader, label, region, diagnostic):
    def normalized(text):
        return "".join(ch for ch in text.lower() if ch.isalnum())

    latest = b""
    def match():
        nonlocal latest
        latest = view.read(region)
        return latest if normalized(label) in normalized(recognize(reader, latest, region)) else None
    try:
        return at["eventually"](f"visible {label}", match, timeout=25)
    except AssertionError:
        _, _, width, height = region
        Image.frombytes("RGB", (width, height), latest, "raw", "BGRX").save(diagnostic)
        raise


def measure(binary, run, folder, identity, count):
    env = seed_profile(run, folder, identity, count)
    reader = binary.with_name("amplefile-document-reader")
    previous = filename(COUNT - 1) if count == 2 else f"{count - 1} Items Selected"
    expected = f"{count} Items Selected"
    load = Path("/proc/loadavg").read_text().strip()
    times = []
    def find_window(child):
        result = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(child.pid)],
                                capture_output=True, text=True)
        ids = result.stdout.splitlines()
        return ids[-1] if ids else None

    with at["process"](binary, folder, env=env, stderr=(run / "desktop.log").open("w")) as child:
        try:
            window = at["eventually"]("mapped X11 client", lambda: find_window(child), timeout=25)
            subprocess.run(["xdotool", "windowsize", window, "1280", "800", "windowfocus", window],
                           check=True, timeout=5)
            view = WindowPixels(window)
            try:
                wait_pixels(view, reader, filename(COUNT - count + 1), view.HEADER, run / "anchor.png")
                wait_pixels(view, reader, filename(COUNT), view.FINAL_ROW, run / "row.png")
                view.extend_to_end()
                selected_pixels = wait_pixels(view, reader, expected, view.HEADER, run / "selected.png")
                view.extend(False)
                initial_pixels = wait_pixels(view, reader, previous, view.HEADER, run / "initial.png")
                assert initial_pixels != selected_pixels

                def await_frame(pixels):
                    deadline = time.monotonic() + 25
                    while time.monotonic() < deadline:
                        if view.read() == pixels:
                            return
                        time.sleep(.008)
                    raise RuntimeError("Info pixels did not match their calibrated selection")

                for _ in range(INPUTS):
                    start = time.monotonic_ns()
                    view.extend(True)
                    await_frame(selected_pixels)
                    times.append((time.monotonic_ns() - start) / 1_000_000)
                    view.extend(False)
                    await_frame(initial_pixels)
            except (AssertionError, RuntimeError):
                subprocess.run(["import", "-window", window, str(run / "window-failure.png")],
                               timeout=5, check=False)
                raise
            finally:
                view.close()
        finally:
            subprocess.run([binary, "--quit"], env=env, timeout=15, check=False)
    return {"selectionCount": count, "selectionToInfoMs": times, "loadavg": load}


def digest(binary):
    with binary.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main():
    baseline, candidate, out = (Path(arg).resolve() for arg in sys.argv[1:4])
    pairs = int(sys.argv[4])
    assert os.environ.get("DISPLAY") and os.environ.get("DBUS_SESSION_BUS_ADDRESS")
    out.mkdir()
    folder = out / "Selection Trial"
    desk = folder / ".amplefile"
    desk.mkdir(parents=True)
    identity = {"version": 1, "id": "space-0000000000000001", "name": folder.name,
                "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z"}
    (desk / "connected-folder.json").write_text(json.dumps(identity))
    for i in range(1, COUNT + 1):
        (folder / filename(i)).touch()
    report = {"files": COUNT, "inputsPerLaunch": INPUTS,
              "baselineSha256": digest(baseline), "candidateSha256": digest(candidate),
              "trials": []}
    for count in tuple(map(int, sys.argv[5:])) or (2, 1_000):
        for pair in range(pairs):
            order = [("baseline", baseline), ("candidate", candidate)]
            if pair % 2:
                order.reverse()
            for variant, binary in order:
                trial = {"pair": pair + 1, "build": variant, "selectionCount": count}
                run = out / f"{count}-{pair + 1}-{variant}"
                try:
                    trial.update(measure(binary, run, folder, identity, count))
                except (AssertionError, RuntimeError, OSError, subprocess.SubprocessError) as error:
                    trial["error"] = str(error)
                report["trials"].append(trial)
                print(json.dumps(trial), flush=True)
                (out / "trials.json").write_text(json.dumps(report, indent=2) + "\n")
    assert (digest(baseline), digest(candidate)) == (report["baselineSha256"], report["candidateSha256"])
    assert not any("error" in trial for trial in report["trials"])


if __name__ == "__main__":
    main()
