#!/usr/bin/python3
"""Measure the 100,000-file window and verify selection with real X11 input."""
import argparse
import ctypes as c
import hashlib
import json
import os
import signal
from pathlib import Path
import sys
import tempfile
import time
from contextlib import contextmanager

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "benchmarks/native/accessibility"))
import parity as at

COUNT = 100_000


class Pixels:
    class Image(c.Structure):
        _fields_ = [("width", c.c_int), ("height", c.c_int), ("offset", c.c_int),
                    ("format", c.c_int), ("data", c.c_void_p)]

    def __init__(self, window):
        self.x11 = c.CDLL("libX11.so.6")
        self.xtest = c.CDLL("libXtst.so.6")
        display = c.c_void_p
        self.x11.XOpenDisplay.restype = display
        self.x11.XCloseDisplay.argtypes = [display]
        self.x11.XFlush.argtypes = [display]
        self.x11.XGetImage.argtypes = [display, c.c_ulong, c.c_int, c.c_int,
                                     c.c_uint, c.c_uint, c.c_ulong, c.c_int]
        self.x11.XGetImage.restype = c.POINTER(self.Image)
        self.x11.XDestroyImage.argtypes = [c.POINTER(self.Image)]
        self.x11.XWarpPointer.argtypes = [display, c.c_ulong, c.c_ulong, c.c_int,
                                        c.c_int, c.c_uint, c.c_uint, c.c_int, c.c_int]
        self.xtest.XTestFakeButtonEvent.argtypes = [display, c.c_uint, c.c_int, c.c_ulong]
        self.display = self.x11.XOpenDisplay(None)
        assert self.display
        self.window = window

    def close(self):
        self.x11.XCloseDisplay(self.display)

    def read(self, region):
        x, y, width, height = region
        image = self.x11.XGetImage(self.display, self.window, x, y, width, height, -1, 2)
        assert image
        try:
            return c.string_at(image.contents.data, width * height * 4)
        finally:
            self.x11.XDestroyImage(image)

    def move(self, x, y):
        self.x11.XWarpPointer(self.display, 0, self.window, 0, 0, 0, 0, x, y)
        self.x11.XFlush(self.display)

    def button(self, number, pressed):
        self.xtest.XTestFakeButtonEvent(self.display, number, int(pressed), 0)
        self.x11.XFlush(self.display)

    def click(self, number=1):
        self.button(number, True)
        self.button(number, False)

    def latency(self, region, action):
        old = self.read(region)
        start = time.monotonic_ns()
        action()
        until = start + 2_000_000_000
        while time.monotonic_ns() < until:
            if self.read(region) != old:
                return round((time.monotonic_ns() - start) / 1e6, 3)
            time.sleep(.008)
        return None


def row_name(i):
    return f"Item-{i:06}.txt"


def selected_items():
    return [n.name for n in at.tree() if n.name.startswith("Item-")
            and n.getRoleName() in ("table row", "table cell", "list item") and at.selected(n)]


@contextmanager
def private_system_bus():
    with at.process("dbus-daemon", "--session", "--nofork", "--print-address=1",
                    stdout=at.subprocess.PIPE, text=True) as bus:
        address = bus.stdout.readline().strip()
        assert address, "Could not start the probe's private system bus"
        previous = os.environ.get("DBUS_SYSTEM_BUS_ADDRESS")
        os.environ["DBUS_SYSTEM_BUS_ADDRESS"] = address
        try:
            yield
        finally:
            if previous is None:
                os.environ.pop("DBUS_SYSTEM_BUS_ADDRESS", None)
            else:
                os.environ["DBUS_SYSTEM_BUS_ADDRESS"] = previous


def sample_idle(pid, seconds, toggle_profile=None):
    def engine_pid():
        for task in Path(f"/proc/{pid}/task").iterdir():
            try:
                children = (task / "children").read_text().split()
            except FileNotFoundError:
                continue
            for child in children:
                try:
                    command = Path(f"/proc/{child}/exe").readlink().name
                except FileNotFoundError:
                    continue
                if command == "amplefile-engine":
                    return int(child)
        return None

    def ticks(process):
        fields = Path(f"/proc/{process}/stat").read_text().rsplit(")", 1)[1].split()
        return int(fields[11]) + int(fields[12])

    engine = at.eventually("the fixture's Engine process", engine_pid)
    time.sleep(2)
    if toggle_profile:
        toggle_profile()
    try:
        started = time.monotonic()
        desktop_before, engine_before = ticks(pid), ticks(engine)
        time.sleep(seconds)
        return {"idleSeconds": time.monotonic() - started,
                "clockTicksPerSecond": os.sysconf("SC_CLK_TCK"),
                "desktopTicks": ticks(pid) - desktop_before,
                "engineTicks": ticks(engine) - engine_before}
    finally:
        if toggle_profile:
            toggle_profile()


