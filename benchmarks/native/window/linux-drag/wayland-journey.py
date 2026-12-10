#!/usr/bin/python3
"""Drive Linux window behavior in a private Mutter or Niri session."""

import argparse
import ctypes as C
from contextlib import ExitStack, contextmanager
import json
import os
from pathlib import Path
import re
import shlex
import shutil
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

    def move_by(self, dx, dy):
        self.notify("NotifyPointerMotionRelative", "(dd)", dx, dy)

    def move(self, x, y):
        # The remote session has one 1440 × 900 output. Clip against its
        # origin to position the relative pointer without a screencast.
        self.move_by(-2000., -2000.)
        time.sleep(.06)
        self.move_by(float(x), float(y))

    def button(self, down):
        self.notify("NotifyPointerButton", "(ib)", 272, down)  # Linux BTN_LEFT.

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

    def move(self, x, y):
        self.display.move(x, y)

    def button(self, down):
        self.display.mouse(self.display.display, 1, int(down), 0)
        self.display.sync(self.display.display, 0)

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
    # The compositor appends its display and PID to the IPC socket name.
    # Keep that Unix socket path short while the larger evidence stays in target.
    with tempfile.TemporaryDirectory(prefix="amplefile-wayland.", dir="/tmp") as tmp, ExitStack() as stack:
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


def pointer_position(trace, move, coordinate, timeout=12, expected=None):
    offset = trace.stat().st_size
    move(*coordinate)

    def motion():
        with trace.open("rb") as stream:
            stream.seek(offset)
            recent = stream.read()
        events = re.findall(
            rb"wl_pointer#\d+\.(?:motion|enter)\([^\r\n]*, ([-\d.]+), ([-\d.]+)\)",
            recent,
        )
        for event in reversed(events):
            position = tuple(map(float, event))
            if expected is None or all(abs(a - b) < 1.5 for a, b in zip(position, expected)):
                return position
        return None

    return at.eventually("pointer coordinates in the Wayland surface", motion, timeout=timeout)


def surface_origin(trace, driver, probe):
    # Refocus can report a motion at the previous pointer position. Use two
    # samples whose local and output coordinates move by the same amount.
    for offset in (0, 18, 36):
        first = probe[0] + offset, probe[1]
        second = first[0] + 8, first[1] + 6
        try:
            x, y = pointer_position(trace, driver.move, first, timeout=2)
            pointer_position(trace, driver.move, second, timeout=2, expected=(x + 8, y + 6))
            return round(first[0] - x), round(first[1] - y)
        except AssertionError:
            continue
    raise AssertionError(f"could not locate the Wayland surface from {probe}")


def exposed_point(driver, trace, points):
    for point in points:
        try:
            x, y = pointer_position(trace, driver.move, point, timeout=.24)
            if x < 25 or y < 65:
                continue
            # Layout changes can leave a motion event for an earlier point in
            # flight. Confirm this surface receives the expected local delta.
            inside = point[0] + 8, point[1] + 6
            pointer_position(trace, driver.move, inside, timeout=.24, expected=(x + 8, y + 6))
        except AssertionError:
            continue
        return inside
    raise AssertionError(f"No exposed content from {trace.name} at {points}")


