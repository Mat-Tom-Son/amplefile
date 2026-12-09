#!/usr/bin/python3
"""Drive Linux window behavior in a private Mutter or Niri session."""

import argparse
import ctypes as C
from contextlib import ExitStack, contextmanager
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

import journey
from journey import at

sys.path.insert(0, str(at.ROOT / "benchmarks/native/product-parity/worker-chat"))
from x11 import Display, WindowAttributes


class MutterInput:
    name = "org.gnome.Mutter.RemoteDesktop"
    base = "/org/gnome/Mutter/RemoteDesktop"

    def __init__(self):
        self.bus = at.Gio.bus_get_sync(at.Gio.BusType.SESSION)
        self.path, = self.call(self.base, self.name, "CreateSession").unpack()
        self.notify("Start")

    def call(self, path, interface, method, signature=None, *values):
        args = at.GLib.Variant(signature, values) if signature else None
        return self.bus.call_sync(self.name, path, interface, method, args, None,
                                  at.Gio.DBusCallFlags.NONE, 4000, None)

    def notify(self, method, signature=None, *values):
        return self.call(self.path, self.name + ".Session", method, signature, *values)

    def key(self, *chords):
        from gi.repository import Gdk
        for chord in chords:
            keys = [Gdk.keyval_from_name(key) for key in chord.split("+")]
            for key in keys:
                self.notify("NotifyKeyboardKeysym", "(ub)", key, True)
            time.sleep(.09)
            for key in reversed(keys):
                self.notify("NotifyKeyboardKeysym", "(ub)", key, False)
            time.sleep(.04)

    def close(self):
        self.notify("Stop")


class NiriInput:
    def __init__(self, runtime):
        os.environ["NIRI_SOCKET"] = str(at.eventually(
            "Niri IPC socket", lambda: next(iter(runtime.glob("niri.*.sock")), None), timeout=45
        ))
        self.display = Display()
        outer = at.eventually("the nested Niri output window", lambda:
                              self.display.client(None, (500, 350)), timeout=45)
        self.display.focus(outer)
        self.outer = WindowAttributes()
        self.display.attributes(self.display.display, outer, C.byref(self.outer))

    def key(self, *chords):
        self.display.key(*chords)

    @staticmethod
    def windows():
        return json.loads(subprocess.check_output(["niri", "msg", "-j", "windows"]))

    def focus(self, title):
        win = at.eventually(f"Niri sees {title}", lambda: next(
            (w for w in self.windows() if w["title"] == title), None), timeout=45)
        self.action("focus-window", "--id", str(win["id"]))
        return win["id"]

    @staticmethod
    def action(command, *args):
        subprocess.run(["niri", "msg", "action", command, *args], check=True)


@contextmanager
def compositor(name, evidence):
    with tempfile.TemporaryDirectory(prefix="w.", dir=at.ROOT / "target") as tmp, ExitStack() as stack:
        runtime = Path(tmp)
        os.environ["XDG_RUNTIME_DIR"] = tmp
        os.environ.pop("WAYLAND_DISPLAY", None)
        os.environ.pop("WAYLAND_SOCKET", None)
        os.environ.pop("NIRI_SOCKET", None)
        os.environ["XDG_SESSION_TYPE"] = "wayland"
        if name == "mutter":
            binary = ["mutter", "--wayland", "--headless", "--no-x11",
                      "--virtual-monitor=1440x900", "--wayland-display=gpui-lane"]
            os.environ["XDG_CURRENT_DESKTOP"] = "GNOME"
        else:
            config = evidence / "niri.kdl"
            config.write_text(
                "animations { off; }\n"
                "layout { gaps 0; default-column-width { proportion 0.5; }; focus-ring { off; }; "
                "border { off; }; }\n"
            )
            binary = ["niri", "-c", str(config)]
            os.environ["XDG_CURRENT_DESKTOP"] = "niri"
        trace = stack.enter_context((evidence / f"{name}.log").open("w"))
        stack.enter_context(at.process(*binary, stderr=trace, stdout=trace))
        socket = at.eventually("the private Wayland socket", lambda: next(
            (path for path in runtime.iterdir() if path.is_socket()
             and (path.name.startswith("wayland-") or path.name == "gpui-lane")), None), timeout=60)
        os.environ["WAYLAND_DISPLAY"] = socket.name
        os.environ["GDK_BACKEND"] = "wayland"
        if name == "mutter":
            subprocess.run(["gdbus", "wait", "--session", "--timeout", "25", MutterInput.name],
                           check=True)
            driver = MutterInput()
            stack.callback(driver.close)
        else:
            driver = NiriInput(runtime)
        yield driver


