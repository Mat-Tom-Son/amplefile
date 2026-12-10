"""Capture on-screen AT-SPI nodes in root-window pixel coordinates."""
from dataclasses import asdict, dataclass
import re
import time

import pyatspi as at
from gi.repository import Atspi, GLib

WIDTH, HEIGHT = 1440, 900


@dataclass
class Element:
    role: str
    name: str
    box: tuple[int, int, int, int] | None
    path: tuple[int, ...]
    showing: bool
    selected: bool
    focused: bool
    mapped: bool
    text: str = ""
    font_runs: list | None = None
    description: str = ""
    expanded: bool | None = None
    sensitive: bool = False

    def record(self):
        return asdict(self)


def on_screen(box):
    if not box:
        return False
    x, y, width, height = box
    return width >= 0 and height >= 0 and width + height > 0 and x < WIDTH and y < HEIGHT and x + width > 0 and y + height > 0


def read_text(node):
    try:
        text = node.queryText()
        count = min(text.characterCount, 8192)
        value = text.getText(0, count)
        runs = []
        offset = 0
        while offset < count:
            attributes, start, end = text.getAttributeRun(offset, True)
            attrs = dict(item.split(":", 1) for item in attributes if ":" in item and item)
            size = next((attrs[key] for key in ("size", "font-size", "css2:font-size") if key in attrs), None)
            family = next((attrs[key] for key in ("family-name", "font-family") if key in attrs), None)
            if size or family:
                runs.append({"start": start, "end": end, "size": size, "family": family})
            offset = max(offset + 1, end)
            if not attrs and end <= start:
                break
        return value, runs
    except (NotImplementedError, GLib.Error):
        return "", []


def elements(pid, detailed=False, mapped_sizes=None):
    while GLib.MainContext.default().iteration(False):
        pass
    desktop = at.Registry.getDesktop(0)
    desktop.clearCache()
    rows = []

    def walk(node, path, mapped=True):
        role, name = node.getRoleName(), node.name
        if role == "password text":
            name = ""
        states = node.getState()
        showing = states.contains(at.STATE_SHOWING)
        try:
            rect = node.queryComponent().getExtents(at.DESKTOP_COORDS)
            box = (rect.x, rect.y, rect.width, rect.height)
        except (NotImplementedError, GLib.Error):
            box = None
        if mapped_sizes is not None and role in ("frame", "window") and box:
            mapped = box[2:] in mapped_sizes
        text, fonts = ("", [])
        if detailed and showing and mapped and on_screen(box) and role != "password text":
            text, fonts = read_text(node)
        expanded = (True if states.contains(at.STATE_EXPANDED) else
                    False if states.contains(at.STATE_COLLAPSED) or states.contains(at.STATE_EXPANDABLE)
                    else None)
        rows.append(Element(role, name, box, path, showing, states.contains(at.STATE_SELECTED),
                            states.contains(at.STATE_FOCUSED), mapped, text, fonts,
                            node.description if detailed and role != "password text" else "", expanded,
                            states.contains(at.STATE_SENSITIVE)))
        for index in range(node.childCount):
            child = node.getChildAtIndex(index)
            if child is not None:
                walk(child, (*path, index), mapped)

    for index in range(desktop.childCount):
        app = desktop.getChildAtIndex(index)
        if app is not None and Atspi.Accessible.get_process_id(app) == pid:
            app.clearCache()
            walk(app, (index,))
    return rows


def accessible(element):
    node = at.Registry.getDesktop(0)
    for index in element.path:
        node = node.getChildAtIndex(index)
        if node is None:
            raise RuntimeError(f"{element.name!r} disappeared from the AT-SPI tree")
    return node


def wait(label, predicate, seconds=8):
    deadline = time.monotonic() + seconds
    problem = None
    while time.monotonic() < deadline:
        try:
            found = predicate()
            if found:
                return found
        except GLib.Error as error:
            problem = error
        time.sleep(0.075)
    raise RuntimeError(f"Timed out waiting for {label}" + (f" ({problem})" if problem else ""))


def get(rows, pattern, role=None, x=None):
    return [row for row in rows if row.showing and row.mapped and on_screen(row.box)
            and re.fullmatch(pattern, row.name, re.IGNORECASE)
            and (role is None or re.fullmatch(role, row.role))
            and (x is None or x[0] <= row.box[0] < x[1])]