def floating_reference_drop(desktop, evidence, driver, mode, reference, *, dismiss=False):
    case = evidence / ("outside-click" if dismiss else f"incoming-{mode}")
    case.mkdir()
    if mode == "file":
        (case.parent / reference).touch()
    peer_trace = case / "gtk-peer.log"
    agent_trace = case / "agent.log"
    # Leave the peer's sides and the Agent's lower half reachable when
    # either window is on top in Mutter's automatic layout.
    options = ["--width", "1150"] if isinstance(driver, MutterInput) else []
    with (peer_trace.open("w") as peer_log,
          journey.show_fixture(case, mode, *options, stderr=peer_log) as peer,
          agent_trace.open("w") as log):
        journey.wait_for_fixture(peer)
        with ExitStack() as instances:
            instances.enter_context(at.process(desktop, "--agent", stderr=log))
            try:
                if isinstance(driver, MutterInput):
                    driver.key("Shift_L")
                agent = at.named("AmpleFile Agent", "frame")
                assert text_count(agent_trace, ".get_popup(") == 0
                at.eventually("the floating Agent receives keyboard focus", lambda:
                              re.search(r"wl_keyboard#\d+\.enter\(", agent_trace.read_text()))

                if isinstance(driver, NiriInput):
                    windows = driver.windows()
                    peer_id = next(w["id"] for w in windows if w["title"] == "External Drag Fixture")
                    agent_id = next(w["id"] for w in windows
                                    if (w["app_id"] or "").startswith("com.amplefile.desktop"))
                    driver.action("move-window-to-floating", "--id", str(peer_id))
                    driver.action("move-window-to-floating", "--id", str(agent_id))
                    driver.action("set-window-width", "--id", str(peer_id), "300")
                    driver.action("move-floating-window", "--id", str(peer_id), "--x", "50", "--y", "120")
                    driver.action("move-floating-window", "--id", str(agent_id), "--x", "700", "--y", "80")
                    left, top = driver.outer.x, driver.outer.y
                else:
                    left, top = 0, 0

                points = [(left + x, top + y) for y in (410, 525, 320, 640, 215)
                          for x in (175, 375, 575, 775, 975, 1175, 1340)]
                source = exposed_point(driver, peer_trace, points)
                if dismiss:
                    driver.move(*source)
                    driver.button(True)
                    driver.button(False)
                    at.eventually("an outside click dismisses the floating Agent", lambda:
                                  re.search(r"xdg_toplevel#\d+\.destroy\(", agent_trace.read_text()),
                                  timeout=3)
                    print("An outside click dismissed the floating Agent.")
                    return
                farthest = sorted(points, key=lambda p: (
                    abs(p[1] - source[1]) if isinstance(driver, MutterInput) else 0,
                    abs(p[0] - source[0]),
                ), reverse=True)
                destination = exposed_point(driver, agent_trace, farthest)
                pointer_position(peer_trace, driver.move, source)
                before_press = agent_trace.stat().st_size
                if isinstance(driver, NiriInput):
                    # GTK 3 uses the most recent seat serial to start a drag.
                    # Focus the source just before pressing so its focus event
                    # cannot replace the serial of the press.
                    driver.action("focus-window", "--id", str(peer_id))
                driver.button(True)
                try:
                    time.sleep(.08)
                    if isinstance(driver, MutterInput):
                        driver.move_by(16., 0.)
                    else:
                        driver.move(source[0] + 16, source[1])
                    at.eventually("the independent client starts a Wayland drag", lambda:
                                  text_count(peer_trace, ".start_drag(") == 1)
                    if isinstance(driver, MutterInput):
                        driver.move_by(destination[0] - source[0] - 16., destination[1] - source[1])
                    else:
                        driver.move(*destination)
                    at.named("Drop to Add. Files, folders, or links", "status bar", agent)
                    sequence = agent_trace.read_bytes()[before_press:]
                    blur = re.search(rb"wl_keyboard#\d+\.leave\(", sequence)
                    enter = re.search(rb"wl_data_device#\d+\.enter\(", sequence)
                    assert blur and enter and blur.start() < enter.start()
                    time.sleep(.7)
                    at.named("Drop to Add. Files, folders, or links", "status bar", agent)
                finally:
                    before_drop = agent_trace.stat().st_size
                    driver.button(False)
                at.eventually("the compositor delivers the drop", lambda:
                              re.search(rb"wl_data_device#\d+\.drop\(",
                                        agent_trace.read_bytes()[before_drop:]))

                def closed_or_focused():
                    events = re.findall(rb"xdg_toplevel#\d+\.(destroy)\(|wl_keyboard#\d+\.(enter|leave)\(",
                                        agent_trace.read_bytes()[before_press:])
                    closed, focus = events[-1]
                    return closed or (focus if focus == b"enter" else None)

                aftermath = at.eventually("the dropped Agent closes or regains focus", closed_or_focused)
                if aftermath == b"destroy":
                    instances.enter_context(at.process(desktop, "--agent", stderr=log))
                    if isinstance(driver, MutterInput):
                        driver.key("Shift_L")
                    agent = at.named("AmpleFile Agent", "frame")
                at.eventually("the drop appears as an Agent reference", lambda: any(
                    reference in node.name or reference in (node.description or "") for node in at.tree(agent)
                ))
                print(f"The floating Agent stayed open over the Wayland {mode} drag and staged the reference.")
            finally:
                subprocess.run([desktop, "--quit"], check=True, timeout=20)


def verify_outbound(receipt, folder, trace):
    copied = receipt / "copy"
    at.eventually("the Wayland GTK peer received a file", copied.is_file)
    assert copied.read_text().splitlines() == [(folder / "File #1.txt").as_uri()]
    protocol = trace.read_text(errors="replace")
    assert 'offer("x-special/gnome-copied-files")' in protocol
    assert set(re.findall(r"wl_data_source#\d+\.set_actions\((\d+)\)", protocol)) == {"1"}
    print("The Wayland GTK peer received the escaped path from the native file window.")