def run(executable, mode, verify, capped=False, wheel_only=False, profile=None, idle_seconds=0,
        idle_profile=None):
    assert os.environ.get("DISPLAY") and os.environ.get("DBUS_SESSION_BUS_ADDRESS")
    target = ROOT / "target"
    fixture = os.environ.get("AMPLEFILE_WINDOW_FIXTURE") if not capped else None
    scratch = os.environ.get("TMPDIR", target) if fixture else target
    with tempfile.TemporaryDirectory(prefix="filewin5-window-", dir=scratch) as tmp:
        work = Path(tmp)
        folder = work / "Window Trial"
        if fixture:
            folder = Path(fixture).resolve()
            assert folder.is_relative_to(target)
        else:
            folder.mkdir()
            for i in range(1, (250_000 if capped else COUNT) + 1):
                (folder / row_name(i)).touch()
        for variable, part in (
            ("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
            ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime"),
            ("AMPLEFILE_DESKTOP_STATE_DIR", "state"),
        ):
            path = work / part
            path.mkdir(mode=0o700)
            os.environ[variable] = str(path)
        os.environ.update(AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1", GSETTINGS_BACKEND="memory",
                          XDG_SESSION_TYPE="x11", XDG_CURRENT_DESKTOP="KDE", NO_AT_BRIDGE="0",
                          GVFS_DISABLE_FUSE="1", GIO_USE_VFS="local")
        os.environ.pop("WAYLAND_DISPLAY", None)
        os.environ.pop("WAYLAND_SOCKET", None)
        os.environ.setdefault("VK_DRIVER_FILES", "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json")
        prefs = work / "state/native-window"
        prefs.mkdir()
        (prefs / "tour-done.json").write_text("true\n")
        (prefs / "tabs.json").write_text(json.dumps({
            "version": 1, "active": 0, "show_bar": False, "tabs": [{
                "location": list(os.fsencode(folder)), "back": [], "forward": [],
                "view": {"panel": False, "selected": [], "offset": [0, 0],
                         "chat": None, "query": None, "history": False},
            }],
        }))
        if mode == "icons":
            (prefs / "views").mkdir()
            key = hashlib.sha256(os.fsencode(folder)).hexdigest()
            (prefs / "views" / f"{key}.json").write_text(
                '{"mode":"Icons","sort":"Name","descending":false}')
        profile_env = {}
        if profiler_output := profile or idle_profile:
            profile_env.update(CPUPROFILE=str(profiler_output), CPUPROFILESIGNAL=str(signal.SIGUSR2.value),
                               CPUPROFILE_FREQUENCY="500", CPUPROFILE_PER_THREAD_TIMERS="1",
                               LD_PRELOAD="libprofiler.so.0")
        with private_system_bus(), at.private_accessibility(at.portal_frontend()), at.process(
            executable, folder, env={**os.environ, **profile_env},
            stderr=(work / "desktop.log").open("w")
        ) as desktop:
            try:
                window = at.focus_window("AmpleFile", (1280, 800))
                roles = "table cell" if mode == "icons" else ("table row", "list item")
                reflowed = False
                try:
                    node = at.named(row_name(1), roles)
                except at.InitialTreeUnavailable:
                    # A mapped X11 window can register with AT-SPI after its
                    # initial paint. Request a fresh layout before timing.
                    at.focus_window("AmpleFile", (1281, 800), (1281, 800))
                    time.sleep(.08)
                    window = at.focus_window("AmpleFile", (1280, 800), (1280, 800))
                    node = at.named(row_name(1), roles)
                    reflowed = True
                if capped:
                    note = ("Some items are not shown. This folder holds more than the 200,000 "
                            "items AmpleFile lists at once.")
                    at.named(note, "status bar")
                    at.activate(node)
                    at.key("End")
                    last = at.named(row_name(200_000), node.getRoleName())
                    at.eventually("the final retained row is selected", lambda: at.selected(last))
                    print(json.dumps({"files": 250_000, "lastVisible": last.name, "note": note}))
                    return
                if idle_seconds:
                    toggle = (lambda: desktop.send_signal(signal.SIGUSR2)) if idle_profile else None
                    print(json.dumps(sample_idle(desktop.pid, idle_seconds, toggle)))
                    if idle_profile:
                        at.eventually("idle CPU profile was written", lambda:
                                      idle_profile.with_name(f"{idle_profile.name}.0").stat().st_size)
                        return
                pixels = Pixels(window)
                try:
                    x, y, _, height = node.queryComponent().getExtents(at.at.WINDOW_COORDS)
                    px, py = x + 30, y + height // 2
                    pixels.move(px, py)
                    time.sleep(.65 if wheel_only or profile else .15)
                    select = pixels.latency((x + 4, y + 3, 90, 8), pixels.click)
                    at.eventually("item selected", lambda: row_name(1) in selected_items())
                    pixels.move(px + 10, py + 5)
                    time.sleep(.15)
                    wheel = []
                    if profile:
                        desktop.send_signal(signal.SIGUSR2)
                    try:
                        for index in range(100 if profile else 8):
                            if index:
                                time.sleep(.15)
                            wheel.append(pixels.latency((x + 8, y + 25, 122, 140),
                                                        lambda: pixels.click(5)))
                    finally:
                        if profile:
                            desktop.send_signal(signal.SIGUSR2)
                    if profile:
                        at.eventually("wheel CPU profile was written", lambda:
                                      profile.with_name(f"{profile.name}.0").stat().st_size)
                    if wheel_only or profile:
                        assert select is not None and all(n is not None for n in wheel), (select, wheel)
                        print(json.dumps({"files": COUNT, "mode": mode, "selectedMs": select,
                                          "wheelMs": wheel, "load": os.getloadavg()[0],
                                          "initialTreeReflow": reflowed, "privateSystemBus": True}))
                        return
                    at.key("Home")
                    at.eventually("first item visible again", lambda:
                                  any(n.name == row_name(1) for n in at.tree()))
                    if verify:
                        assert select is not None and all(n is not None for n in wheel), (select, wheel)
                    # Start beside the name in List and inside the empty right gutter in Icons.
                    start_x = 1262 if mode == "icons" else x + 300
                    end_x = x + 44
                    anchor_y = y + 4
                    pixels.move(start_x, anchor_y)
                    time.sleep(.12)
                    pixels.button(1, True)
                    try:
                        time.sleep(.1)
                        draw = pixels.latency((x + 160, y + height + 10, 70, 14),
                                              lambda: pixels.move(end_x, y + height * 3))
                        if verify:
                            at.eventually("rectangle selects while the pointer is held", lambda:
                                          {row_name(i) for i in range(1, 4)} <= set(selected_items()))
                    finally:
                        pixels.button(1, False)
                    if verify:
                        assert draw is not None, (x, y, height, selected_items())
                        at.eventually("rectangle selected the first three items", lambda:
                                      {row_name(i) for i in range(1, 4)} <= set(selected_items()))
                        columns = 1
                        if mode == "icons":
                            grid = at.named("Window Trial contents", "table")
                            columns = sum(
                                cell.getRoleName() == "table cell"
                                and cell.queryComponent().getExtents(at.at.WINDOW_COORDS)[1] == y
                                for cell in at.tree(grid)
                            )
                            assert columns > 1
                        verify_modifiers_and_scroll(pixels, mode, x, y, height, columns)
                    print(json.dumps({"files": COUNT, "mode": mode, "selectedMs": select,
                                      "wheelMs": wheel, "rectangleDrawMs": draw,
                                      "assertedRectangle": verify,
                                      "load": os.getloadavg()[0]}))
                finally:
                    pixels.close()
            except Exception:
                print((work / "desktop.log").read_text(), file=sys.stderr)
                raise
            finally:
                at.subprocess.run([executable, "--quit"], timeout=8, check=False)


def verify_modifiers_and_scroll(pixels, mode, x, y, h, columns):
    # Independently start a marquee with each additive modifier; the previous
    # band must remain selected while a lower row becomes selected.
    end = x + 45
    begin = 1262 if mode == "icons" else x + 300
    for modifier, row in (("Shift_L", 4), ("Control_L", 5)):
        retained = set(selected_items())
        added = row_name(row * columns + 1)
        assert added not in retained, (added, retained)
        with at.keycodes() as code, at.hold(code, [modifier]):
            pixels.move(begin, y + h * row + 5)
            pixels.button(1, True)
            time.sleep(.1)
            pixels.move(end, y + h * (row + 1) - 5)
            try:
                at.eventually(f"{modifier} adds to the selection while dragging", lambda:
                              retained | {added} <= set(selected_items()))
            finally:
                pixels.button(1, False)
        at.eventually(f"{modifier} retained the added row after release", lambda:
                      retained | {added} <= set(selected_items()))
    pixels.move(begin, y + 4)
    pixels.button(1, True)
    try:
        time.sleep(.1)
        pixels.move(end, 766)
        time.sleep(.3)
        old = pixels.read((x + 10, y + h, 130, 90))
        at.eventually("held pointer scrolls the viewport", lambda:
                      pixels.read((x + 10, y + h, 130, 90)) != old)
    finally:
        pixels.button(1, False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("mode", choices=["list", "icons"])
    parser.add_argument("--verify", action="store_true")
    parser.add_argument("--cap", action="store_true")
    parser.add_argument("--wheel-only", action="store_true", help="sample eight isolated wheel detents")
    parser.add_argument("--idle-seconds", type=int, default=0, help="sample process CPU before input")
    profile = parser.add_mutually_exclusive_group()
    profile.add_argument("--profile", type=Path, help="profile 100 wheel detents with libprofiler.so.0")
    profile.add_argument("--idle-profile", type=Path, help="profile only the stationary window")
    args = parser.parse_args()
    if args.idle_seconds < 0:
        parser.error("--idle-seconds must be nonnegative")
    if args.idle_profile and not args.idle_seconds:
        parser.error("--idle-profile requires --idle-seconds")
    try:
        run(str(args.executable.resolve()), args.mode, args.verify, args.cap, args.wheel_only,
            args.profile.resolve() if args.profile else None, args.idle_seconds,
            args.idle_profile.resolve() if args.idle_profile else None)
    except at.InitialTreeUnavailable as error:
        print(error, file=sys.stderr)
        sys.exit(75)