def niri_outbound(driver, row, folder, evidence, trace):
    receipt = evidence / "outbound"
    receipt.mkdir()
    with journey.show_fixture(receipt, "receive") as fixture:
        journey.wait_for_fixture(fixture)
        peer = driver.focus("External Drag Fixture")
        app = driver.focus("AmpleFile")
        driver.action("set-window-width", "--id", str(app), "45%")
        driver.action("set-window-width", "--id", str(peer), "40%")
        driver.action("center-visible-columns")
        geometry = driver.windows()
        (evidence / "drag-windows.json").write_text(json.dumps(geometry, indent=2))
        assert sum(w["layout"]["tile_size"][0] for w in geometry) <= driver.outer.width
        # Measure the native surface origin from the compositor's pointer event.
        # This accounts for the desktop's invisible client-side shadow area.
        time.sleep(.3)
        probe = driver.outer.x + 420, driver.outer.y + 430
        size = trace.stat().st_size
        driver.display.move(*probe)

        def motion():
            with trace.open("rb") as stream:
                stream.seek(size)
                recent = stream.read()
            events = re.findall(
                rb"wl_pointer#\d+\.(?:motion|enter)\([^\r\n]*, ([-\d.]+), ([-\d.]+)\)",
                recent,
            )
            return events[-1] if events else None

        local_x, local_y = at.eventually("pointer coordinates in the native Wayland surface", motion)
        row.clearCache()
        rx, ry = journey.left_side(row)
        source = round(probe[0] - float(local_x) + rx), round(probe[1] - float(local_y) + ry)
        destination = driver.outer.x + driver.outer.width - 180, driver.outer.y + 400
        driver.display.move(*source)
        driver.display.mouse(driver.display.display, 1, 1, 0)
        driver.display.sync(driver.display.display, 0)
        try:
            time.sleep(.15)
            driver.display.move(source[0] + 14, source[1])
            at.eventually("the compositor gets a Wayland source drag",
                          lambda: text_count(trace, ".start_drag(") >= 1)
            for i in range(1, 11):
                driver.display.move(*(a + (b - a) * i // 10 for a, b in zip(source, destination)))
                time.sleep(.04)
            time.sleep(.2)
        finally:
            driver.display.mouse(driver.display.display, 1, 0, 0)
            driver.display.sync(driver.display.display, 0)
        copied = receipt / "copy"
        at.eventually("the Wayland GTK peer received a file", copied.is_file)
        assert copied.read_text().splitlines() == [(folder / "File #1.txt").as_uri()]
        assert 'offer("x-special/gnome-copied-files")' in trace.read_text(errors="replace")
        print("The Wayland GTK peer received the escaped path from the native file window.")


def text_count(path, operation):
    return path.read_text(errors="replace").count(operation)


def popup_and_zoom(desktop, folder, evidence, driver):
    trace = evidence / "desktop.log"
    with trace.open("w") as log, at.process(desktop, folder, stderr=log):
        try:
            title = "AmpleFile"
            if isinstance(driver, NiriInput):
                driver.focus(title)
            row = at.eventually("the painted file row is exposed", lambda: next(
                (n for n in at.tree() if n.name == "File #1.txt" and n.getRoleName() == "list item"),
                None), timeout=50)
            before = journey.extents(row)[3]
            assert before > 0, before

            if isinstance(driver, MutterInput):
                # Mutter creates the virtual keyboard on its first input request.
                driver.key("Shift_L")
            at.eventually("Wayland sends keyboard focus", lambda: any(
                "wl_keyboard#" in line and ".enter(" in line
                for line in trace.read_text(errors="replace").splitlines()
            ), timeout=30)
            driver.key("Control_L+equal")

            def row_height():
                row.clearCache()
                return journey.extents(row)[3]
            at.eventually("zoomed file geometry on Wayland", lambda: row_height() > before)
            assert abs(row_height() - before * 1.2 ** .5) < 2
            driver.key("Control_L+0")
            at.eventually("Actual Size restores file geometry", lambda: row_height() == before)
            print("Zoom In and Actual Size changed Wayland file-row bounds by the expected scale.")

            driver.key("Control_L+j")
            at.eventually("the Agent creates an anchored xdg_popup",
                          lambda: text_count(trace, ".get_popup(") == 1)
            at.named("AmpleFile Agent", "frame")
            assert "set_anchor_rect(" in trace.read_text(errors="replace")
            assert "set_size(400, 560)" in trace.read_text(errors="replace")
            driver.key("Escape")
            at.eventually("the compositor popup is destroyed on Escape", lambda:
                          any("xdg_popup#" in line and ".destroy(" in line
                              for line in trace.read_text(errors="replace").splitlines()))
            print("The Agent used a 400 × 560 xdg_popup and dismissed it with Escape.")
            if isinstance(driver, NiriInput):
                niri_outbound(driver, row, folder, evidence, trace)
        finally:
            subprocess.run([desktop, "--quit"], check=True, timeout=20)


def modal_chooser(desktop, evidence):
    fixture = Path(__file__).with_name("wayland-parent.py")
    with at.process(sys.executable, fixture, stdout=subprocess.PIPE, text=True) as parent:
        import select
        assert select.select([parent.stdout], [], [], 20)[0], "the Wayland parent did not export"
        token = parent.stdout.readline().strip()
        assert token.startswith("wayland:"), token
        for modal in (False, True):
            case = evidence / ("modal" if modal else "non-modal")
            case.mkdir()
            trace = case / "picker.log"
            with at.chooser_backend(str(desktop), case) as backend:
                reply = at.ask_portal({"modal": at.GLib.Variant("b", modal)}, parent=token)
                at.eventually("the chooser attaches to its Wayland toplevel",
                              lambda: text_count(trace, ".set_parent_of(") == 1, timeout=30)
                supported = '"xdg_wm_dialog_v1"' in trace.read_text(errors="replace")
                expected = int(modal and supported)
                frame = at.named("Choose a File — AmpleFile", "frame")
                at.activate(at.named("Cancel", "button", frame))
                assert at.eventually("the chooser returned Cancel", reply)[0][0] == 1
                assert text_count(trace, ".set_modal()") == expected, trace
                assert backend.wait(timeout=20) == 0
        if supported:
            print("The chooser kept its exported parent and sent the hint only for modal=true.")
        else:
            print("The chooser kept its exported parent on a compositor without xdg-dialog-v1.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("desktop", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("compositor", choices=["mutter", "niri"])
    args = parser.parse_args()
    assert os.environ["HOME"].startswith(str(at.ROOT / "target/"))
    args.evidence.mkdir(exist_ok=True)
    folder = args.evidence / "Wayland Trial"
    folder.mkdir()
    (folder / "File #1.txt").touch()
    settings = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"]) / "native-window"
    settings.mkdir(parents=True)
    (settings / "tour-done.json").write_text("true")
    os.environ["WAYLAND_DEBUG"] = "client"
    os.environ["NO_AT_BRIDGE"] = "0"
    os.environ.setdefault("PYTHONDONTWRITEBYTECODE", "1")
    portal = at.PortalSettings({})
    with compositor(args.compositor, args.evidence) as driver, at.private_accessibility(portal.bus):
        modal_chooser(args.desktop.resolve(), args.evidence)
        popup_and_zoom(args.desktop.resolve(), folder, args.evidence, driver)


if __name__ == "__main__":
    main()