def mutter_outbound(driver, row, folder, evidence, trace):
    # The maximized GTK peer was mapped first. Its right edge stays visible
    # when the file window takes focus at the start of the drag.
    probe = (150, 200)
    local_x, local_y = pointer_position(trace, driver.move, probe)
    row.clearCache()
    rx, ry = journey.left_side(row)
    source = round(probe[0] - local_x + rx), round(probe[1] - local_y + ry)
    destination = (1405, 420)
    before = text_count(trace, ".start_drag(")
    pointer_position(evidence / "gtk-peer.log", driver.move, destination)
    driver.move(*source)
    time.sleep(.15)
    driver.button(True)
    try:
        time.sleep(.15)
        driver.move_by(16., 0.)
        at.eventually("Mutter receives a Wayland source drag",
                      lambda: text_count(trace, ".start_drag(") == before + 1)
        dx = (destination[0] - source[0] - 16) / 12
        dy = (destination[1] - source[1]) / 12
        for _ in range(12):
            driver.move_by(dx, dy)
            time.sleep(.05)
        time.sleep(.25)
    finally:
        driver.button(False)
    verify_outbound(evidence / "outbound", folder, trace)


def niri_outbound(driver, row, folder, evidence, trace, repeat):
    receipt = evidence / "outbound"
    receipt.mkdir()
    with journey.show_fixture(receipt, "receive") as fixture:
        journey.wait_for_fixture(fixture)
        niri_drag_to_peer(driver, row, evidence, trace, "External Drag Fixture")
        verify_outbound(receipt, folder, trace)
        if repeat:
            check_drag_recovery(evidence, receipt)
            niri_drag_to_peer(driver, row, evidence, trace, "External Drag Fixture")
            verify_outbound(receipt, folder, trace)


def niri_drag_to_peer(driver, row, evidence, trace, title):
    peer = driver.focus(title)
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
    local_x, local_y = pointer_position(trace, driver.move, probe)
    row.clearCache()
    rx, ry = journey.left_side(row)
    source = round(probe[0] - local_x + rx), round(probe[1] - local_y + ry)
    destination = driver.outer.x + driver.outer.width - 180, driver.outer.y + 400
    before = text_count(trace, ".start_drag(")
    driver.move(*source)
    driver.button(True)
    try:
        time.sleep(.15)
        driver.move(source[0] + 14, source[1])
        at.eventually("the compositor gets a Wayland source drag",
                      lambda: text_count(trace, ".start_drag(") == before + 1)
        for i in range(1, 11):
            driver.move(*(a + (b - a) * i // 10 for a, b in zip(source, destination)))
            time.sleep(.04)
        time.sleep(.2)
    finally:
        driver.button(False)


def terminal_drop(desktop, folder, evidence, driver):
    receipt = evidence / "terminal-input"
    ready = evidence / "terminal-ready"
    title = "Terminal Drop Fixture"
    script = 'touch "$1"; IFS= read -r line && printf "%s" "$line" > "$2"'
    trace = evidence / "desktop.log"
    with trace.open("w") as log, at.process(desktop, folder, stderr=log):
        try:
            driver.focus("AmpleFile")
            row = at.named("File #1.txt", "table row")
            with ((evidence / "foot.log").open("w") as terminal_log,
                  at.process("foot", "--title", title, "--term", "xterm-256color", "--hold",
                             "/bin/sh", "-c", script, "sh", ready, receipt, stderr=terminal_log)):
                at.eventually("the terminal has a reader on its PTY", ready.is_file)
                niri_drag_to_peer(driver, row, evidence, trace, title)
                driver.focus(title)
                driver.key("Return")
                at.eventually("the terminal receives the escaped path", lambda:
                              receipt.is_file() and receipt.stat().st_size > 0)
                input_line = receipt.read_text()
                assert shlex.split(input_line) == [str(folder / "File #1.txt")], repr(input_line)
                print("foot received the escaped file path through its native Wayland drop target.")
        finally:
            subprocess.run([desktop, "--quit"], check=True, timeout=20)


def text_count(path, operation):
    return path.read_text(errors="replace").count(operation)


def verify_destroyed_popup_stops_committing(trace):
    content = trace.read_text(errors="replace")
    role = re.search(r"xdg_surface#(\d+)\.get_popup\(new id xdg_popup#(\d+),", content)
    assert role, "missing xdg_popup creation in the Wayland trace"
    shell, popup = role.groups()
    surface = re.search(rf"\.get_xdg_surface\(new id xdg_surface#{shell}, wl_surface#(\d+)\)", content)
    assert surface, "missing wl_surface for the destroyed popup"
    surface = surface[1]
    after_role = content.split(f"xdg_popup#{popup}.destroy()", 1)[1]
    after_role = after_role.split(f"wl_surface#{surface}.destroy()", 1)[0]
    assert f"wl_surface#{surface}.commit()" not in after_role
    assert f"wl_surface#{surface}.attach(" not in after_role


def pointer_popup(desktop, trace, driver, faults=None):
    frame = at.named("AmpleFile", "frame")
    menu_bar = at.named("Application Menu", "menu bar", frame)
    view = at.named("View", "menu item", menu_bar)
    if isinstance(driver, NiriInput):
        driver.focus("AmpleFile")
        probe = driver.outer.x + 420, driver.outer.y + 430
    else:
        probe = (150, 200)
    origin = surface_origin(trace, driver, probe)

    def click(node):
        x, y, width, height = journey.extents(node)
        x, y = x + width // 2, y + height // 2
        pointer_position(trace, driver.move, (origin[0] + x, origin[1] + y), expected=(x, y))
        driver.button(True)
        time.sleep(.08)
        driver.button(False)

    click(view)
    item = at.named("Toggle AmpleFile Agent", "menu item", at.named("View", "menu"))
    before = trace.stat().st_size
    if faults:
        (faults / "reject-popup").touch()
    click(item)

    def press_used_for_grab():
        events = trace.read_bytes()[before:]
        press = re.search(rb"wl_pointer#\d+\.button\((\d+), \d+, 272, 1\)", events)
        return press and re.search(rb"xdg_popup#\d+\.grab\(wl_seat#\d+, " + press[1] + rb"\)", events)

    at.eventually("the pointer-opened Agent uses the pointer press serial", press_used_for_grab)
    if faults:
        at.eventually("the compositor configure was replaced with popup_done",
                      (faults / "popup-rejected").is_file)
        at.eventually("the rejected Agent reopens as a toplevel", lambda:
                      b".get_toplevel(" in trace.read_bytes()[before:])
    at.named("AmpleFile Agent", "frame")
    subprocess.run([desktop, "--agent"], check=True, timeout=10)
    at.eventually("the Agent closes after the second toggle", lambda: not any(
        node.name == "AmpleFile Agent" and node.getRoleName() == "frame" for node in at.tree()
    ))
    if faults:
        print("An early popup_done reopened the pointer-opened Agent as a floating window.")
    else:
        print("A pointer click opened the Agent using the press serial from the same gesture.")


def check_drag_recovery(evidence, receipt):
    at.eventually("the compositor drag completion was withheld",
                  (evidence / "faults" / "drag-completion-withheld").is_file)
    (receipt / "copy").unlink()


def local_drag_leave(desktop, row, trace, driver):
    file_id = driver.focus("AmpleFile")
    driver.action("set-window-width", "--id", str(file_id), "45%")
    driver.action("center-visible-columns")
    subprocess.run([desktop, "--agent"], check=True, timeout=10)
    agent = at.named("AmpleFile Agent", "frame")
    agent_id = at.eventually("Niri mapped the separate Agent window", lambda: next(
        (win["id"] for win in driver.windows() if win["id"] != file_id
         and (win["app_id"] or "").startswith("com.amplefile.desktop")), None))
    driver.action("move-window-to-floating", "--id", str(agent_id))
    driver.action("move-floating-window", "--id", str(agent_id), "--x", "800", "--y", "100")
    driver.action("focus-window", "--id", str(agent_id))
    probe = driver.outer.x + 350, driver.outer.y + 430
    x, y = surface_origin(trace, driver, probe)
    row.clearCache()
    rx, ry = journey.left_side(row)
    source = x + rx, y + ry
    agent_point = driver.outer.x + 1060, driver.outer.y + 400
    before = text_count(trace, ".start_drag(")

    def overlay():
        return any(node.name.startswith("Drop to Add") and node.getRoleName() == "status bar"
                   for node in at.tree(agent))

    driver.move(*source)
    driver.button(True)
    try:
        time.sleep(.05)
        driver.move(source[0] + 18, source[1])
        at.eventually("the local file drag started",
                      lambda: text_count(trace, ".start_drag(") == before + 1)
        # Hold keyboard focus on the Agent to exercise local drag leave
        # and re-entry independently of the floating window's blur grace.
        driver.action("focus-window", "--id", str(agent_id))
        driver.move(*agent_point)
        at.eventually("the local file drag lights the Agent overlay", overlay)
        past_overlay = trace.stat().st_size
        driver.move(*source)
        at.eventually("the compositor reports leaving the local drop target", lambda:
                      re.search(rb"wl_data_device#\d+\.leave\(", trace.read_bytes()[past_overlay:]))
        at.eventually("the local file drag clears the Agent overlay on leave", lambda: not overlay())
        driver.move(*agent_point)
        at.eventually("the same drag can enter the Agent again", overlay)
    finally:
        driver.move(*source)
        driver.button(False)
        driver.action("focus-window", "--id", str(file_id))
    at.eventually("the floating Agent closed after the local drag", lambda: not any(
        node.name == "AmpleFile Agent" and node.getRoleName() == "frame" for node in at.tree()
    ))
    print("The local file drag cleared the Agent highlight on leave and kept the drag active.")


def popup_and_zoom(desktop, folder, evidence, driver):
    trace = evidence / "desktop.log"
    faults = evidence / "faults"
    faults.mkdir()
    fault_driver = Path(__file__).with_name("wayland-faults.py")
    with ((faults / "relay.log").open("w") as relay_log,
          at.process(sys.executable, fault_driver, faults, stdout=subprocess.PIPE,
                     stderr=relay_log, text=True) as relay,
          trace.open("w") as log):
        journey.wait_for_fixture(relay)
        env = {**os.environ, "WAYLAND_DISPLAY": "faults"}
        with at.process(desktop, folder, stderr=log, env=env):
            drive_popup_and_zoom(desktop, folder, evidence, driver, trace, faults)


def drive_popup_and_zoom(desktop, folder, evidence, driver, trace, faults):
    try:
        title = "AmpleFile"
        if isinstance(driver, NiriInput):
            driver.focus(title)
        row = at.eventually("the painted file row is exposed", lambda: next(
            (n for n in at.tree() if n.name == "File #1.txt" and n.getRoleName() == "table row"),
            None), timeout=50)
        before = journey.extents(row)[3]
        assert before > 0, before
        # GNOME can direct drops to the newest wl_data_device on the seat.
        # The real file window installs file clipboard support during startup.
        assert text_count(trace, ".get_data_device(") == 1, "Clipboard and drag must share the data device"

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
        verify_destroyed_popup_stops_committing(trace)
        print("The Agent used a 400 × 560 xdg_popup and dismissed it with Escape.")
        pointer_popup(desktop, trace, driver)
        pointer_popup(desktop, trace, driver, faults)
        if isinstance(driver, NiriInput):
            local_drag_leave(desktop, row, trace, driver)
        (faults / "lose-drag-completion").touch()
        if isinstance(driver, NiriInput):
            niri_outbound(driver, row, folder, evidence, trace, repeat=True)
        else:
            mutter_outbound(driver, row, folder, evidence, trace)
            check_drag_recovery(evidence, evidence / "outbound")
            mutter_outbound(driver, row, folder, evidence, trace)
        print("A new pointer gesture recovered after the compositor's drag completion was lost.")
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
    parser.add_argument("--terminal", action="store_true")
    args = parser.parse_args()
    if args.terminal and args.compositor != "niri":
        parser.error("the foot terminal fixture uses nested Niri")
    if args.terminal and not shutil.which("foot"):
        print("blocked: needs foot for the native Wayland terminal drop")
        sys.exit(77)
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
        if args.terminal:
            terminal_drop(args.desktop.resolve(), folder, args.evidence, driver)
            return
        modal_chooser(args.desktop.resolve(), args.evidence)
        with ExitStack() as peers:
            if isinstance(driver, MutterInput):
                receipt = args.evidence / "outbound"
                receipt.mkdir()
                trace = args.evidence / "gtk-peer.log"
                log = peers.enter_context(trace.open("w"))
                peer = peers.enter_context(journey.show_fixture(receipt, "receive", "--maximize", stderr=log))
                journey.wait_for_fixture(peer)
                at.eventually("Mutter maximizes the GTK peer on the virtual output", lambda:
                              ".configure(1440, 900" in trace.read_text(errors="replace"))
            popup_and_zoom(args.desktop.resolve(), folder, args.evidence, driver)
        floating_reference_drop(args.desktop.resolve(), args.evidence, driver,
                                "file", "Dropped Reference #1.txt", dismiss=True)
        for mode, reference in [
            ("file", "Dropped Reference #1.txt"),
            ("text", "https://example.org/plain"),
            ("uris", "https://example.org/uri?id=1"),
        ]:
            floating_reference_drop(args.desktop.resolve(), args.evidence, driver, mode, reference)


if __name__ == "__main__":
    main()
