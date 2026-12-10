#!/usr/bin/python3
"""Walk the real AT-SPI tree on an isolated X11 display and D-Bus session."""

import ctypes as c
import errno
import hashlib
import json
import os
import runpy
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import uuid
from contextlib import contextmanager
from pathlib import Path
from xml.sax.saxutils import escape

import pyatspi as at
from gi.repository import Gio, GLib

# Other journeys load this driver by filename with runpy.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from portal_settings import PortalSettings, portal_frontend

ROOT = Path(__file__).resolve().parents[3]
PORTAL_PATH = "/org/freedesktop/portal/desktop"
PICKER_REQUEST = PORTAL_PATH + "/request/parity/choose"
PICKER_BUS = "org.freedesktop.impl.portal.desktop.amplefile_native"
PICKER_INTERFACE = "org.freedesktop.impl.portal.FileChooser"
observed_frame = False


class InitialTreeUnavailable(RuntimeError):
    pass


@contextmanager
def process(*args, fresh_tree=False, **options):
    global observed_frame
    if fresh_tree or Path(args[0]).name == "amplefile-desktop":
        # A deliberate relaunch has its own AT-SPI startup, even on the same bus.
        observed_frame = False
    child = subprocess.Popen(args, start_new_session=True, **options)
    try:
        yield child
    finally:
        try:
            os.killpg(child.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            child.wait()


@contextmanager
def hold_desktop_engine(desktop, profile):
    """Pause only the Engine child of the disposable desktop for one UI frame."""
    profile = profile.resolve()

    def child_engine():
        for task in Path(f"/proc/{desktop.pid}/task").iterdir():
            try:
                children = (task / "children").read_text().split()
            except FileNotFoundError:
                continue
            for child in children:
                try:
                    command = Path(f"/proc/{child}/cmdline").read_bytes().split(b"\0")
                except FileNotFoundError:
                    continue
                if (len(command) > 2 and Path(os.fsdecode(command[0])).name == "amplefile-engine"
                        and command[1] == b"--desktop-state-root"
                        and Path(os.fsdecode(command[2])).resolve() == profile):
                    return int(child)
        return None

    pid = eventually("the disposable desktop owns an Engine process", child_engine)
    fd = os.pidfd_open(pid)
    try:
        signal.pidfd_send_signal(fd, signal.SIGSTOP)
        try:
            yield
        finally:
            signal.pidfd_send_signal(fd, signal.SIGCONT)
    finally:
        os.close(fd)


def eventually(description, predicate, timeout=12):
    end = time.monotonic() + timeout
    last = None
    while time.monotonic() < end:
        try:
            result = predicate()
            if result:
                return result
        except InitialTreeUnavailable:
            raise
        except (GLib.Error, RuntimeError, FileNotFoundError) as error:
            last = error
        time.sleep(0.08)
    raise AssertionError(f"{description}: {last}")


def walk(node):
    yield node
    # An app can embed on the registry before its first window tree arrives.
    if node.getRole() == at.ROLE_APPLICATION:
        node.clearCache()
    for index in range(node.childCount):
        child = node.getChildAtIndex(index)
        if child is not None:
            yield from walk(child)


def tree(scope=None):
    while GLib.MainContext.default().iteration(False):
        pass
    root = scope if scope is not None else at.Registry.getDesktop(0)
    root.clearCache()
    return list(walk(root))


def named(label, role, scope=None, description=None):
    roles = (role,) if isinstance(role, str) else role

    def find():
        global observed_frame
        nodes = tree(scope)
        observed_frame |= any(node.getRoleName() == "frame" for node in nodes)
        matches = [n for n in nodes if n.name == label and n.getRoleName() in roles
                   and (description is None or n.description == description)]
        return matches[0] if len(matches) == 1 else None

    try:
        return eventually(f"{role} {label!r}", find)
    except AssertionError as error:
        try:
            actual = [(n.getRoleName(), n.name) for n in tree(scope)]
        except GLib.Error:
            actual = [(n.getRoleName(), n.name) for n in tree()]
        if not observed_frame and actual and all(
            kind in ("desktop frame", "application") for kind, _ in actual
        ):
            raise InitialTreeUnavailable(f"The initial AT-SPI window tree did not arrive. {actual}") from error
        raise AssertionError(f"{error}\n{actual[:120]}") from error


def activate(node):
    def action_interface():
        node.clearCache()
        action = node.queryAction()
        return action if action.nActions else None

    action = eventually(f"action available for {node.name!r}", action_interface)
    assert action.doAction(0), node


def has_state(node, state):
    node.clearCache()
    return node.getState().contains(state)


def controls(node, target):
    return any(
        relation.getRelationType() == at.RELATION_CONTROLLER_FOR
        and any(relation.getTarget(i) == target for i in range(relation.getNTargets()))
        for relation in node.getRelationSet()
    )


@contextmanager
def announcements():
    received = []

    def capture(event):
        received.append((str(event.any_data), event.detail1))

    def heard(text, priority):
        def delivered():
            while GLib.MainContext.default().iteration(False):
                pass
            if (text, priority) not in received:
                raise RuntimeError(f"Received announcements: {received}")
            return True

        eventually(f"announcement {text!r} with AT-SPI priority {priority}", delivered)

    at.Registry.registerEventListener(capture, "object:announcement")
    try:
        yield heard
    finally:
        at.Registry.deregisterEventListener(capture, "object:announcement")


@contextmanager
def keycodes():
    x = c.CDLL("libX11.so.6")
    x.XOpenDisplay.argtypes = [c.c_char_p]
    x.XOpenDisplay.restype = c.c_void_p
    x.XStringToKeysym.argtypes = [c.c_char_p]
    x.XStringToKeysym.restype = c.c_ulong
    x.XKeysymToKeycode.argtypes = [c.c_void_p, c.c_ulong]
    x.XKeysymToKeycode.restype = c.c_ubyte
    x.XCloseDisplay.argtypes = [c.c_void_p]
    display = x.XOpenDisplay(None)
    assert display
    try:
        def code(name):
            result = x.XKeysymToKeycode(display, x.XStringToKeysym(name.encode()))
            assert result, name
            return result
        yield code
    finally:
        x.XCloseDisplay(display)


@contextmanager
def hold(code, modifiers):
    held = [code(modifier) for modifier in modifiers]
    for press in held:
        at.Registry.generateKeyboardEvent(press, None, at.KEY_PRESS)
    try:
        yield
    finally:
        for release in reversed(held):
            at.Registry.generateKeyboardEvent(release, None, at.KEY_RELEASE)


def key(symbol, *modifiers):
    with keycodes() as code, hold(code, modifiers):
        at.Registry.generateKeyboardEvent(code(symbol), None, at.KEY_PRESSRELEASE)


def pointer(node, kind, *modifiers):
    x, y, width, height = node.queryComponent().getExtents(at.DESKTOP_COORDS)
    assert width > 0 and height > 0, node
    with keycodes() as code, hold(code, modifiers):
        at.Registry.generateMouseEvent(x + width // 2, y + height // 2, kind)



def focused(node):
    return has_state(node, at.STATE_FOCUSED)


def selected(node):
    return node.getState().contains(at.STATE_SELECTED)


def value(node):
    text = node.queryText()
    return text.getText(0, text.characterCount)


def focus_window(title, size=None, expected_size=None):
    """Give mapped windows the focus a window manager supplies outside Xvfb."""
    x = c.CDLL("libX11.so.6")
    display_type = c.c_void_p
    xid = c.c_ulong
    x.XOpenDisplay.argtypes = [c.c_char_p]
    x.XOpenDisplay.restype = display_type
    x.XDefaultRootWindow.argtypes = [display_type]
    x.XDefaultRootWindow.restype = xid
    x.XQueryTree.argtypes = [display_type, xid, c.POINTER(xid), c.POINTER(xid),
                             c.POINTER(c.POINTER(xid)), c.POINTER(c.c_uint)]
    x.XFetchName.argtypes = [display_type, xid, c.POINTER(c.c_char_p)]
    x.XFree.argtypes = [c.c_void_p]
    class ClassHint(c.Structure):
        _fields_ = [("name", c.c_void_p), ("kind", c.c_void_p)]
    x.XGetClassHint.argtypes = [display_type, xid, c.POINTER(ClassHint)]
    x.XSetInputFocus.argtypes = [display_type, xid, c.c_int, c.c_ulong]
    x.XClearArea.argtypes = [display_type, xid, c.c_int, c.c_int, c.c_uint, c.c_uint, c.c_int]
    x.XResizeWindow.argtypes = [display_type, xid, c.c_uint, c.c_uint]
    x.XWarpPointer.argtypes = [display_type, xid, xid, c.c_int, c.c_int,
                              c.c_uint, c.c_uint, c.c_int, c.c_int]
    x.XGetImage.argtypes = [display_type, xid, c.c_int, c.c_int, c.c_uint,
                            c.c_uint, c.c_ulong, c.c_int]
    x.XGetImage.restype = c.c_void_p
    x.XGetPixel.argtypes = [c.c_void_p, c.c_int, c.c_int]
    x.XGetPixel.restype = c.c_ulong
    x.XDestroyImage.argtypes = [c.c_void_p]
    x.XGetGeometry.argtypes = [display_type, xid, c.POINTER(xid), c.POINTER(c.c_int),
                               c.POINTER(c.c_int), *[c.POINTER(c.c_uint)] * 4]
    x.XCloseDisplay.argtypes = [display_type]
    x.XSync.argtypes = [display_type, c.c_int]
    error_handler = c.CFUNCTYPE(c.c_int, display_type, c.c_void_p)
    x.XSetErrorHandler.argtypes = [error_handler]
    errors = []

    @error_handler
    def ignored_error(_display, _error):
        errors.append(True)
        return 0

    x.XSetErrorHandler(ignored_error)
    display = x.XOpenDisplay(None)
    assert display, "Xvfb display is unavailable"
    try:
        def find():
            root = x.XDefaultRootWindow(display)
            actual_root = xid()
            parent = xid()
            children = c.POINTER(xid)()
            count = c.c_uint()
            x.XQueryTree(display, root, c.byref(actual_root), c.byref(parent),
                         c.byref(children), c.byref(count))
            try:
                preview_windows = []
                for window in children[:count.value] if children else ():
                    name = c.c_char_p()
                    if x.XFetchName(display, window, c.byref(name)) and name.value:
                        try:
                            if title in name.value.decode("utf-8", "replace"):
                                return window
                        finally:
                            x.XFree(name)
                    if title == "AmpleFile":
                        hint = ClassHint()
                        if x.XGetClassHint(display, window, c.byref(hint)):
                            try:
                                if any(value and c.string_at(value) == b"com.amplefile.desktop.rust-development"
                                       for value in (hint.name, hint.kind)):
                                    preview_windows.append(window)
                            finally:
                                x.XFree(hint.name)
                                x.XFree(hint.kind)
                if len(preview_windows) == 1:
                    return preview_windows[0]
            finally:
                if children:
                    x.XFree(children)
            return 0

        def focus_mapped():
            window = find()
            if not window:
                return None
            errors.clear()
            x.XSetInputFocus(display, window, 2, 0)
            # The private display has no WM to expose the mapped window.
            x.XClearArea(display, window, 0, 0, 0, 0, 1)
            x.XSync(display, 0)
            return window if not errors else None

        window = eventually(f"mapped X11 window {title!r}", focus_mapped, timeout=30)
        pointer_x = 400

        def painted():
            nonlocal pointer_x
            # X11 can map a window while its backing store is still black.
            # Move the pointer as a foreground session does to wake drawing.
            image = x.XGetImage(display, window, 24, 24, 16, 16, c.c_ulong(-1).value, 2)
            if image:
                try:
                    if any(x.XGetPixel(image, col, row) & 0xffffff
                           for row in range(16) for col in range(16)):
                        return True
                finally:
                    x.XDestroyImage(image)
            x.XWarpPointer(display, 0, window, 0, 0, 0, 0, pointer_x, 280)
            x.XSync(display, 0)
            pointer_x = 410 if pointer_x == 400 else 400
            return False

        eventually(f"first paint of X11 window {title!r}", painted, timeout=30)
        if size:
            x.XResizeWindow(display, window, *size)
            x.XSync(display, 0)
            if errors:
                raise AssertionError(f"could not resize X11 window {title!r} to {size}")
        if expected_size:
            root = xid()
            left, top = c.c_int(), c.c_int()
            width, height = c.c_uint(), c.c_uint()
            border, depth = c.c_uint(), c.c_uint()
            assert x.XGetGeometry(display, window, c.byref(root), c.byref(left), c.byref(top),
                                  c.byref(width), c.byref(height), c.byref(border), c.byref(depth))
            assert (width.value, height.value) == expected_size, (width.value, height.value)
        return window
    finally:
        x.XCloseDisplay(display)


@contextmanager
def x11_parent():
    # Listen for the EWMH request on the root of the already-private Xvfb.
    # A window manager would receive the same message on this event mask.
    display, xid = c.c_void_p, c.c_ulong
    head = [("type", c.c_int), ("serial", c.c_ulong), ("send_event", c.c_int), ("display", display)]

    class Mapped(c.Structure):
        _fields_ = head + [("event", xid), ("window", xid), ("override_redirect", c.c_int)]

    class MapRequest(c.Structure):
        _fields_ = head + [("parent", xid), ("window", xid)]

    class ClassHint(c.Structure):
        _fields_ = [("instance", c.c_void_p), ("window_class", c.c_void_p)]

    class ClientMessage(c.Structure):
        _fields_ = head + [("window", xid), ("message_type", xid), ("format", c.c_int),
                           ("data", c.c_long * 5)]

    class Event(c.Union):
        _fields_ = [("type", c.c_int), ("mapped", Mapped), ("map_request", MapRequest),
                    ("client", ClientMessage),
                    ("storage", c.c_long * 24)]

    x = c.CDLL("libX11.so.6")
    x.XOpenDisplay.argtypes, x.XOpenDisplay.restype = [c.c_char_p], display
    x.XCloseDisplay.argtypes = [display]
    x.XDefaultRootWindow.argtypes, x.XDefaultRootWindow.restype = [display], xid
    x.XCreateSimpleWindow.argtypes = [display, xid, c.c_int, c.c_int, c.c_uint, c.c_uint,
                                     c.c_uint, c.c_ulong, c.c_ulong]
    x.XCreateSimpleWindow.restype = xid
    x.XMapWindow.argtypes = [display, xid]
    x.XSelectInput.argtypes = [display, xid, c.c_long]
    x.XSync.argtypes = [display, c.c_int]
    x.XPending.argtypes = [display]
    x.XNextEvent.argtypes = [display, c.POINTER(Event)]
    x.XInternAtom.argtypes, x.XInternAtom.restype = [display, c.c_char_p, c.c_int], xid
    x.XGetTransientForHint.argtypes = [display, xid, c.POINTER(xid)]
    x.XGetClassHint.argtypes = [display, xid, c.POINTER(ClassHint)]
    x.XFree.argtypes = [c.c_void_p]

    connection = x.XOpenDisplay(None)
    assert connection
    try:
        root = x.XDefaultRootWindow(connection)
        notify, redirect = 1 << 19, 1 << 20
        x.XSelectInput(connection, root, notify | redirect)
        parent = x.XCreateSimpleWindow(connection, root, 0, 0, 100, 80, 0, 0, 0)
        x.XMapWindow(connection, parent)
        x.XSync(connection, 0)

        def map_chooser():
            def map_requested():
                while x.XPending(connection):
                    event = Event()
                    x.XNextEvent(connection, c.byref(event))
                    if event.type == 20 and event.map_request.parent == root:
                        return event.map_request.window
                return None

            child = eventually("the X11 window manager received the chooser map request", map_requested)
            hint = ClassHint()
            assert x.XGetClassHint(connection, child, c.byref(hint)), "no WM_CLASS at the first MapRequest"
            try:
                identity = b"com.amplefile.desktop.rust-development"
                assert c.string_at(hint.instance) == identity
                assert c.string_at(hint.window_class) == identity
            finally:
                x.XFree(hint.instance)
                x.XFree(hint.window_class)
            x.XMapWindow(connection, child)
            x.XSelectInput(connection, root, notify)
            x.XSync(connection, 0)
            return child

        def verify(child, expect_modal=True):
            owner = xid()
            eventually("chooser recorded its X11 parent",
                       lambda: x.XGetTransientForHint(connection, child, c.byref(owner)))
            assert owner.value == parent
            state = x.XInternAtom(connection, b"_NET_WM_STATE", 0)
            modal = x.XInternAtom(connection, b"_NET_WM_STATE_MODAL", 0)
            mapped = False

            def requested():
                nonlocal mapped
                while x.XPending(connection):
                    event = Event()
                    x.XNextEvent(connection, c.byref(event))
                    if event.type == 19 and event.mapped.window == child:
                        mapped = True
                    if event.type == 33 and (event.client.window, event.client.message_type) == (child, state):
                        assert mapped, "the chooser sent its modal message before MapNotify"
                        assert event.client.format == 32
                        assert list(event.client.data) == [1, modal, 0, 1, 0]
                        return True
                return False

            if expect_modal:
                eventually("mapped chooser requested _NET_WM_STATE_MODAL", requested)
            else:
                # The bridge may wait up to 500ms for MapNotify before it
                # sends the EWMH request. Keep listening beyond that bound.
                deadline = time.monotonic() + 0.75
                while time.monotonic() < deadline:
                    assert not requested(), "modal=false requested _NET_WM_STATE_MODAL"
                    time.sleep(0.025)
                assert mapped, "did not observe the non-modal chooser map"

        yield f"x11:{parent:x}", map_chooser, verify
    finally:
        x.XCloseDisplay(connection)


def seed(folder, state):
    folder.mkdir()
    desk = folder / ".amplefile"
    desk.mkdir()
    identity = {"version": 1, "id": "space-0000000000000001", "name": folder.name,
                "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z"}
    (desk / "connected-folder.json").write_text(json.dumps(identity))
    (state / "connected-folder-registry.json").write_text(json.dumps({
        "version": 1,
        "connectedFolders": [dict(identity, connectedFolderRoot=str(folder),
                                  location={"kind": "local", "storage": "linked"})],
    }))
    (state / "native-window").mkdir()
    (state / "native-window/tour-done.json").write_text("true")
    note = folder / "Parity note.txt"
    note.write_text("A queryable fact for the accessibility probe.\n")
    os.utime(note, (1704067200, 1704067200))  # January 1, 2024, UTC
    collisions = folder / "Conflict destination"
    collisions.mkdir()
    (collisions / "Parity note.txt").write_text("Original destination content.\n")
    (collisions / "Second note.txt").write_text("Original second destination.\n")
    sources = folder / "Conflict source"
    sources.mkdir()
    (sources / "Parity note.txt").write_text("Incoming text.\n")
    (sources / "Second note.txt").write_text("Incoming second file.\n")
    logs = desk / "conversations"
    logs.mkdir()
    date = identity["createdAt"]
    (logs / "conversation-planning.jsonl").write_text("\n".join(map(json.dumps, [
        {"id": "planning-user", "role": "user", "content": "Plan the project", "createdAt": date},
        {"id": "planning-title", "role": "system", "kind": "conversation_title",
         "content": "Planning", "createdAt": date},
    ])) + "\n")



def seed_nested_folders(folder, scratch):
    child = folder / "Nested Project"
    deep = child / "Project Notes"
    deep.mkdir(parents=True)
    (deep / "Meeting notes.txt").touch()
    registry = scratch / "state/connected-folder-registry.json"
    registered = json.loads(registry.read_text())
    original = registered["connectedFolders"][0]
    for number, path in enumerate((child, deep), 2):
        item = dict(original, id=f"space-{number:016x}", name=path.name,
                    connectedFolderRoot=str(path))
        registered["connectedFolders"].append(item)
        (path / ".amplefile").mkdir()
        identity = {k: v for k, v in item.items() if k not in ("connectedFolderRoot", "location")}
        (path / ".amplefile/connected-folder.json").write_text(json.dumps(identity))
    registry.write_text(json.dumps(registered))
    return child, deep


def nested_folders(exe, folder, scratch):
    child, deep = seed_nested_folders(folder, scratch)

    def places():
        return named("Connected Folders", "panel", named("Sidebar", "landmark"))

    def disclosure(path, expanded, scope):
        verb = "Hide" if expanded else "Show"
        return named(f"{verb} Connected Folders inside {path.name}", "button", scope)

    def hidden(path, scope):
        return not any(n.name == path.name and n.getRoleName() == "button" for n in tree(scope))

    log = scratch / "desktop.log"
    for relaunch in (False, True):
        with process(exe, str(folder), fresh_tree=relaunch, stderr=log.open("a")) as desktop:
            try:
                focus_window("AmpleFile", (1100, 740))
                scope = places()
                caret = disclosure(folder, False, scope)
                assert hidden(child, scope) and hidden(deep, scope)
                if relaunch:
                    subprocess.run([exe, str(deep)], check=True, timeout=8)
                    named("Meeting notes.txt", "table row")
                    named(deep.name, "button", scope)
                    disclosure(folder, True, scope)
                    disclosure(child, True, scope)
                    continue
                activate(caret)
                named(child.name, "button", scope)
                activate(disclosure(child, False, scope))
                named(deep.name, "button", scope)
                activate(disclosure(child, True, scope))
                eventually("collapsed child hides Grandchild", lambda: hidden(deep, scope))
                activate(disclosure(folder, True, scope))
                eventually("collapsed parent hides both descendants", lambda:
                           hidden(child, scope) and hidden(deep, scope))
                parent = named(folder.name, "button", scope)
                assert parent.queryComponent().grabFocus()
                eventually("the Connected Folder row has keyboard focus", lambda: focused(parent))
                key("Right")
                named(child.name, "button", scope)
                assert hidden(deep, scope)
                key("Left")
                eventually("Left folds the focused parent row", lambda: hidden(child, scope))
            finally:
                subprocess.run([exe, "--quit"], timeout=8, check=False)
                desktop.wait(timeout=8)
    print("Nested folder disclosure survived Quit and reopened both ancestors on navigation")


def choose_fixture_worker(exe, scope):
    def choose():
        try:
            cli(exe, "connected-folders", "worker", "model", *scope,
                "--provider", "pi", "--model", "fixture/chat-fixture")
        except subprocess.CalledProcessError as error:
            if error.returncode != 6:
                raise
            raise RuntimeError(error.stderr.decode(errors="replace")) from error
        return True
    eventually("Engine accepts the local Worker model", choose, timeout=20)


def folder_activity(exe, folder, scratch):
    child, _ = seed_nested_folders(folder, scratch)
    commands = scratch / "commands"
    commands.mkdir()
    peer = ROOT / "benchmarks/native/product-parity/worker-chat/pi-fixture.py"
    (commands / "pi").symlink_to(peer)
    os.environ["PATH"] = f"{commands}:{os.environ['PATH']}"
    os.environ["AMPLEFILE_DISABLE_LOGIN_SHELL_ENV"] = "1"
    os.environ["AMPLEFILE_WORK_JOURNEY"] = "1"
    gates = scratch / "home/peer"
    gates.mkdir()
    release = gates / f"{child.name}-release"
    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")) as desktop:
        try:
            focus_window("AmpleFile", (1100, 740))
            places = named("Connected Folders", "panel", named("Sidebar", "landmark"))
            parent = named(folder.name, "button", places)
            assert not parent.description
            scope = ("--connected-folder", child.name)
            choose_fixture_worker(exe, scope)
            task = cli(exe, "chat", "send", *scope, "--new", "--message", "Check the folder.")["data"]["taskId"]
            eventually("the nested Worker started", (gates / f"{child.name}-entered").is_file)
            running = named(folder.name, "button", places, description="Working")
            x, y, width, height = running.queryComponent().getExtents(at.DESKTOP_COORDS)
            capture = ["import", "-window", "root", "-crop",
                       f"16x10+{x + width - 26}+{y + (height - 10) // 2}", "-depth", "8", "rgb:-"]
            first = subprocess.check_output(capture)
            eventually("the painted Worker dot pulses", lambda: subprocess.check_output(capture) != first)
            if sample_path := os.environ.get("AMPLEFILE_ACTIVITY_CPU_SAMPLE"):
                def cpu_seconds():
                    fields = Path(f"/proc/{desktop.pid}/stat").read_text().rsplit(")", 1)[1].split()
                    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
                # Leave the Worker parked at its fixture gate, with zero input or screenshots.
                time.sleep(.8)
                load = Path("/proc/loadavg").read_text().strip()
                start = time.monotonic()
                before = cpu_seconds()
                time.sleep(6)
                elapsed = time.monotonic() - start
                used = cpu_seconds() - before
                assert not release.exists()
                Path(sample_path).write_text(json.dumps({
                    "elapsedSeconds": elapsed, "desktopCpuSeconds": used,
                    "desktopCpuPercent": 100 * used / elapsed, "oneMinuteLoad": float(load.split()[0]),
                }) + "\n")
            release.touch()
            cli(exe, "chat", "wait", *scope, "--task", task, "--timeout", "10")
            named(folder.name, "button", places, description="New Reply")
            def unread_dot_painted():
                pixels = subprocess.check_output(capture)
                return bytes.fromhex("318568") in (
                    pixels[i:i+3] for i in range(0, len(pixels), 3)
                )
            eventually("the New Reply dot is painted green", unread_dot_painted)
            activate(named(f"Show Connected Folders inside {folder.name}", "button", places))
            named(child.name, "button", places, description="New Reply")
            named(folder.name, "button", places, description="")
        finally:
            release.touch()
            subprocess.run([exe, "--quit"], timeout=8, check=False)
    print("Collapsed parent relayed the nested Worker's pulse and unread reply")


def chat_status_order(exe, folder, scratch):
    child, grandchild = seed_nested_folders(folder, scratch)
    commands = scratch / "commands"
    commands.mkdir()
    peer = ROOT / "benchmarks/native/product-parity/worker-chat/pi-fixture.py"
    (commands / "pi").symlink_to(peer)
    os.environ["PATH"] = f"{commands}:{os.environ['PATH']}"
    os.environ["AMPLEFILE_DISABLE_LOGIN_SHELL_ENV"] = "1"
    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")):
        try:
            window = focus_window("AmpleFile", (1280, 800))
            chats = named("Chats", "panel", named("Sidebar", "landmark"))
            # The release holds the order while the pointer is in Chats.
            subprocess.run(
                ["xdotool", "mousemove", "--window", str(window), "600", "420"],
                check=True, timeout=5,
            )

            def send(where, message):
                scope = ("--connected-folder", where.name)
                choose_fixture_worker(exe, scope)
                task = cli(exe, "chat", "send", *scope, "--new", "--message", message)["data"]["taskId"]
                return scope, task

            scope, reply = send(folder, "An unread sidebar reply.")
            cli(exe, "chat", "wait", *scope, "--task", reply, "--timeout", "10")
            send(child, "fixture waiting")
            scope, question = send(grandchild, "fixture sidebar question")
            waiting = cli(exe, "chat", "wait", *scope, "--task", question,
                          "--timeout", "35", timeout=40)["data"]
            assert waiting["waitState"] == "waiting" and waiting["waitingForRuntimeAnswer"], waiting

            expected = ["Asked You a Question", "New Reply", "Working"]
            actual = []

            def attention_is_sorted():
                nonlocal actual
                labels = [n.name for n in tree(chats) if n.getRoleName() == "button"]
                actual = [label.rsplit(" · ", 1)[1] for label in labels
                          if any(label.endswith(f" · {state}") for state in expected)]
                return actual == expected

            try:
                eventually("three sorted sidebar attention groups", attention_is_sorted)
            except AssertionError as error:
                raise AssertionError(f"{error}. Last observed order: {actual}") from error
        finally:
            settle = scratch / "home/peer/settle"
            if settle.parent.exists():
                settle.touch()
            subprocess.run([exe, "--quit"], timeout=8, check=False)
    print("Sidebar grouped Question, New Reply, and Working from three real Worker turns")


def search_worker(exe, folder, scratch):
    child, _ = seed_nested_folders(folder, scratch)
    commands = scratch / "commands"
    commands.mkdir()
    (commands / "pi").symlink_to(ROOT / "benchmarks/native/product-parity/worker-chat/pi-fixture.py")
    os.environ["PATH"] = f"{commands}:{os.environ['PATH']}"
    os.environ["AMPLEFILE_DISABLE_LOGIN_SHELL_ENV"] = "1"
    home = scratch / "home"

    def set_query(place, query, scope_all):
        key("f", "Control_L")
        search = named(f"Search {place}", "entry")
        assert search.queryEditableText().setTextContents(query)
        activate(named(f"“{place}”", "toggle button"))
        if scope_all:
            named(f"No names or text match “{query}”", "status bar")
            assert not any(n.name.startswith("Ask the") for n in tree())
            activate(named("All Connected Folders", "toggle button"))

    def prompts(target, query):
        transcripts = target / ".amplefile/conversations"
        prompt = f"Find this for me: “{query}”."
        return sum(path.read_text().count(prompt) for path in transcripts.glob("*.jsonl"))

    with process(exe, str(home), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1100, 740))
            for target in (folder, child):
                choose_fixture_worker(exe, ("--connected-folder", target.name))
            at.Registry.generateMouseEvent(90, 90, "abs")
            sidebar = named("Sidebar", "landmark")
            standard = named("Standard Folders", "panel", sidebar)
            connected = named("Connected Folders", "panel", sidebar)

            query = "a silver lighthouse"
            set_query("home", query, True)
            activate(named(f"Ask the {folder.name} Worker to find “{query}”", "button"))
            named(f"{folder.name} contents", "table")
            eventually("the first Connected Folder received the fallback query", lambda: prompts(folder, query) == 1)

            query = "a blue lighthouse"
            set_query(folder.name, query, False)
            named(f"Ask the Worker to find “{query}”", "button")
            key("Return")
            eventually("Return sent the query once to the current Worker", lambda: prompts(folder, query) == 1)

            activate(named(f"Show Connected Folders inside {folder.name}", "button", connected))
            activate(named(child.name, "button", connected))
            named(f"{child.name} contents", "table")
            activate(named("home", "button", standard))
            named("home contents", "table")

            query = "a red lighthouse"
            set_query("home", query, True)
            activate(named(f"Ask the {child.name} Worker to find “{query}”", "button"))
            named(f"{child.name} contents", "table")
            eventually("the last shown Connected Folder received the query", lambda: prompts(child, query) == 1)
            assert prompts(folder, query) == 0

            activate(named("home", "button", standard))
            named("home contents", "table")
            query = "a lighthouse while unavailable"
            set_query("home", query, True)
            ask = named(f"Ask the {child.name} Worker to find “{query}”", "button")
            moved = child.with_name("Temporarily Unavailable")
            child.rename(moved)
            try:
                activate(ask)
                try_again = named("Try Again", "button")
            finally:
                moved.rename(child)
            activate(try_again)
            named(f"{child.name} contents", "table")
            until = time.monotonic() + 1
            while time.monotonic() < until:
                assert prompts(child, query) == 0
                time.sleep(.08)
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)
    print("Search used the first and last shown Connected Folders, routed Return, and retired a failed request")


def notice_cards(exe, folder, scratch):
    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1100, 740))
            listing = named(f"{folder.name} contents", "table")
            message = "Copy files or folders before pasting."
            with announcements() as heard:
                key("v", "Control_L")
                notice = named(message, "notification")
                heard(message, 2)
            notice_geometry(notice, listing, named(folder.name, "frame"))
            eventually("the error card paints its red inset",
                       lambda: notice_color_count(notice, 0, 4, "red") >= 8)
            activate(named("Dismiss Notification", "button", notice))
            eventually("the dismissed paste error disappears", lambda:
                       not any(n.name == message for n in tree()), timeout=3)
            assert not any(n.name == "Dismiss Notification" for n in tree())
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)
    print("A failed paste showed a visible, assertive card with Dismiss Notification")


def notice_geometry(notice, listing, frame):
    x, y, width, height = notice.queryComponent().getExtents(at.DESKTOP_COORDS)
    list_x, _, list_width, _ = listing.queryComponent().getExtents(at.DESKTOP_COORDS)
    _, frame_y, _, frame_height = frame.queryComponent().getExtents(at.DESKTOP_COORDS)
    assert 120 <= width <= min(560, list_width) and height >= 44, (width, height)
    assert abs((x + width / 2) - (list_x + list_width / 2)) <= 3, (x, width, list_x, list_width)
    assert abs((frame_y + frame_height) - (y + height) - 40) <= 2, (y, height, frame_height)


def notice_color_count(notice, offset, width, channel):
    x, y, _, height = notice.queryComponent().getExtents(at.DESKTOP_COORDS)
    rgb = subprocess.check_output(["import", "-window", "root", "-crop",
                                   f"{width}x8+{x + offset}+{y + height // 2 - 4}",
                                   "-depth", "8", "rgb:-"], timeout=5)
    pixels = zip(rgb[::3], rgb[1::3], rgb[2::3])
    if channel == "red":
        return sum(r > g + 35 and r > b + 25 for r, g, b in pixels)
    return sum(g > r + 25 and g > b + 12 for r, g, b in pixels)


def copy_notice(folder):
    listing = named(f"{folder.name} contents", "table")
    pointer(named("Parity note.txt", "table row", listing), "b3c")
    activate(named("Copy File Path", "menu item", named("Context Menu", "menu")))
    return listing


def ordinary_notice(exe, folder, scratch):
    added = scratch / "home/Removable Sidebar Folder"
    added.mkdir()
    (scratch / "state/native-window/sidebar-folders.json").write_text(json.dumps([str(added)]))
    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1100, 740))
            listing = named(f"{folder.name} contents", "table")
            frame = named(folder.name, "frame")
            places = named("Standard Folders", "panel", named("Sidebar", "landmark"))
            activate(named("Parity note.txt", "table row", listing))
            current_path = named("Parity note.txt", "button", named("Path", "landmark"))
            pointer(named(added.name, "button", places), "b3c")
            with announcements() as heard:
                activate(named("Remove from Sidebar", "menu item", named("Context Menu", "menu")))
                message = f"{added.name} was removed from the sidebar. The folder is still on your computer."
                notice = named(message, "status bar")
                pointer(notice, "abs")
                heard(message, 1)
            notice_geometry(notice, listing, frame)
            assert notice_color_count(notice, 0, 4, "red") == 0
            assert added.is_dir()
            with announcements() as heard:
                # Copy through the Path control while the pointer pauses the
                # first card. Its expiry is exercised by notice-timeout.
                activate(current_path)
                success = named("Path copied", "status bar")
                pointer(notice, "abs")
                heard("Path copied", 1)
            notice_geometry(success, listing, frame)
            eventually("Path copied paints a green success mark",
                       lambda: notice_color_count(success, 12, 20, "green") >= 8)
            ordinary = named(message, "status bar")
            assert ordinary.queryComponent().getExtents(at.DESKTOP_COORDS)[1] < (
                success.queryComponent().getExtents(at.DESKTOP_COORDS)[1])
            activate(named("Dismiss Notification", "button", ordinary))
            named("Path copied", "status bar")
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)
    print("An ordinary notice and the Path copied success shared the centered, polite card")


def notice_timeout(exe, folder, scratch):
    import hashlib
    settings = scratch / "state/native-window/views"
    settings.mkdir()
    key_hash = hashlib.sha256(b"space-0000000000000001\0").hexdigest()
    (settings / f"{key_hash}.json").write_text("malformed")
    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1100, 740))
            listing = named(f"{folder.name} contents", "table")
            warning = eventually("folder preference warning", lambda: next(
                (node for node in tree() if node.getRoleName() == "notification"
                 and "line 1 column" in node.name), None))
            message = warning.name
            activate(named("Dismiss Notification", "button", warning))
            key("r", "Control_L")
            named("Parity note.txt", "table row", listing)
            # Wait long enough for the asynchronous reload and subsequent expiry to be distinguishable.
            until = time.monotonic() + .8
            while time.monotonic() < until:
                assert not any(node.name == message for node in tree())
                time.sleep(.08)

            copy_notice(folder)
            notice = named("Path copied", "status bar")
            pointer(notice, "abs")
            time.sleep(5)
            named("Path copied", "status bar")
            pointer(listing, "abs")
            eventually("the unhovered notice expires", lambda:
                       not any(node.name == "Path copied" for node in tree()), timeout=6)
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)
    print("The folder warning stayed dismissed across reload, and the hovered notice expired after leaving")


def trash_show(exe, folder, scratch):
    origin = scratch / "home/Trash Test"
    origin.mkdir()
    item = origin / "Restore this file.txt"
    item.write_text("A disposable Trash fixture.\n")
    subprocess.run(["gio", "trash", str(item)], check=True, timeout=8)
    assert not item.exists()
    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")):
        try:
            window = focus_window("AmpleFile", (1100, 740))
            subprocess.run(["xdotool", "mousemove", "--window", str(window), "20", "40"], check=True)
            activate(named("Trash", "button", named("Sidebar", "landmark")))
            listing = named("Trash contents", "list box")
            activate(named(item.name, "list item", listing))
            activate(named("Put Back", "button"))
            notice = named(f"Put back “{item.name}”.", "status bar")
            activate(named("Show", "button", notice))
            listing = named(f"{origin.name} contents", "table")
            restored = named(item.name, "table row", listing)
            eventually("Show reveals and selects the restored original", lambda: selected(restored))
            assert item.read_text() == "A disposable Trash fixture.\n"
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)
    print("Trash Put Back offered Show and selected the restored file at its original path")


def drive_menu(exe, folder, scratch):
    fixture = ROOT / "benchmarks/native/product-parity/file-window/drive-menu-contract.json"
    expected = json.loads(fixture.read_text())
    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1100, 740))
            group = named("Drives", "panel", named("Sidebar", "landmark"))
            drive = named("File System", "button", group)
            pointer(drive, "b3c")
            menu = named("Context Menu", "menu")
            items = [n for n in tree(menu) if n.getRoleName() == "menu item"]
            assert [n.name for n in items] == expected
            assert all(n.getState().contains(at.STATE_SENSITIVE) for n in items)
            activate(items[0])
            named("File System contents", "table")
            tabs = named("Folder Tabs", "page tab list")
            assert len([n for n in tree(tabs) if n.getRoleName() == "page tab"]) == 2
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)
    print("Drive menu matches the released command order and opens the selected drive in a new tab")


def trash_coverage(exe, folder, scratch):
    mounted = scratch / "Cedar Drive"
    bin_path = mounted / f".Trash-{os.getuid()}"
    blocked = bin_path / "files"
    blocked.mkdir(parents=True)
    (blocked / "On Cedar.txt").write_text("disposable volume fixture")
    (bin_path / "info").mkdir()
    blocked.chmod(0)
    home_files = scratch / "data/Trash/files"
    home_files.mkdir(parents=True)
    (home_files / "In Home Trash.txt").touch()
    (home_files.parent / "info").mkdir()
    command = [
        "bwrap", "--unshare-user", "--die-with-parent", "--ro-bind", "/", "/",
        "--dev-bind", "/dev", "/dev", "--bind", str(scratch), str(scratch),
        "--tmpfs", "/mnt", "--bind", str(mounted), "/mnt/Cedar Drive",
        "--setenv", "AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1",
        exe,
    ]
    with process(*command, str(folder), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1100, 740))
            activate(named("Trash", "button", named("Sidebar", "landmark")))
            named("In Home Trash.txt", "list item")
            label = "AmpleFile couldn’t check the Trash on “Cedar Drive”."
            named(label, "status bar")
            assert not any(node.name == "On Cedar.txt" for node in tree())
            blocked.chmod(0o700)
            activate(named("Try Again", "button"))
            named("On Cedar.txt", "list item")
            named("In Home Trash.txt", "list item")
            eventually("coverage cleared after retry", lambda: not any(
                node.name == label for node in tree()))
        finally:
            blocked.chmod(0o700)
            subprocess.run([*command, "--quit"], timeout=8, check=False)
    print("Trash named the inaccessible volume, kept readable items, and recovered on Try Again")


def drives(exe, folder, scratch):
    # Replace utilities only inside the app and Engine's mount namespace.
    # The product still enumerates, resolves, mounts, and ejects through the
    # normal platform commands and the Engine still processes the eject act.
    mount = scratch / "mount"
    volume = mount / "AT-SPI Drive"
    volume.mkdir(parents=True)
    (mount / "AT-SPI Second Drive").mkdir()
    (volume / "Disposable drive file.txt").touch()
    worker = volume / "Drive Worker"
    worker.mkdir()
    state = scratch / "drive-mounted"
    present = scratch / "drive-present"
    system_bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    acquired = system_bus.call_sync(
        "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        "RequestName", GLib.Variant("(su)", ("org.freedesktop.UDisks2", 0)), None,
        Gio.DBusCallFlags.NONE, 1000, None,
    ).unpack()
    assert acquired == (1,)
    fixture = ROOT / "benchmarks/native/accessibility/drive-commands.py"
    commands = scratch / "commands"
    commands.mkdir()
    peer = ROOT / "benchmarks/native/product-parity/worker-chat/pi-fixture.py"
    (commands / "pi").symlink_to(peer)
    (commands / "stat").symlink_to(fixture)
    (commands / "findmnt").symlink_to(fixture)
    events = state.with_suffix(".mount-events")
    os.mkfifo(events)

    def mount_event():
        def send():
            try:
                descriptor = os.open(events, os.O_WRONLY | os.O_NONBLOCK)
            except OSError as error:
                if error.errno == errno.ENXIO:
                    return False
                raise
            with os.fdopen(descriptor, "w") as pipe:
                pipe.write("mount\n")
            return True
        eventually("findmnt is listening for mount changes", send)
    command = [
        "bwrap", "--unshare-user", "--die-with-parent", "--ro-bind", "/", "/",
        "--dev-bind", "/dev", "/dev", "--bind", str(scratch), str(scratch),
        "--bind", str(mount), "/mnt", "--setenv", "AMPLEFILE_TEST_DRIVE", str(state),
        "--setenv", "AMPLEFILE_TEST_DRIVE_PRESENT", str(present),
        "--setenv", "DBUS_SYSTEM_BUS_ADDRESS", os.environ["DBUS_SESSION_BUS_ADDRESS"],
        "--setenv", "AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1",
        "--setenv", "AMPLEFILE_WORK_JOURNEY", "1",
        "--setenv", "PATH", f"{commands}:{os.environ['PATH']}",
    ]
    for utility in ("lsblk", "udisksctl", "gio"):
        command.extend(["--ro-bind", str(fixture), f"/usr/bin/{utility}"])
    with process(*command, exe, str(folder), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1100, 740))
            group = named("Drives", "panel", named("Sidebar", "landmark"))
            named("File System", "button", group)
            assert not any(n.name == "Mount AT-SPI Drive" for n in tree(group))
            present.touch()
            system_bus.emit_signal(
                None, "/org/freedesktop/UDisks2", "org.freedesktop.DBus.ObjectManager",
                "InterfacesAdded", GLib.Variant("(oa{sa{sv}})", (
                    "/org/freedesktop/UDisks2/block_devices/fixture",
                    {"org.freedesktop.UDisks2.Filesystem": {}},
                )),
            )
            system_bus.flush_sync(None)
            added = eventually("UDisks2 adds the drive within one second without input", lambda: next(
                (n for n in tree(group) if n.name == "Mount AT-SPI Drive"), None), timeout=1)
            slow = state.with_suffix(".slow")
            slow.touch()
            activate(added)
            eventually("mount command reached the disposable volume", state.is_file)
            named("AmpleFile", "frame")
            named("Disposable drive file.txt", "table row")
            eventually("slow drive capacity probe started", state.with_suffix(".probing").is_file)
            assert not named("AT-SPI Drive", "button", group).description
            second = state.with_suffix(".second")
            second.touch()
            mount_event()
            added = eventually("findmnt updates the inventory while another drive is unresponsive",
                               lambda: next((n for n in tree(group)
                                             if n.name == "AT-SPI Second Drive"), None), timeout=2)
            eventually("the second drive can still report capacity",
                       lambda: " free of " in added.description)
            assert not named("AT-SPI Drive", "button", group).description
            second.unlink()
            slow.unlink()
            mount_event()
            eventually("capacity can recover on a later refresh",
                       lambda: " free of " in named("AT-SPI Drive", "button", group).description)
            cli(exe, "connected-folders", "register", "--path", f"/mnt/{volume.name}/{worker.name}",
                prefix=command)
            scope = ("--connected-folder", worker.name)
            cli(exe, "connected-folders", "worker", "model", *scope,
                "--provider", "pi", "--model", "fixture/chat-fixture", prefix=command)
            task = cli(exe, "chat", "send", *scope, "--new", "--message", "Hold the drive.",
                       prefix=command)["data"]["taskId"]
            gates = scratch / "home" / "peer"
            eventually("Worker on the mounted volume is running", (gates / f"{worker.name}-entered").is_file)
            drive = named("AT-SPI Drive", "button", group)
            eject = named("Eject AT-SPI Drive", "button", group)
            assert eject.parent == drive.parent
            with announcements() as heard:
                activate(eject)
                refusal = f"{worker.name}’s Worker is working. Wait for it to finish, or stop it, before ejecting “{volume.name}”."
                named(refusal, "notification")
                heard(refusal, 2)
            assert state.is_file()
            (gates / f"{worker.name}-release").touch()
            cli(exe, "chat", "wait", *scope, "--task", task, "--timeout", "10", prefix=command)
            eject = named("Eject AT-SPI Drive", "button", group)
            activate(eject)
            eventually("eject command reached the mounted volume", lambda: not state.exists())
            named("Mount AT-SPI Drive", "button", group)
            named(folder.name, "frame")
            named("Parity note.txt", "table row")
            print("Mount, the busy Worker refusal, and Eject passed through AT-SPI and the private drive fixture")
        finally:
            subprocess.run([*command, exe, "--quit"], timeout=8, check=False)


def folder_tabs(exe, folder, scratch, at_limit=False):
    home = scratch / "home"
    lab, work = (home / parent / "Notes" for parent in ("Lab", "Work"))
    for path in (lab, work):
        path.mkdir(parents=True)
        (path / f"{path.parent.name} note.txt").touch()
    tabs_file = scratch / "state/native-window/tabs.json"

    def seed_tabs(paths):
        tabs_file.write_text(json.dumps({
            "version": 1, "active": 0, "show_bar": True, "tabs": [
                {"location": list(os.fsencode(path)), "back": [], "forward": []}
                for path in paths
            ],
        }))

    if at_limit:
        seed_tabs([lab, work] + [lab] * 62)
        with process(exe, stderr=(scratch / "desktop.log").open("w")) as desktop:
            try:
                focus_window("AmpleFile", (1280, 800))
                time.sleep(.8)
                key("t", "Control_L")
                limit = "This window has as many tabs as it can hold. Close one to open another."
                named(limit, "status bar")
                assert len(json.loads(tabs_file.read_text())["tabs"]) == 64
            finally:
                subprocess.run([exe, "--quit"], timeout=8, check=True)
                desktop.wait(timeout=15)
        print("The 65th tab request showed the released notice and kept 64 tabs")
        return

    seed_tabs([lab, work])
    with process(exe, stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1280, 800))
            frame = named("AmpleFile", "frame")
            strip = named("Folder Tabs", "page tab list", frame)
            lab_tab = named("Notes — Lab", "page tab", strip)
            work_tab = named("Notes — Work", "page tab", strip)
            assert lab_tab.description == str(lab)
            assert work_tab.description == str(work)
            focusable = sum(has_state(node, at.STATE_FOCUSABLE) for node in tree(frame))
            visited = []
            for _ in range(focusable + 1):
                strip.clearCache()
                if focused(strip):
                    break
                key("Tab")
                time.sleep(.08)
                visited.extend(node.name for node in tree(frame) if focused(node))
            assert focused(strip), f"Tab traversal never reached the folder tab strip: {visited}"
            key("Right")
            named("Work note.txt", "table row")
            key("Home")
            named("Lab note.txt", "table row")
            key("End")
            named("Work note.txt", "table row")

            def drag(source, destination, *, after):
                def center(node):
                    x, y, w, h = node.queryComponent().getExtents(at.DESKTOP_COORDS)
                    return x + w // 2, y + h // 2
                x, y = center(source)
                dx, dy, dw, dh = destination.queryComponent().getExtents(at.DESKTOP_COORDS)
                destination_x = dx + dw * (3 if after else 1) // 4
                destination_y = dy + dh // 2
                at.Registry.generateMouseEvent(x, y, "b1p")
                try:
                    at.Registry.generateMouseEvent((x + destination_x) // 2, y, "abs")
                    time.sleep(.1)
                    at.Registry.generateMouseEvent(destination_x, destination_y, "abs")
                    time.sleep(.1)
                finally:
                    at.Registry.generateMouseEvent(destination_x, destination_y, "b1r")

            def first_tab():
                return json.loads(tabs_file.read_text())["tabs"][0]["location"]

            drag(work_tab, lab_tab, after=False)
            eventually("the left half inserts before the target", lambda:
                       first_tab() == list(os.fsencode(work)))
            named("Work note.txt", "table row")
            drag(work_tab, lab_tab, after=True)
            eventually("the right half inserts after the target", lambda:
                       first_tab() == list(os.fsencode(lab)))
            named("Work note.txt", "table row")
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=True)

    print("Folder tab paths, keyboard focus and drag order passed")


def listing_details(exe, folder, scratch):
    from collections import Counter
    from PIL import Image

    child = folder / "Sized"
    child.mkdir()
    (child / "Inside.txt").write_bytes(b"x" * 3072)
    (folder / "Folder link").symlink_to(child, target_is_directory=True)
    (folder / "Missing link").symlink_to("missing.txt")
    (folder / "Smaller.txt").write_bytes(b"s" * 2048)
    new = scratch / "home" / "New folder"
    new.mkdir()
    long_name = "An icon caption with enough distinct words to need more than two lines at the viewport edge when this file is selected.txt"
    # Put the long caption on a later row with space to expand.
    for index in range(22):
        (new / f"000 Fixture {index:02}.txt").touch()
    (new / long_name).touch()
    Image.new("RGB", (400, 250), (224, 24, 150)).save(new / "Fixture picture.png")
    cache = scratch / "state/native-window/thumbnails"

    def pixels(x, y, w, h):
        return subprocess.check_output([
            "import", "-window", "root", "-crop", f"{w}x{h}+{x}+{y}",
            "-depth", "8", "rgb:-",
        ])

    def thumbnail_visible():
        picture = named("Fixture picture.png", "table cell")
        x, y, w, _ = picture.queryComponent().getExtents(at.DESKTOP_COORDS)
        image = pixels(x + w // 2 - 12, y + 15, 24, 24)
        return any(image[i:i+3] == bytes((224, 24, 150)) for i in range(0, len(image), 3))

    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")) as desktop:
        try:
            window = focus_window("AmpleFile", (1280, 800))
            subprocess.run(["xdotool", "mousemove", "--window", str(window), "20", "40"], check=True)
            frame = named(folder.name, "frame")
            listing = named(f"{folder.name} contents", "table", frame)
            titles = scratch / "window-titles.txt"
            with titles.open("w") as recorded, process(
                "xprop", "-spy", "-id", hex(window), "_NET_WM_NAME", stdout=recorded
            ):
                eventually("title observer attached", lambda: folder.name in titles.read_text())
                sized = named("Sized", "table row", listing)
                header = named("Name", "column header", listing)
                assert header.parent.getRoleName() == "table row"
                assert header.parent.parent == listing
                assert sized.parent == listing
                assert named("Sized", "table cell", sized).parent == sized
                activate(sized)
                eventually("the file list reports Sized selected", lambda:
                           has_state(sized, at.STATE_SELECTED))
                key("Down", "Control_L")
                destination = named("Sized contents", "table")
                named("Inside.txt", "table row", destination)
                named(folder.name, "frame")
                activate(named("Back", "button"))
                listing = named(f"{folder.name} contents", "table")
            assert '"AmpleFile"' not in titles.read_text(), titles.read_text()
            link = named("Folder link", "table row", listing)
            assert link.description.startswith("Link to Folder"), link.description
            broken = named("Missing link", "table row", listing)
            assert broken.description.startswith("Broken Link"), broken.description
            activate(named("Sized", "table row", listing))
            eventually("the calculated size is exposed in the file row",
                       lambda: "3.0 KB" in named("Sized", "table row", listing).description,
                       timeout=30)
            activate(named("Size", "column header"))
            eventually("measured folders precede smaller files in descending Size order", lambda:
                       named("Sized", "table row", listing).queryComponent().getExtents(at.DESKTOP_COORDS).y
                       < named("Smaller.txt", "table row", listing).queryComponent().getExtents(at.DESKTOP_COORDS).y)
            upper = named("Sized", "table row", listing)
            lower = named("Smaller.txt", "table row", listing)
            x, y, _, h = upper.queryComponent().getExtents(at.DESKTOP_COORDS)
            _, target, _, _ = lower.queryComponent().getExtents(at.DESKTOP_COORDS)
            at.Registry.generateMouseEvent(x + 185, y + 3, "abs")
            at.Registry.generateMouseEvent(x + 185, y + 3, "b1p")
            try:
                # A single move can arrive before the window repaints the press.
                at.Registry.generateMouseEvent(x + 178, target + h // 2, "abs")
                named("2 Items Selected", "heading")
                eventually("both marquee rows are selected", lambda: all(
                    has_state(named(label, "table row", listing), at.STATE_SELECTED)
                    for label in ("Sized", "Smaller.txt")
                ))
            finally:
                at.Registry.generateMouseEvent(x + 178, target + h // 2, "b1r")
            activate(named("Icons", "toggle button"))
            named(f"{folder.name} contents", "table")
            # The secondary launch sends the new path to the same window.
            subprocess.run([exe, str(new)], timeout=8, check=True)
            plain = named("AmpleFile", "frame")
            listing = named(f"{new.name} contents", "table", plain)
            activate(named("Icons", "toggle button", plain))
            caption = named(long_name, "table cell", listing)
            assert not selected(caption)
            x, y, w, _ = caption.queryComponent().getExtents(at.DESKTOP_COORDS)
            below = (x + 7, y + 116, w - 14, 38)

            def text_ink(region=below):
                patch = pixels(*region)
                triplets = (patch[i:i+3] for i in range(0, len(patch), 3))
                return sum(min(rgb) > 160 for rgb in triplets)

            eventually("the unselected caption has both painted text lines", lambda:
                       text_ink((x + 7, y + 82, w - 14, 15)) > 20
                       and text_ink((x + 7, y + 98, w - 14, 15)) > 20)
            initial_ink = text_ink()
            activate(caption)
            eventually("the icon is selected", lambda: selected(caption))
            eventually("the selected caption paints past two lines",
                       lambda: text_ink() > initial_ink + 20)
            strip = pixels(x + w // 2 - 25, y + 83, 50, 15)
            selected_color, count = Counter(strip[i:i+3] for i in range(0, len(strip), 3)).most_common(1)[0]
            assert count >= 100, count
            path = named("Path", "landmark", plain)
            clip_y = path.queryComponent().getExtents(at.DESKTOP_COORDS).y
            height = 800 + y + 98 - clip_y
            assert 500 <= height < 800, (y, clip_y, height)
            focus_window("AmpleFile", (1280, height), (1280, height))
            def clipped():
                edge = named("Path", "landmark").queryComponent().getExtents(at.DESKTOP_COORDS).y
                if abs(edge - (y + 98)) > 3:
                    return False
                patch = pixels(x + w // 2 - 20, edge + 2, 40, 10)
                return sum(patch[i:i+3] == selected_color for i in range(0, len(patch), 3)) < 12
            eventually("the expanded caption cannot paint into the path bar", clipped)
            eventually("the fixture thumbnail was painted", thumbnail_visible)
            cached = eventually("the thumbnail was saved in the preview profile",
                                lambda: next(iter(cache.glob("*.png")), None))
            saved_mtime = cached.stat().st_mtime_ns
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=True)
            desktop.wait(timeout=15)
    with process(exe, str(new), fresh_tree=True, stderr=(scratch / "desktop.log").open("a")):
        try:
            focus_window("AmpleFile", (1280, 800))
            eventually("the cached thumbnail was painted after Quit", thumbnail_visible)
            eventually("the reused thumbnail advances its cache timestamp",
                       lambda: cached.stat().st_mtime_ns > saved_mtime)
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=True)
    print("Link Kind, calculated size, inherited Icons, selected caption, thumbnail reuse, and title passed")


def new_window_position(exe, _folder, scratch):
    downloads = scratch / "home" / "Downloads"
    downloads.mkdir()
    (downloads / "Test download.txt").touch()
    windows = scratch / "state/native-window/windows.json"

    def placements():
        return json.loads(windows.read_text())["windows"]

    with process(exe, str(downloads), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1100, 740))
            named("AmpleFile", "frame")
            named("Test download.txt", "table row")
            first = eventually("the resized window is saved", lambda:
                               rows if (rows := placements())[0]["bounds"][2:] == [1100, 740] else None)
            key("n", "Control_L")
            eventually("Ctrl+N opens a second AmpleFile window", lambda:
                       sum(node.name == "AmpleFile" and node.getRoleName() == "frame"
                           for node in tree()) == 2)
            eventually("both file windows paint Downloads", lambda:
                       sum(n.name == "Test download.txt" and n.getRoleName() == "table row"
                           for n in tree()) == 2)
            source = first[0]["bounds"]
            destination = next(row["bounds"] for row in placements() if row["id"] != first[0]["id"])
            assert destination[:2] == [source[0] + 28, source[1] + 28], (source, destination)
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=True)
    print("Ctrl+N opened a second AmpleFile window 28 pixels down and right of the front window")


def tile_color(node, x_offset=4, y_offset=4):
    x, y, _, _ = node.queryComponent().getExtents(at.DESKTOP_COORDS)
    return subprocess.check_output([
        "import", "-window", "root", "-crop", f"1x1+{x + x_offset}+{y + y_offset}", "-depth", "8", "rgb:-",
    ])


def image_pixels(node):
    x, y, width, height = node.queryComponent().getExtents(at.DESKTOP_COORDS)
    assert width > 0 and height > 0, (width, height)
    return subprocess.check_output([
        "import", "-window", "root", "-crop", f"{width}x{height}+{x}+{y}", "-depth", "8", "rgb:-",
    ])


def cli(exe, *args, cwd=None, prefix=(), timeout=15):
    result = subprocess.run(
        [*prefix, str(Path(exe).with_name("amplefile")), *args, "--json"],
        cwd=cwd, check=True, capture_output=True, timeout=timeout,
    )
    return json.loads(result.stdout)


@contextmanager
def file_window_engine(exe, scratch, env):
    state = scratch / "state"
    binary = Path(exe).with_name("amplefile-engine")
    with (scratch / "engine.log").open("w") as log, process(
        binary, "--state-root", state, env=env, stdout=log, stderr=subprocess.STDOUT,
    ) as engine:
        def ready():
            if (status := engine.poll()) is not None:
                raise AssertionError(f"Fixture Engine exited before publishing its session: {status}")
            return (state / "native-host/cli-session").is_file()

        eventually("the fixture Engine completed startup", ready, timeout=30)
        yield


def chats_filter(exe, folder, scratch):
    other = scratch / "home" / "Another Worker"
    state = scratch / "state"
    registry_path = state / "connected-folder-registry.json"
    registry = json.loads(registry_path.read_text())
    identity = dict(registry["connectedFolders"][0], id="space-0000000000000002",
                    name=other.name, connectedFolderRoot=str(other))
    registry["connectedFolders"].append(identity)
    registry_path.write_text(json.dumps(registry))
    metadata = other / ".amplefile"
    metadata.mkdir(parents=True)
    (metadata / "connected-folder.json").write_text(json.dumps({
        key: value for key, value in identity.items() if key not in ("connectedFolderRoot", "location")
    }))
    reference = metadata / "conversations/reference.jsonl"
    reference.parent.mkdir()
    reference.write_text("\n".join(map(json.dumps, [
        {"id": "u", "role": "user", "content": "An archived transcript",
         "createdAt": "2026-01-01T00:00:00Z"},
        {"id": "t", "role": "system", "kind": "conversation_title",
         "content": "Reference", "createdAt": "2026-01-01T00:00:00Z"},
    ])) + "\n")
    active = f"Planning — {folder.name}"
    cross_folder = f"Reference — {other.name}"
    archived = f"{cross_folder} · Archived"

    def open_filter(frame):
        chats = named("Chats", "panel", named("Sidebar", "landmark", frame))
        activate(named("Filter Chats", "button", chats))
        return named("Filter Chats", "menu", frame)

    def checked(node):
        node.clearCache()
        return node.getState().contains(at.STATE_CHECKED)

    def absent(label, frame):
        return not any(n.name == label for n in tree(frame))

    with file_window_engine(exe, scratch, os.environ), process(
        exe, str(folder), stderr=(scratch / "desktop.log").open("w"),
    ) as window:
        try:
            focus_window(folder.name, (1100, 740))
            frame = named(folder.name, "frame")
            named(active, "button", frame)
            named(cross_folder, "button", frame)
            menu = open_filter(frame)
            assert checked(named("All Chats", "radio menu item", menu))
            assert not checked(named("Show Archived", "check menu item", menu))
            activate(named(f"{folder.name} Chats", "radio menu item", menu))
            eventually("Folder filter excludes another Worker", lambda: absent(cross_folder, frame))
            named(active, "button", frame)

            activate(named("All Chats", "radio menu item", open_filter(frame)))
            activate(named(f"Actions for Reference in {other.name}", "button", frame))
            activate(named("Archive", "menu item", named(f"Actions for Reference in {other.name}", "menu", frame)))
            eventually("Archive hides the row", lambda: absent(cross_folder, frame))
            assert absent(archived, frame)
            activate(named("Show Archived", "check menu item", open_filter(frame)))
            activate(named(archived, "button", frame))
            frame = named(other.name, "frame")
            named("An archived transcript", "paragraph", frame)
            named("This Chat is archived", "paragraph", frame)
            assert all(absent(label, frame) for label in ("Send", "Send Message", "Message Worker"))
            activate(named("Restore", "button", frame))
            eventually("Restore appends an active lifecycle event", lambda:
                       json.loads(reference.read_text().splitlines()[-1]).get("lifecycle") == {"archived": False})
            named(cross_folder, "button", frame)
            named("Send", "button", frame)

            activate(named(f"{other.name} Chats", "radio menu item", open_filter(frame)))
            activate(named("File", "menu item", named("Application Menu", "menu bar", frame)))
            activate(named("New Tab", "menu item", named("File", "menu", frame)))
            tabs = named("Folder Tabs", "page tab list", frame)
            eventually("New Tab shares the window filter", lambda:
                       sum(n.getRoleName() == "page tab" for n in tree(tabs)) == 2)
            menu = open_filter(frame)
            assert checked(named(f"{other.name} Chats", "radio menu item", menu))
            assert checked(named("Show Archived", "check menu item", menu))
            key("Escape")
            subprocess.run([exe, "--new-window"], timeout=8, check=True)
            separate = eventually("another file window", lambda: next(
                (node for node in tree() if node.getRoleName() == "frame" and
                 node.name == other.name and node != frame), None))
            sidebar = named("Sidebar", "landmark", separate)
            activate(named(folder.name, "button", sidebar))
            focus_window(folder.name, (1100, 740))
            separate = named(folder.name, "frame")
            menu = open_filter(separate)
            assert checked(named("All Chats", "radio menu item", menu))
            assert not checked(named("Show Archived", "check menu item", menu))
            key("Escape")
            activate(named("Close", "button", separate))
            eventually("the second window closed", lambda:
                       not any(node.getRoleName() == "frame" and node.name == folder.name for node in tree()))
            focus_window(other.name, (1100, 740))
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=True)
            window.wait(timeout=15)

    with file_window_engine(exe, scratch, os.environ), process(
        exe, fresh_tree=True, stderr=(scratch / "desktop.log").open("a"),
    ):
        try:
            focus_window(other.name, (1100, 740))
            restored = named(other.name, "frame")
            menu = open_filter(restored)
            assert checked(named(f"{other.name} Chats", "radio menu item", menu))
            assert checked(named("Show Archived", "check menu item", menu))
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=True)
    print("Chats filter, read-only archive, Restore, tab sharing, window isolation and relaunch passed through AT-SPI")


def file_window(exe, folder, scratch):
    added = scratch / "home" / "Added sidebar folder"
    added.mkdir()
    (scratch / "state/native-window/sidebar-folders.json").write_text(json.dumps([str(added)]))
    report = folder / "Planning report.txt"
    report.write_text("The saved planning report.\n")
    transcript = folder / ".amplefile/conversations/conversation-planning.jsonl"
    with transcript.open("a") as log:
        log.write(json.dumps({
            "id": "planning-reply", "role": "assistant", "content": "The planning report is ready.",
            "createdAt": "2026-01-01T00:01:00Z",
            "workTrail": [{"kind": "tool", "toolName": "write", "phase": "complete",
                           "paths": [report.name]}],
        }) + "\n")
    commands = scratch / "commands"
    commands.mkdir()
    opener = commands / "xdg-open"
    opener.write_text('#!/bin/sh\nprintf "%s\\n" "$1" > "$HOME/opened-reply-file"\n')
    opener.chmod(0o700)
    app_env = dict(os.environ, PATH=f"{commands}:{os.environ['PATH']}")
    agent_logs = scratch / "state" / "management" / ".amplefile" / "conversations"
    agent_logs.mkdir(parents=True)
    (agent_logs / "conversation-agent-fixture.jsonl").write_text("\n".join(map(json.dumps, [
        {"id": "agent-user", "role": "user", "content": "Review the agenda", "createdAt": "2026-01-01T00:00:00Z"},
        {"id": "agent-title", "role": "system", "kind": "conversation_title",
         "content": "Project Agenda", "createdAt": "2026-01-01T00:00:00Z"},
    ])) + "\n")
    scroll_fixture = folder / "Scrolling fixture"
    scroll_fixture.mkdir()
    (scroll_fixture / "Measurement fixture.bin").write_bytes(bytes(3072))
    for index in range(48):
        (scroll_fixture / f"Scroll {index:02d}.txt").touch()
    with file_window_engine(exe, scratch, app_env), process(
        exe, str(folder), env=app_env, stderr=(scratch / "desktop.log").open("w"),
    ):
        try:
            focus_window("AmpleFile", (1100, 740))
            bar = named("Application Menu", "menu bar")
            brand = named("AmpleFile", "label").queryComponent().getExtents(at.DESKTOP_COORDS)
            menu_bounds = bar.queryComponent().getExtents(at.DESKTOP_COORDS)
            assert brand.width > 24 and brand.x + brand.width <= menu_bounds.x, (brand, menu_bounds)
            for label in ("Back", "Forward"):
                assert not named(label, "button").getState().contains(at.STATE_SENSITIVE)
            for label in ("File", "Edit", "View", "Help"):
                named(label, "menu item", bar)
            named("Minimize", "button")
            named("Maximize", "button")
            named("Close", "button")
            activate(named("File", "menu item", bar))
            menu = named("File", "menu")
            eventually("first menu item focused", lambda: focused(named("New Window", "menu item", menu)))
            assert any(n.getRoleName() == "separator" for n in walk(menu))
            activate(named("New Tab", "menu item", menu))
            tab_list = named("Folder Tabs", "page tab list")
            eventually("two tabs", lambda: len([n for n in walk(tab_list)
                                                if n.getRoleName() == "page tab"]) == 2)
            tabs = [n for n in walk(tab_list) if n.getRoleName() == "page tab"]
            assert sum(map(selected, tabs)) == 1
            background = next(tab for tab in tabs if not selected(tab))
            named(f"Close {background.name}", "button", background)
            activate(background)
            eventually("background tab became current", lambda: selected(background))
            active = next(tab for tab in walk(tab_list) if tab.getRoleName() == "page tab" and selected(tab))
            activate(named(f"Close {active.name}", "button", active))
            eventually("tab strip hidden again", lambda: not any(n.name == "Folder Tabs" for n in tree()))
            activate(named("View", "menu item", bar))
            view_menu = named("View", "menu")
            hidden = named("Show Hidden Files", "check menu item", view_menu)
            tab_bar = named("Show Tab Bar", "check menu item", view_menu)
            assert not hidden.getState().contains(at.STATE_CHECKED)
            assert not tab_bar.getState().contains(at.STATE_CHECKED)
            activate(hidden)
            eventually("View menu closed after toggling hidden files", lambda: not any(
                node.name == "View" and node.getRoleName() == "menu" for node in tree()
            ))
            activate(named("View", "menu item", bar))
            view_menu = named("View", "menu")
            hidden = named("Show Hidden Files", "check menu item", view_menu)
            tab_bar = named("Show Tab Bar", "check menu item", view_menu)
            assert hidden.getState().contains(at.STATE_CHECKED)
            assert not tab_bar.getState().contains(at.STATE_CHECKED)
            activate(hidden)
            eventually("View menu closed after restoring hidden files", lambda: not any(
                node.name == "View" and node.getRoleName() == "menu" for node in tree()
            ))

            activate(named(added.name, "button", named("Sidebar", "landmark")))
            named(f"{added.name} contents", "table")
            assert not any(n.name in {"Action", "Refresh"} and n.getRoleName() == "button"
                           for n in tree())
            activate(named("Back", "button"))
            window = named(folder.name, "frame")
            named(f"{folder.name} contents", "table", window)
            search_label = f"Search {folder.name}"
            toolbar_labels = {"Back", "Forward", "Icons", "List", "Action", search_label, "Show or hide the panel", "Refresh"}
            toolbar_order = [n.name for n in tree(window) if n.getRoleName() in {"button", "toggle button", "entry"}
                             and n.name in toolbar_labels]
            assert toolbar_order == [
                "Back", "Forward", "Icons", "List", "Action", search_label, "Show or hide the panel",
            ], toolbar_order
            named(search_label, "entry", window)

            action = named("Action", "button")
            assert has_state(action, at.STATE_HAS_POPUP)
            assert has_state(action, at.STATE_COLLAPSED)
            activate(action)
            menu = named("Action", "menu")
            eventually("Action is expanded", lambda: has_state(action, at.STATE_EXPANDED))
            assert [n.name for n in walk(menu) if n.getRoleName() == "menu item"] == [
                "Customize Connected Folder", "Organize", "Disconnect…",
            ]
            first = next(n for n in walk(menu)
                         if n.getRoleName() == "menu item" and n.getState().contains(at.STATE_SENSITIVE))
            eventually("Action menu focuses its first command", lambda: focused(first))
            key("End")
            last = named("Disconnect…", "menu item", menu)
            eventually("End focuses the last Action command", lambda: focused(last))
            key("Down")
            eventually("Down wraps to the first Action command", lambda: focused(first))
            key("Escape")
            eventually("Action trigger regained focus", lambda: focused(action))
            assert has_state(action, at.STATE_COLLAPSED)
            print("Toolbar presence and command order, and the Show Hidden Files check state passed")
            pointer(named(f"{folder.name} contents", "table"), "b3c")
            menu = named("Context Menu", "menu")
            activate(named("New Folder Here…", "menu item", menu))
            form = named("New Folder", "dialog")
            name = named("Folder Name", "entry", form)
            eventually("new folder name focused", lambda: focused(name))
            assert name.queryEditableText().setTextContents("Via AT-SPI")
            create = named("Create Folder", "button", form)
            eventually("new folder name entered", lambda: value(name) == "Via AT-SPI")
            eventually("Create Folder enabled", lambda: create.getState().contains(at.STATE_SENSITIVE))
            activate(create)
            eventually("new folder exists", lambda: (folder / "Via AT-SPI").is_dir())

            focus_window("AmpleFile", (1280, 800))
            key("f", "Control_L")
            search = named(f"Search {folder.name}", "entry")
            named("Icons", "toggle button")
            assert not any(node.name == "All Connected Folders" for node in tree())
            assert search.queryEditableText().setTextContents("Parity note")
            named("All Connected Folders", "toggle button")
            results = named("Search results", "list box")
            assert [n.name for n in walk(results) if n.getRoleName() == "column header"] == [
                "Name", "Match", "Connected Folder",
            ]
            hit = named("Parity note.txt", "list item", results, description="Parity note.txt")
            assert hit.description
            with announcements() as heard:
                pointer(named(added.name, "button", named("Sidebar", "landmark")), "b3c")
                menu = named("Context Menu", "menu")
                activate(named("Remove from Sidebar", "menu item", menu))
                notice = f"{added.name} was removed from the sidebar. The folder is still on your computer."
                named(notice, "status bar")
                heard(notice, 1)
                named("Search results", "list box")
                assert added.is_dir()
            print("Search announced the sidebar removal politely through AT-SPI")
            workload = folder / "Search workload"
            for i in range(48):
                batch = workload / str(i)
                batch.mkdir(parents=True)
                for j in range(64):
                    (batch / f"Page {j:02d}.txt").write_text("Disposable contents\n" * 320)
            with announcements() as heard:
                assert search.queryEditableText().setTextContents("zebra-5105-absent")
                activate(named("Stop", "button"))
                heard("Searching…", 1)
                activate(named("Keep Searching", "button"))
            eventually("resumed search completes",
                       lambda: not any(n.name in ("Stop", "Keep Searching") for n in tree()))
            shutil.rmtree(workload)
            print("Search announced its running status, stopped and resumed through AT-SPI")
            assert search.queryEditableText().setTextContents(scroll_fixture.name)
            result = named(scroll_fixture.name, "list item", results)
            activate(result)
            eventually("search hit is selected", lambda: selected(result))
            named("Size, 3.0 KB", "label")
            assert result.queryComponent().grabFocus()
            eventually("the selected Search result is focused", lambda: focused(result))
            key("Return")
            named(folder.name, "frame")
            files = named(f"{scroll_fixture.name} contents", "table")
            chosen = named("Scroll 12.txt", "table row", files)
            marker = named("Scroll 09.txt", "table row", files)
            activate(chosen)
            eventually("Scroll 12 is selected before scrolling", lambda: selected(chosen))
            component = marker.queryComponent()
            y_before = component.getExtents(at.DESKTOP_COORDS)[1]
            assert component.scrollTo(at.SCROLL_TOP_EDGE)

            def scrolled():
                selection = [node.name for node in tree(files) if selected(node)]
                return (selection == ["Scroll 12.txt"]
                        and component.getExtents(at.DESKTOP_COORDS)[1] < y_before)

            eventually("AT-SPI moved the file viewport without changing selection", scrolled)
            print("Window menu, title-bar buttons, tabs, New Folder, Search, and selection-preserving scroll passed")

            activate(named(folder.name, "button", named("Sidebar", "landmark")))
            source_folder = named("Conflict source", "table row")
            activate(source_folder)
            eventually("source folder selected", lambda: selected(source_folder))
            key("F10", "Shift_L")
            item_menu = named("Context Menu", "menu")
            open_folder = named("Open Folder", "menu item", item_menu)
            eventually("context menu focuses Open Folder", lambda: focused(open_folder))
            key("Down")
            next_item = named("Open in New Tab", "menu item", item_menu)
            eventually("Down focuses Open in New Tab", lambda: focused(next_item))
            key("Up")
            eventually("Up returns to Open Folder", lambda: focused(open_folder))
            assert not {"Attach to Chat", "Add Files Here…"}.intersection(node.name for node in tree(item_menu))
            key("Escape")
            eventually("context menu dismissed", lambda: not any(n.name == "Context Menu" for n in tree()))
            eventually("keyboard context menu restored file focus", lambda: focused(source_folder))
            path_bar = named("Path", "landmark")
            pointer(named("Conflict source", "button", path_bar), "b1d")
            source_rows = named("Conflict source contents", "table")
            activate(named("Edit", "menu item"))
            activate(named("Select All", "menu item", named("Edit", "menu")))
            eventually("both copy sources selected", lambda: all(
                has_state(named(label, "table row", source_rows), at.STATE_SELECTED)
                for label in ("Parity note.txt", "Second note.txt")
            ))
            activate(named("Edit", "menu item"))
            activate(named("Copy", "menu item", named("Edit", "menu")))
            eventually("Edit menu closed after Copy", lambda: not any(
                node.name == "Edit" and node.getRoleName() == "menu" for node in tree()
            ))
            def open_destination():
                row = named("Conflict destination", "table row")
                assert row.queryComponent().grabFocus()
                eventually("the destination row has keyboard focus", lambda: focused(row))
                key("F10", "Shift_L")
                menu = named("Context Menu", "menu")
                activate(named("Open Folder", "menu item", menu))
                named("Conflict destination contents", "table")

            activate(named(folder.name, "button", named("Sidebar", "landmark")))
            open_destination()
            activate(named("Edit", "menu item"))
            activate(named("Paste", "menu item", named("Edit", "menu")))
            conflict = named("“Parity note.txt” already exists in Conflict destination", "dialog")
            keep = named("Keep Both", "button", conflict)
            eventually("Keep Both focused", lambda: focused(keep))
            batch = named("Apply to all 2 items with the same name", "check box", conflict)
            activate(batch)
            eventually("apply to all checked", lambda: batch.getState().contains(at.STATE_CHECKED))
            activate(keep)
            dest = folder / "Conflict destination"
            eventually("both conflict pairs in the destination", lambda: len(list(dest.glob("*.txt"))) == 4)
            assert (dest / "Parity note.txt").read_text() == "Original destination content.\n"
            assert (dest / "Second note.txt").read_text() == "Original second destination.\n"
            actual = {path.read_bytes() for path in dest.glob("*.txt")}
            assert {(folder / "Conflict source" / name).read_bytes()
                    for name in ["Parity note.txt", "Second note.txt"]} <= actual
            print("Copy conflict resolved through AT-SPI Keep Both")

            activate(named("Edit", "menu item"))
            activate(named("Paste", "menu item", named("Edit", "menu")))
            conflict = named("“Parity note.txt” already exists in Conflict destination", "dialog")
            eventually("Keep Both focused after repeated paste", lambda: focused(named("Keep Both", "button", conflict)))
            key("Escape")
            eventually("Escape closed the conflict", lambda: not any(n.getRoleName() == "dialog" for n in tree()))
            assert len(list(dest.glob("*.txt"))) == 4

            activate(named("Edit", "menu item"))
            activate(named("Paste", "menu item", named("Edit", "menu")))
            conflict = named("“Parity note.txt” already exists in Conflict destination", "dialog")
            eventually("Keep Both focused before Return", lambda: focused(named("Keep Both", "button", conflict)))
            key("Return")
            second = named("“Second note.txt” already exists in Conflict destination", "dialog")
            keep = named("Keep Both", "button", second)
            eventually("Return advanced the conflict to the next item", lambda: focused(keep))
            activate(keep)
            eventually("Return and Keep Both copied both remaining files", lambda: len(list(dest.glob("*.txt"))) == 6)

            activate(named(f"Actions for Planning in {folder.name}", "button"))
            actions = named(f"Actions for Planning in {folder.name}", "menu")
            activate(named("Rename…", "menu item", actions))
            rename = named("Rename Chat", "dialog")
            title = named("Chat Title", "entry", rename)
            assert value(title) == "Planning"
            eventually("Chat Title focused", lambda: focused(title))
            assert title.queryEditableText().setTextContents("Updated Plan")
            activate(named("Rename", "button", rename))
            activate(named(f"Updated Plan — {folder.name}", "button"))
            named("Plan the project", "paragraph")
            named("The planning report is ready.", "paragraph")
            files = named("Files from this reply", "list")
            activate(named(f"Saved {report.name}, {folder.name}", "button", files))
            opened = scratch / "home" / "opened-reply-file"
            eventually("the reply's file button opened the exact file", lambda:
                       opened.is_file() and opened.read_text().strip() == str(report))
            send = named("Send", "button")
            assert not send.getState().contains(at.STATE_SENSITIVE)
            composer = named("Message Worker", "entry")
            assert composer.queryEditableText().setTextContents("A disposable Worker draft")
            eventually("Worker composer accepted editable text",
                       lambda: value(composer) == "A disposable Worker draft")
            activate(named("File", "menu item", named("Application Menu", "menu bar")))
            activate(named("New Tab", "menu item", named("File", "menu")))
            tabs = named("Folder Tabs", "page tab list")
            inactive = eventually("previous Chat tab available", lambda: next(
                (n for n in walk(tabs) if n.getRoleName() == "page tab" and not selected(n)), None))
            activate(inactive)
            eventually("Chat tab selected", lambda: selected(inactive))
            assert inactive.queryComponent().grabFocus()
            eventually("tab trigger is focused before opening its menu", lambda: focused(inactive))
            pointer(inactive, "b3c")
            context = named("Context Menu", "menu")
            named("Archive", "menu item", context)
            assert "Reopen Closed Tab" not in {node.name for node in tree(context)}
            key("Escape")

            def restored_tab_focus():
                if focused(inactive):
                    return True
                focus = [(n.getRoleName(), n.name) for n in tree() if focused(n)]
                raise RuntimeError(f"Current focus: {focus}")
            eventually("tab context menu returned focus", restored_tab_focus)
            chats = named("Chats", "panel", named("Sidebar", "landmark"))
            activate(named("New Chat", "button", chats))
            eventually("new Worker Chat starts with an empty composer", lambda: value(named("Message the Worker", "entry")) == "")

            activate(named(folder.name, "button", named("Sidebar", "landmark")))
            parcel = folder / "Transfer Parcel"
            parcel.mkdir()
            for i in range(12_000):
                (parcel / f"Chunk-{i:05}.txt").write_text("transfer fixture")
            activate(named(parcel.name, "table row"))
            activate(named("Edit", "menu item"))
            activate(named("Copy", "menu item", named("Edit", "menu")))
            eventually("Edit menu closed after copying the parcel", lambda: not any(
                n.name == "Edit" and n.getRoleName() == "menu" for n in tree()
            ))
            open_destination()
            activate(named("Edit", "menu item"))
            activate(named("Paste", "menu item", named("Edit", "menu")))
            operations = named("File operations", "landmark")
            progress = named("Copying", "progress bar", operations)

            def measured():
                meter = progress.queryValue()
                return " of " in progress.description and meter.maximumValue > 0

            eventually("the copy exposes progress value and text", measured)
            activate(named("Stop: Copying", "button", operations))
            eventually("Stop settles the copy", lambda:
                       not any(n.name == "File operations" for n in tree()))
            assert not (dest / parcel.name).exists()
            assert len(list(parcel.iterdir())) == 12_000
            print("Copy exposed progress and Stop through AT-SPI and left its source intact")

            recoverable = scratch / "home/Retry search fixture.txt"
            recoverable.write_text("Disposable search recovery.\n")
            activate(named("home", "button", named("Sidebar", "landmark")))
            named("home contents", "table")
            key("f", "Control_L")
            query = named("Search home", "entry")
            registry = scratch / "state/connected-folder-registry.json"
            saved = registry.read_bytes()
            registry.write_text("invalid JSON")
            try:
                with announcements() as heard:
                    assert query.queryEditableText().setTextContents("Retry search fixture")
                    message = "expected value at line 1 column 1"
                    error = named(message, "notification")
                    heard(message, 2)
                retry = named("Try Again", "button", error)
            finally:
                registry.write_bytes(saved)
            activate(retry)
            named(recoverable.name, "list item", named("Search results", "list box"))
            eventually("retry cleared the search alert",
                       lambda: not any(n.name == message for n in tree()))
            assert value(query) == "Retry search fixture"
            print("A plain-folder search announced its error and retried the same query through AT-SPI")

            subprocess.run([exe, "--agent"], check=True, timeout=8)
            focus_window("AmpleFile Agent")
            agent = named("AmpleFile Agent", "frame")
            activate(named("Chats", "button", agent))
            search = named("Search Chats", "entry", agent)
            assert search.queryEditableText().setTextContents("Project Agenda")
            activate(named("Project Agenda", "button", agent))
            named("Review the agenda", "paragraph", agent)
            activate(named("New Chat", "button", agent))
            entry = named("Message AmpleFile Agent", "entry", agent)
            eventually("Agent New Chat replaced the saved conversation", lambda:
                       value(entry) == "" and not any(n.name == "Review the agenda" for n in tree(agent)))
            assert not named("Send", "button", agent).getState().contains(at.STATE_SENSITIVE)
            print("Chat rename, transcript, reply-file opening, and both New Chat commands passed")
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)


def domain_controls(exe, folder, scratch):
    note = folder / "Private recovery.txt"
    note.write_text("Disposable inaccessible-to-others content.\n")
    note.chmod(0o600)
    scope = "space-0000000000000001"
    cli = str(Path(exe).with_name("amplefile"))
    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1280, 800))
            named("Settings", "button", named("Sidebar", "landmark"))
            activate(named("Customize", "button"))
            customize = named("Customize Connected Folder", "dialog")
            role_editor = named("Role", "panel", customize)
            activate(named("Add Role", "button", role_editor))
            purpose = named("Purpose", "entry", role_editor)
            assert purpose.queryEditableText().setTextContents("Review new notes")
            eventually("Role carries the edited value", lambda: value(purpose) == "Review new notes")
            activate(named("Save", "button", role_editor))
            role = folder / ".amplefile" / "role.json"
            eventually("Role saved via AT-SPI", lambda: role.exists()
                       and json.loads(role.read_text()).get("purpose") == "Review new notes")
            activate(named("Close Customize Connected Folder", "button", customize))
            subprocess.run([cli, "files", "delete", "--connected-folder", scope,
                            "--path", note.name, "--json"], cwd=folder, check=True,
                           capture_output=True, timeout=12)
            activate(named("Settings", "button", named("Sidebar", "landmark")))
            activate(named("Recently Deleted", "page tab"))
            activate(named(f"Delete {note.name} Now", "button"))
            confirmation = named(f"Delete “{note.name}” for Good?", "dialog")
            assert all(n.name != f"Restore {note.name}" for n in tree())
            activate(named("Cancel", "button", confirmation))
            activate(named(f"Restore {note.name}", "button"))
            eventually("Recently Deleted restored via AT-SPI", note.exists)
            assert note.stat().st_mode & 0o777 == 0o600
            print("Role editing, Recently Deleted modal actions, and private recovery passed")
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)


def dialogs(exe, folder, scratch):
    alias = scratch / "folder-alias"
    alias.symlink_to(folder.parent.resolve(), target_is_directory=True)
    trash = scratch / "data" / "Trash"
    (trash / "files").mkdir(parents=True)
    (trash / "info").mkdir()
    (trash / "files" / "Private discard.txt").write_text("Disposable Trash fixture.\n")
    original = (folder / "Private discard.txt").as_uri().removeprefix("file://")
    (trash / "info" / "Private discard.txt.trashinfo").write_text(
        f"[Trash Info]\nPath={original}\nDeletionDate=2026-10-01T12:00:00\n"
    )
    with process(exe, str(alias / folder.name), stderr=(scratch / "desktop.log").open("w")) as desktop:
        try:
            focus_window("AmpleFile", (1280, 800))
            window = named(folder.name, "frame")
            listing = named(f"{folder.name} contents", "table", window)
            note_path = alias / folder.name / "Parity note.txt"
            original = note_path.read_bytes()
            stamp = note_path.stat()
            header = named("Size", "column header", window)
            activate(header)
            eventually("Size sort descending through the folder alias", lambda: header.description == "Descending")
            changed = b"Watched file replacement.\n"
            note_path.write_bytes(changed)

            def updated_row_is_unique():
                matches = [
                    row for row in tree(listing)
                    if row.getRoleName() == "table row" and row.name == note_path.name
                ]
                assert len(matches) == 1, (
                    f"Expected one row for {note_path.name}, got {len(matches)}"
                )
                return matches[0] if f"{len(changed)} B" in matches[0].description else None

            note = eventually("Watcher updated a single row through the folder alias", updated_row_is_unique)
            assert note.queryComponent().grabFocus()
            eventually("updated file row has keyboard focus", lambda: focused(note))
            key("F10", "Shift_L")
            named("Context Menu", "menu", window)
            key("Escape")
            eventually("the file window is live after dismissing its menu", lambda: (
                selected(note) and not any(node.getRoleName() == "menu" for node in tree(window))
            ))
            note_path.write_bytes(original)
            os.utime(note_path, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
            activate(named(folder.name, "button", named("Sidebar", "landmark", window)))
            activate(named("Name", "column header", window))

            path_landmark = named("Path", "landmark", window)
            assert all(node.name != "Go to Folder" for node in tree(path_landmark))
            activate(named("Go to Folder", "button", window))
            path_dialog = named("Go to Folder", "dialog")
            path_field = named("Folder or file path", "combo box", path_dialog)
            assert path_field.queryComponent().grabFocus()
            eventually("path field is focused", lambda: focused(path_field))
            assert has_state(path_field, at.STATE_SUPPORTS_AUTOCOMPLETION)
            assert path_field.queryEditableText().setTextContents(str(folder / "Conflict s"))
            completions = named("Completions", "list box", path_dialog)
            named("Conflict source", "list item", completions)
            eventually(
                "the expanded path field controls its suggestions",
                lambda: has_state(path_field, at.STATE_EXPANDED) and controls(path_field, completions),
            )

            def go_to_folder_is_modal():
                # Read the whole snapshot in one attempt. If a node is retired
                # while the completion list updates, eventually retries it.
                snapshot = [(node.getRoleName(), node.name) for node in tree(window)]
                return ("dialog", "Go to Folder") in snapshot and all(
                    name != "Settings" for _, name in snapshot)

            eventually("Go to Folder hides the Settings control", go_to_folder_is_modal)

            events = []
            def active_descendant(event):
                events.append((event.source, event.any_data))

            at.Registry.registerEventListener(active_descendant, "object:active-descendant-changed")
            try:
                def suggestion_announced():
                    while GLib.MainContext.default().iteration(False):
                        pass
                    option = next((node for node in tree(path_dialog)
                                   if node.getRoleName() == "list item" and node.name == "Conflict source"),
                                  None)
                    if option is None:
                        return False
                    if not has_state(option, at.STATE_SELECTED):
                        if focused(path_field):
                            key("Down")
                        else:
                            path_field.queryComponent().grabFocus()
                        raise RuntimeError(f"Suggestion is not selected: {events!r}")
                    if (path_field, option) not in events:
                        raise RuntimeError(f"Active-descendant events: {events!r}")
                    return True
                eventually("combobox announces its active suggestion", suggestion_announced)
            finally:
                at.Registry.deregisterEventListener(active_descendant, "object:active-descendant-changed")
            completions = named("Completions", "list box", path_dialog)
            activate(named("Conflict source", "list item", completions))
            named(folder.name, "frame")
            sidebar = named("Sidebar", "landmark")
            activate(named(folder.name, "button", sidebar))
            named(folder.name, "frame")
            tabs = named("Panel", "page tab list")
            info = named("Info", "page tab", tabs)
            history = named("History", "page tab", tabs)
            assert selected(info)
            activate(history)
            eventually("History tab selected", lambda: selected(history))
            activate(info)
            eventually("Info tab selected", lambda: selected(info))
            separator = named("Resize the sidebar", "separator")
            initial_width = separator.queryValue().currentValue
            separator.queryValue().currentValue = initial_width + 8
            eventually("Sidebar width changed through AT-SPI",
                       lambda: separator.queryValue().currentValue == initial_width + 8)
            separator.queryValue().currentValue = initial_width
            eventually("Sidebar width restored", lambda: separator.queryValue().currentValue == initial_width)
            view = named("View", "panel")
            icons = named("Icons", "toggle button", view)
            listing = named("List", "toggle button", view)
            assert listing.getState().contains(at.STATE_PRESSED)
            activate(icons)
            eventually("Icons pressed", lambda: icons.getState().contains(at.STATE_PRESSED))
            grid = named(f"{folder.name} contents", "table")
            first = named("Row 1", "table row", grid)
            cells = [node for node in walk(first) if node.getRoleName() == "table cell"]
            assert [node.name for node in cells] == [
                "Conflict destination", "Conflict source", "Parity note.txt",
            ]
            assert cells[2].getIndexInParent() == 2
            activate(cells[2])
            eventually("the icon cell is selectable", lambda: selected(cells[2]))
            activate(listing)
            eventually("List pressed", lambda: listing.getState().contains(at.STATE_PRESSED))
            header = named("Size", "column header")
            activate(header)
            eventually("Size sort descending", lambda: header.description == "Descending")

            note = named("Parity note.txt", "table row")
            assert "Plain text, Jan 1, 2024 at 12:00 AM" in note.description, note.description
            activate(note)
            eventually("Preview target selected", lambda: selected(note))
            note_path = folder / "Parity note.txt"
            saved = note_path.read_bytes()

            def version_bytes_are(expected):
                try:
                    return note_path.read_bytes() == expected
                except FileNotFoundError:
                    # The restore may remove the outgoing file before publishing its replacement.
                    return False

            cli(exe, "history", "save", "--connected-folder", "space-0000000000000001",
                "--label", "Accessibility fixture", cwd=folder, timeout=45)
            live = b"Current file replacement.\n"
            note_path.write_bytes(live)
            assert note.queryComponent().grabFocus()
            key("F10", "Shift_L")
            activate(named("Version History", "menu item", named("Context Menu", "menu")))
            versions = named("Version History", "dialog")
            eventually("Version History hides the Settings control", lambda:
                       all(node.name != "Settings" for node in tree(window)))
            compare = eventually("Compare saved version", lambda: next(
                (n for n in tree(versions) if n.name.startswith("Compare version from ")), None))
            activate(compare)
            named("File Changed", "label", versions)
            activate(named("Technical Details", "button", versions))
            named(note_path.name, "label", versions)
            activate(named("Back to Versions", "button", versions))
            restore = eventually("Restore saved version", lambda: next(
                (n for n in tree(versions) if n.name.startswith("Restore version from ")), None))
            activate(restore)
            confirm = eventually("restore confirmation", lambda: next(
                (n for n in tree(window) if n.getRoleName() == "dialog" and n.name.startswith("Restore ")), None))
            activate(named("Restore", "button", confirm))
            eventually("Version History restored saved bytes", lambda: version_bytes_are(saved))
            versions = named("Version History", "dialog")
            undo = named("Undo", "button", versions)
            eventually("Undo is enabled after restoring", lambda: undo.getState().contains(at.STATE_SENSITIVE))
            activate(undo)
            eventually("Version History undo restored live bytes", lambda: version_bytes_are(live))
            activate(named("Close Version History", "button", versions))
            named("Settings", "button", named("Sidebar", "landmark"))
            note = named("Parity note.txt", "table row")
            activate(note)
            assert note.queryComponent().grabFocus()
            eventually("file row regained focus after Version History", lambda: focused(note))
            key("space")
            preview = named("Preview of Parity note.txt", "dialog")
            named("Path", "landmark", window)
            named("Parity note.txt", "table row", window)
            activate(named("Close Preview", "button", preview))
            eventually("Preview closed", lambda: not any(n.name == "Preview of Parity note.txt" for n in tree()))

            activate(named("Parity note.txt", "table row"))
            activate(named("History", "page tab", named("Panel", "page tab list")))
            activate(named("Restore Before restoring", "button"))
            eventually("History panel restored saved bytes", lambda: version_bytes_are(saved))
            toast = named(f"Restored {note_path.name}", "status bar")
            activate(named("Undo", "button", toast))
            eventually("History panel undo restored live bytes", lambda: version_bytes_are(live))
            activate(named("Info", "page tab", named("Panel", "page tab list")))

            sidebar = named("Sidebar", "landmark")
            for section in ("Standard Folders", "Connected Folders", "Drives", "Chats"):
                named(section, "panel", sidebar)
            assert selected(named(folder.name, "button", sidebar))
            files = named(f"{folder.name} contents", "table")
            recents_button = named("Recents", "button", sidebar)
            trash_button = named("Trash", "button", sidebar)
            expected = {
                node.name for node in tree(sidebar)
                if node.getRoleName() == "button" and node.getState().contains(at.STATE_FOCUSABLE)
            }
            assert {"Recents", "Trash", folder.name, "Settings"} <= expected, expected
            assert files.queryComponent().grabFocus()
            eventually("file list received focus before sidebar traversal", lambda:
                       any(focused(node) for node in tree(files)))
            without_focus = image_pixels(recents_button)
            for direction in (("Shift_L",), ()):
                assert files.queryComponent().grabFocus()
                eventually("file list received focus again", lambda:
                           any(focused(node) for node in tree(files)))
                reached = set()
                for _ in range(70):
                    key("Tab", *direction)
                    time.sleep(0.035)
                    for item in tree(sidebar):
                        if focused(item):
                            reached.add(item.name)
                            if item.name == "Recents":
                                eventually("Recents painted its focus indicator", lambda:
                                           image_pixels(item) != without_focus)
                    if expected <= reached:
                        break
                assert expected <= reached, (direction, expected - reached)

            assert recents_button.queryComponent().grabFocus()
            eventually("Recents focus", lambda: focused(recents_button))
            key("Return")
            named("Recent files", "table")
            assert trash_button.queryComponent().grabFocus()
            eventually("Trash focus", lambda: focused(trash_button))
            key("space")
            named("Trash contents", "list box")
            activate(named(folder.name, "button", sidebar))
            named(f"{folder.name} contents", "table")
            print("Tab and Shift+Tab reached sidebar controls with a visible ring, Return opened Recents, and Space opened Trash")
            recent_file = folder / "Recently edited.txt"
            recent_file.write_text("Recent disposable file.\n")
            activate(named("Recents", "button", sidebar))
            recents = named("Recent files", "table")
            recent_row = named(recent_file.name, "table row", recents)
            assert str(folder) in recent_row.description, recent_row.description
            activate(recent_row)
            eventually("Recents row selected through AT-SPI", lambda: selected(recent_row))
            activate(trash_button)
            eventually("only the current sidebar place is selected", lambda:
                       [n.name for n in walk(sidebar) if selected(n)] == ["Trash"])
            deleted = named("Date Deleted", "column header")
            assert deleted.description == "Descending", deleted.description
            by_name = named("Name", "column header")
            activate(by_name)
            eventually("Trash Name is the only sorted header",
                       lambda: by_name.description == "Ascending" and not deleted.description)
            trash_row = named("Private discard.txt", "list item")
            activate(named("Empty Trash…", "button"))
            empty = named("Empty the Trash?", "dialog")
            assert any("You can’t undo this." in node.name for node in tree(empty))
            named("Empty Trash", "button", empty)
            cancel = named("Cancel", "button", empty)
            eventually("focus stays within Trash confirmation", lambda: any(focused(n) for n in tree(empty)))
            activate(cancel)
            trash_row = named("Private discard.txt", "list item")
            activate(trash_row)
            activate(named("Delete Immediately…", "button"))
            delete = named("Delete “Private discard.txt” Immediately?", "dialog")
            named("Delete Immediately", "button", delete)
            activate(named("Cancel", "button", delete))
            first = trash / "files" / "Private discard.txt"
            assert first.is_file()
            # Delete Immediately is tied to the selected identity. Empty Trash
            # uses the current system-wide Trash as of confirmation.
            activate(named("Delete Immediately…", "button"))
            confirm = named("Delete “Private discard.txt” Immediately?", "dialog")
            replacement = first.with_name("replacement")
            replacement.write_text("A different item at the same path.\n")
            replacement.replace(first)
            with announcements() as heard:
                activate(named("Delete Immediately", "button", confirm))
                message = "Nothing was deleted. Already gone: 1 item."
                named(message, "status bar")
                heard(message, 1)
            assert first.read_text() == "A different item at the same path.\n"
            print("Trash preserved a replacement and announced the selected deletion result through AT-SPI")
            # The Engine snapshots Trash at execution, including items that arrived after review.
            activate(named("Empty Trash…", "button"))
            confirm = named("Empty the Trash?", "dialog")
            incoming = trash / "files" / "Arrived during review.txt"
            incoming.write_text("Still in Trash.\n")
            accept = named("Empty Trash", "button", confirm)
            with announcements() as heard, hold_desktop_engine(desktop, scratch / "state"):
                activate(accept)
                named("Emptying the Trash…", "status bar")
                heard("Emptying the Trash…", 1)
            eventually("successful Empty Trash removed both current files",
                       lambda: not first.exists() and not incoming.exists())
            eventually("the Trash busy status disappears",
                       lambda: not any(n.name == "Emptying the Trash…" for n in tree()))
            print("Empty Trash announced its busy state politely and cleared it after success")

            activate(named("Settings", "button"))
            tabs = named("Settings Pages", "page tab list")
            activate(named("Appearance", "page tab", tabs))
            theme = named("Color Mode", "button")
            activate(theme)
            menu = named("Color Mode", "menu")
            options = [n for n in walk(menu) if n.getRoleName() == "radio menu item"]
            assert len(options) >= 3 and sum(n.getState().contains(at.STATE_CHECKED) for n in options) == 1
            assert focused(options[0])
            key("Down")
            eventually("appearance dropdown focuses another choice", lambda: focused(options[1]))
            key("Escape")
            eventually("appearance dropdown returned focus to Theme", lambda: focused(theme))
            activate(named("Automations", "page tab", tabs))
            page = named("Automations", "scroll pane")
            limits = named("Limits", "button", page)
            assert has_state(limits, at.STATE_COLLAPSED)
            activate(limits)
            eventually("Limits reports expanded", lambda: has_state(limits, at.STATE_EXPANDED))
            named("Model spending for one request, No limit", "label", page)
            named("Continue requests when handed-out work or background jobs finish",
                  "toggle button", page)
            activate(limits)
            eventually("Limits reports collapsed", lambda: has_state(limits, at.STATE_COLLAPSED))
            activate(named("About", "page tab", tabs))
            activate(named("Take the Tour", "button"))
            named("Start Tour", "button")
            eventually("the tour hides the Sidebar", lambda: all(node.name != "Sidebar" for node in tree()))
            activate(named("Skip", "button"))
            named("Settings", "button", named("Sidebar", "landmark"))
            print("Go to Folder, Version History, Preview, Trash, Settings, and tour passed")
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)



def tour_failures(exe, folder, scratch):
    state = scratch / "state"
    (state / "native-window/tour-done.json").unlink()
    (state / "connected-folder-registry.json").unlink()
    documents = folder.parent / "Documents"
    documents.mkdir(exist_ok=True)
    (documents / "Another folder").mkdir()
    target = documents / "AmpleFile"
    target.write_text("A file with the name the tour needs")
    programs = scratch / "bin"
    programs.mkdir()
    fixture = ROOT / "benchmarks/native/product-parity/worker-chat/pi-fixture.py"
    (programs / "pi").symlink_to(fixture)
    engine = state / "engine"
    engine.mkdir(exist_ok=True)
    (engine / "harness-choices.json").write_text(json.dumps({
        "version": 1, "default": {"id": "pi", "model": "fixture/chat-fixture"},
        "scopes": {}, "chats": {}, "reasoning": {},
    }))
    os.environ.update(PATH=f"{programs}:/usr/bin:/bin", AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1",
                      PI_CODING_AGENT_DIR=str(scratch / "pi"), AMPLEFILE_TOUR_SUGGESTIONS="1")
    with process(exe, str(folder.parent), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1280, 800))
            # The mapped file window can still be waiting for its first paint.
            at.Registry.generateMouseEvent(90, 90, "abs")
            activate(named("Start Tour", "button"))
            documents.chmod(0)
            activate(named("Next", "button"))
            make = named("Try a Folder", "dialog")
            named("AmpleFile couldn’t open Documents.", "notification", make)
        finally:
            documents.chmod(0o700)
            subprocess.run([exe, "--quit"], timeout=8, check=False)

    with process(exe, str(folder.parent), stderr=(scratch / "desktop.log").open("w")):
        try:
            focus_window("AmpleFile", (1280, 800))
            # The mapped file window can still be waiting for its first paint.
            at.Registry.generateMouseEvent(90, 90, "abs")
            activate(named("Start Tour", "button"))
            activate(named("Next", "button"))
            activate(named("Make the Folder", "button"))
            named("AmpleFile couldn’t make the folder in Documents.", "notification")
            target.unlink()
            activate(named("Choose Another Folder…", "button"))
            # This walk owns the portal name and leaves FileChooser unimplemented.
            activate(named("Choose a Folder…", "button"))
            named("AmpleFile couldn’t open that folder.", "notification")
            activate(named("Make the Folder", "button"))
            eventually("tour created the folder", target.is_dir, timeout=30)
            open_step = named("AmpleFile", "dialog")
            named("Double-click AmpleFile to open it.", "label", open_step)
            spotlight = named("AmpleFile", "table row", open_step)
            eventually("spotlighted folder is selected", lambda: selected(spotlight))
            assert [node.name for node in tree(open_step) if node.getRoleName() == "table row"] == [
                "AmpleFile"
            ]
            target.rmdir()
            named("AmpleFile couldn’t find the folder in Documents.", "notification")
            activate(named("Skip", "button"))
            activate(named("Settings", "button"))
            activate(named("About", "page tab"))
            activate(named("Take the Tour", "button"))
            activate(named("Start Tour", "button"))
            activate(named("Next", "button"))
            activate(named("Make the Folder", "button"))
            open_step = named("AmpleFile", "dialog")
            activate(named("AmpleFile", "table row", open_step))
            named("AmpleFile", "frame")
            connect = named("Connect This Folder", "button")
            (target / ".amplefile").write_text("A file in the way of the Connected Folder record")
            activate(connect)
            named("AmpleFile couldn’t connect this folder.", "notification")
            print("First tour uses the released wording for Documents, creation, picker, missing-folder, and connection failures")
            (target / ".amplefile").unlink()
            activate(named("Connect This Folder", "button"))
            named("Connected Folder", "dialog")
            activate(named("Next", "button"))
            named("Worker Model, Fixture Model", "button", named("AI Agent Apps", "dialog"))
            activate(named("Next", "button"))
            named("Message the Worker", "dialog")
            calls = scratch / "home" / "peer" / "calls.jsonl"
            # Hold a fresh Connected Folder on the tour's Message step past
            # the debounce used when its Info panel is eligible.
            time.sleep(1.5)
            assert not calls.exists() or "Suggest up to four short requests" not in calls.read_text()
            activate(named("Skip", "button"))
            named("Outline the cedar delivery", "button")
            assert "Suggest up to four short requests" in calls.read_text()
            print("The spotlighted folder opens through AT-SPI and requests its first suggestions after the tour")
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)


def settings_controls(exe, folder, scratch):
    system_services = scratch / "system" / "dbus-1" / "services"
    system_services.mkdir(parents=True)
    os.environ["XDG_DATA_DIRS"] = str(scratch / "system") + ":/usr/local/share:/usr/share"
    (system_services / "org.gnome.Nautilus.service").write_text(
        "[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/usr/bin/nautilus\n")
    programs = scratch / "bin"
    programs.mkdir()
    fixture = ROOT / "benchmarks/native/product-parity/worker-chat/pi-fixture.py"
    shutil.copy(fixture, programs / "pi")
    (programs / "pi").chmod(0o700)
    os.environ.update(PATH=f"{programs}:/usr/bin:/bin", AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1",
                      PI_CODING_AGENT_DIR=str(scratch / "pi"), AMPLEFILE_FIXTURE_REASONING="1",
                      AMPLEFILE_CUSTOMIZE_JOURNEY="1")
    engine = scratch / "state" / "engine"
    engine.mkdir()
    (engine / "harness-choices.json").write_text(json.dumps({
        "version": 1, "default": {"id": "pi", "model": "fixture/chat-fixture"},
        "scopes": {}, "chats": {}, "reasoning": {},
    }))
    registry_path = scratch / "state" / "connected-folder-registry.json"
    registry = json.loads(registry_path.read_text())
    for i in range(2, 14):
        path = folder.parent / f"A Fixture Folder {i:02d}"
        (path / ".amplefile").mkdir(parents=True)
        identity = dict(registry["connectedFolders"][0], id=f"space-{i:016x}",
                        connectedFolderRoot=str(path), name=path.name)
        (path / ".amplefile" / "connected-folder.json").write_text(json.dumps(identity))
        registry["connectedFolders"].append(identity)
    saved_registry = json.dumps(registry)
    registry_path.write_text(saved_registry)
    (scratch / "state" / "smart-search.json").write_text(json.dumps({
        "version": 2, "folders": {registry["connectedFolders"][0]["id"]: {"mode": "paused"}},
    }))
    drafts = scratch / "state" / "native-window" / "chat-drafts"
    drafts.mkdir()
    draft_key = (registry["connectedFolders"][0]["id"] + "\0conversation-planning").encode()
    draft = drafts / (hashlib.sha256(draft_key).hexdigest() + ".json")
    draft.write_text(json.dumps({"text": "", "items": ["Parity note.txt"]}))
    presets = scratch / "state" / "native-window" / "appearance-presets.json"
    presets.write_text("invalid JSON")
    preferences = presets.with_name("appearance.json")
    preferences.write_text("invalid JSON")
    proposals = scratch / "state" / "management"
    proposals.mkdir()
    proposal = proposals / "review.amplefile-automation.json"
    def watch(folder_id):
        return {"kind": "files-changed", "connectedFolder": folder_id,
                "watch": {"kind": "tree", "path": "", "recursive": False, "extensions": [".md"]},
                "debounceSeconds": 1, "cooldownMinutes": 0, "ifMissed": "run"}

    review = {
        "kind": "amplefile.automation", "version": 6, "id": "automation-settings-a11y",
        "createdBy": "human", "createdAt": "2025-01-01T00:00:00.000Z",
        "title": "Disposable review", "trigger": watch(registry["connectedFolders"][0]["id"]),
        "steps": [{"kind": "agent", "id": "note", "message": "Summarize the new notes."}],
    }
    proposal.write_text(json.dumps(review))
    with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")) as desktop:
        try:
            focus_window("AmpleFile", (1280, 800))
            chats = named("Chats", "panel")
            activate(named(f"Planning — {folder.name}", "button", chats))
            named("Plan the project", "paragraph")
            attachments = named("Attached files", "list")
            item = named("Parity note.txt", "list item", attachments)
            activate(named("Remove Parity note.txt", "button", item))
            eventually("removing an attachment clears the draft", lambda: not draft.exists())
            eventually("the empty attachment list is gone", lambda:
                       not any(n.name == "Attached files" for n in tree()))
            context = named("Context. Usage updates after the next reply", "button")
            assert has_state(context, at.STATE_COLLAPSED)
            assert not has_state(context, at.STATE_HAS_POPUP)
            activate(context)
            details = named("Context", "dialog")
            assert has_state(context, at.STATE_EXPANDED)
            assert not has_state(context, at.STATE_HAS_POPUP)
            assert controls(context, details)
            named("Compact Chat", "button", details)
            named("Updates after the next reply", "label", details)
            activate(context)
            eventually("Context closed", lambda: not any(
                n.name == "Context" and n.getRoleName() == "dialog" for n in tree()))
            assert has_state(context, at.STATE_COLLAPSED)
            choose = eventually("Worker Model trigger", lambda: next(
                (n for n in tree() if n.getRoleName() == "button" and n.name.startswith("Change the model saved for ")), None))
            activate(choose)
            choices = named("Chat Models", "list box")
            group = named("Default", "panel", choices)
            model = named("Fixture Model", "list item", group)
            eventually("Worker default model is selected", lambda: selected(model))
            alternate = named("Second Fixture Model", "list item",
                              named("Pi · fixture", "panel", choices))
            assert not selected(alternate)
            assert has_state(choose, at.STATE_EXPANDED)
            assert controls(choose, choices)
            assert has_state(named("Low", "radio button"), at.STATE_CHECKED)
            assert not has_state(named("High", "radio button"), at.STATE_CHECKED)
            waiting = named("Claude Code", "list item", choices)
            assert waiting.parent == choices and not selected(waiting)
            activate(alternate)
            eventually("model picker closes after selection", lambda: not any(
                n.name == "Chat Models" for n in tree()))
            choose = eventually("Worker Model trigger reflects the override", lambda: next(
                (n for n in tree() if n.getRoleName() == "button" and
                 n.name.startswith("Change the model saved for ") and "Second Fixture Model" in n.name), None))
            activate(choose)
            choices = named("Chat Models", "list box")
            default = named("Use Default", "list item", choices)
            assert default.parent == choices and not selected(default)
            assert not any(n.getRoleName() == "panel" and not n.name for n in tree(choices))
            activate(named("Model Settings", "button"))
            tabs = named("Settings Pages", "page tab list")
            assert selected(named("AI Models", "page tab", tabs))
            row = named(folder.name, "combo box")
            eventually("the calling Connected Folder's model row receives focus", lambda: focused(row))
            activate(row)
            named("Search Models", "entry")
            key("Escape")
            eventually("the model picker closed", lambda: not any(n.name == "Search Models" for n in tree()))
            models = named("AI Models", "scroll pane")
            registry_path.write_text("invalid JSON")
            try:
                activate(named("AI Models", "page tab", tabs))
                alert = named("expected value at line 1 column 1",
                              "notification", models)
                named(folder.name, "combo box", models)
            finally:
                registry_path.write_text(saved_registry)
            activate(named("Try Again", "button", alert))
            eventually("AI Models clears the failed read",
                       lambda: not any(n.getRoleName() == "notification" for n in tree(models)))

            activate(named("Appearance", "page tab", tabs))
            appearance = named("Appearance", "scroll pane")
            named("Saved appearance settings could not be read. Your next change will try to save them again.",
                  "notification", appearance)
            named("Saved presets could not be read. Export any presets you want to keep before saving again.",
                  "notification", appearance)
            named("Color Mode", "button", appearance)
            assert not any(n.name == "Try Again" for n in tree(appearance))
            presets.unlink()
            preferences.unlink()

            registry_path.write_text("invalid JSON")
            try:
                activate(named("AI Models", "page tab", tabs))
                models = named("AI Models", "scroll pane")
                alert = named("expected value at line 1 column 1", "notification", models)
                assert not any(n.name.startswith("No AI agent app is ready") or n.name == "No Models Available"
                               for n in tree(models))
            finally:
                registry_path.write_text(saved_registry)
            activate(named("Try Again", "button", alert))
            named(folder.name, "combo box", models)

            activate(named("AI Providers", "page tab", tabs))
            providers = named("AI Providers", "scroll pane")
            named("Add Google API Key", "button", providers)
            image_model = scratch / "state/image-model.json"
            image_model.mkdir()
            image_error = "Is a directory (os error 21)"
            try:
                activate(named("AI Models", "page tab", tabs))
                activate(named("AI Providers", "page tab", tabs))
                alert = named(image_error, "notification", providers)
                retry_providers = named("Try Again", "button", alert)
            finally:
                image_model.rmdir()
            activate(retry_providers)
            eventually("Image Providers clears the read error after Retry",
                       lambda: not any(node.name == image_error for node in tree(providers)))
            named("Add Google API Key", "button", providers)

            activate(named("Command Line", "page tab", tabs))
            activate(named("Add to Terminal", "button"))
            named("amplefile-native is in Terminal. Open a new window to use it.", "status bar")
            activate(named("Copy Skill", "button"))
            named("Skill copied", "status bar")
            activate(named("Recently Deleted", "page tab", tabs))
            retention = named("Keep Deleted Items", "spin button")
            assert retention.queryEditableText().setTextContents("35")
            activate(named("Save", "button"))
            named("Saved", "status bar")
            deleted = named("Recently Deleted", "scroll pane")
            retention_file = scratch / "state" / "recently-deleted" / "settings.json"
            saved_retention = retention_file.read_bytes()
            retention_file.write_text('{"retentionDays":0}')
            try:
                activate(named("Recently Deleted", "page tab", tabs))
                alert = named("Invalid Recently Deleted retention.",
                              "notification", deleted)
                assert value(named("Keep Deleted Items", "spin button", deleted)) == "35"
            finally:
                retention_file.write_bytes(saved_retention)
            activate(named("Try Again", "button", alert))
            eventually("Recently Deleted clears the failed read",
                       lambda: not any(n.getRoleName() == "notification" for n in tree(deleted)))

            mimeapps = scratch / "config" / "mimeapps.list"
            mimeapps.mkdir()
            try:
                activate(named("File Manager", "page tab", tabs))
                page = named("File Manager", "scroll pane")
                show = named("Show Files from Other Apps", "panel", page)
                named("Desktop settings file is too large or is not a regular file.",
                      "notification", show)
                named("Checking", "label", show)
                assert not any(n.getRoleName() in ("toggle button", "push button", "button")
                               for n in tree(page))
            finally:
                mimeapps.rmdir()
            eventually("File Manager recovers on the next status check", lambda: any(
                n.name == "Open Folders with This Preview" and n.getRoleName() == "toggle button"
                for n in tree(page)), timeout=18)
            named("Choose Files in Other Apps", "toggle button", page)
            assert not any(n.name == "Preview File Reveal" for n in tree(page))
            show = named("Show Files from Other Apps", "panel", page)
            description = ("When an app, such as your browser's downloads list, asks to show a "
                           "file in its folder, AmpleFile opens the folder with the file selected, "
                           "starting if it isn't running.")
            named(description, "label", show)
            named("Off: Files shows them.", "status bar", show)
            assert not any(n.getRoleName() == "toggle button" for n in tree(show))
            service = scratch / "data/dbus-1/services/org.freedesktop.FileManager1.service"
            service.parent.mkdir(parents=True, exist_ok=True)
            image = scratch / "Moved AmpleFile.AppImage"
            service.write_text("# Written by AmpleFile\n[D-BUS Service]\n"
                               f"Name=org.freedesktop.FileManager1\nExec='{image}'\n")
            try:
                eventually("Settings observes the other copy without reopening the pane", lambda:
                           any(node.name == f"Set up for another copy of AmpleFile ({image})."
                               for node in tree(show)), timeout=15)
            finally:
                service.unlink()

            activate(named("Search", "page tab", tabs))
            search = named("Search", "scroll pane")

            def paused_index():
                heading = named(folder.name, "heading", search)
                index = named("Smart Search", "landmark", search)
                assert heading.parent == index.parent == search
                named("Paused", "status bar", index)

            paused_index()
            registry_path.write_text("invalid JSON")
            read_error = "expected value at line 1 column 1"
            try:
                error = named(read_error, "notification", search)
                assert error.parent == search
                paused_index()
            finally:
                registry_path.write_text(saved_registry)
            activate(named("Try Again", "button", search))
            eventually("Search clears the error after Retry", lambda:
                       not any(n.name == read_error for n in tree(search)))
            paused_index()

            activate(named("Automations", "page tab", tabs))
            named("Ready to Turn On", "heading")
            def pending(action, label, scope=None):
                button = named(action, "button", scope)
                with hold_desktop_engine(desktop, scratch / "state"):
                    activate(button)
                    status = named(label, "button")
                    assert not status.getState().contains(at.STATE_SENSITIVE), label

            pending("Turn On", "Turning On…")
            named("Automation turned on", "status bar")
            listing = named("Automations", "list box")
            eventually("the new Automation option is selected",
                       lambda: selected(named("Disposable review", "list item", listing)))

            other = proposals / "other.amplefile-automation.json"
            other.write_text(json.dumps(dict(review, id="automation-settings-second",
                                             title="Second review",
                                             trigger=watch(registry["connectedFolders"][1]["id"]))))
            cli(exe, "automations", "enable", "--proposal", str(other), "--request-id", str(uuid.uuid4()))
            activate(named("About", "page tab", tabs))
            activate(named("Automations", "page tab", tabs))
            filters = named("Connected Folder", "panel")
            all_folders = named("All", "toggle button", filters)
            assert all_folders.getState().contains(at.STATE_PRESSED)
            named(folder.name, "toggle button", filters)
            other_folder = named(registry["connectedFolders"][1]["name"], "toggle button", filters)
            activate(other_folder)
            eventually("the Connected Folder filter is pressed", lambda:
                       has_state(other_folder, at.STATE_PRESSED))
            listing = named("Automations", "list box")
            eventually("the filter selects the sole matching option", lambda:
                       [node.name for node in tree(listing) if node.getRoleName() == "list item"] == ["Second review"])
            assert selected(named("Second review", "list item", listing))
            activate(all_folders)
            activate(named("Disposable review", "list item", listing))
            eventually("the clicked Automation option is selected", lambda:
                       selected(named("Disposable review", "list item", listing)))

            actions = named("Automation actions", "panel")
            pending("Turn Off", "Turning Off…", actions)
            named("Automation turned off", "status bar")
            pending("Turn On", "Turning On…", actions)
            named("Automation turned on", "status bar")
            pending("Turn Off", "Turning Off…", actions)
            named("Automation turned off", "status bar")
            activate(named("Delete", "button", actions))
            dialog = named("Delete “Disposable review”?", "dialog")
            pending("Delete Automation", "Deleting…", dialog)
            named("Automation deleted", "status bar")
            proposal.unlink()
            (proposals / "invalid.amplefile-automation.json").write_text("not JSON")
            tabs = named("Settings Pages", "page tab list")
            activate(named("About", "page tab", tabs))
            activate(named("Automations", "page tab", tabs))
            named("Automation Files", "heading")
            print("Scoped model destination, Settings confirmations, and Automation proposal actions passed")
            activate(named("Close Settings", "button"))
            composer = named("Message Worker", "entry")
            peer = scratch / "home" / "peer"
            peer.mkdir(exist_ok=True)
            pause = peer / "pause-first-step"
            pause.touch()
            assert composer.queryEditableText().setTextContents("Review the live steps fixture")
            send = eventually("Send Message is enabled for the entered draft", lambda: next(
                (node for node in tree() if node.name == "Send Message"
                 and node.getRoleName() == "button" and has_state(node, at.STATE_SENSITIVE)),
                None))
            activate(send)
            try:
                named("Working…", "label")
            finally:
                pause.unlink()
            trail = named("Turn Steps", "panel")
            assert has_state(trail, at.STATE_BUSY)
            named("Read", "label", trail)
            named("Parity note.txt", "button", trail)
            command = eventually("the live command appears in Turn Steps", lambda: next(
                (node for node in tree(trail) if node.name.startswith("Ran printf ")), None))
            assert has_state(command, at.STATE_COLLAPSED)
            activate(command)
            eventually("recorded command expanded", lambda: any(
                node.name.startswith("Ran printf ") and has_state(node, at.STATE_EXPANDED)
                for node in tree()
            ))
            named("Recorded Command", "label", named("Turn Steps", "panel"))
            (peer / "settle").touch()
            named("The first reply is finished.", "paragraph")
            settled = named("Turn Steps", "panel")
            eventually("settled Turn Steps is no longer busy", lambda: not has_state(settled, at.STATE_BUSY))
            print("Working text, busy and settled Turn Steps, file read and expandable command passed")
        finally:
            subprocess.run([exe, "--quit"], timeout=8, check=False)


def seed_update_offer(scratch):
    prefix = scratch / "npm"
    programs = prefix / "bin"
    package = "@earendil-works/pi-coding-agent"
    installed = prefix / "lib/node_modules" / package
    programs.mkdir(parents=True)
    installed.mkdir(parents=True)
    fixture = ROOT / "benchmarks/native/product-parity/worker-chat/pi-fixture.py"
    version_file = installed / "version"
    version_file.write_text("0.62.0")
    (installed / "pi").write_text(fixture.read_text().replace(
        'print("0.62.0")', 'print(Path(__file__).resolve().with_name("version").read_text())'))
    (installed / "pi").chmod(0o700)
    (installed / "package.json").write_text(json.dumps({"name": package}))
    (programs / "pi").symlink_to(installed / "pi")
    latest = programs / "offered-version"
    latest.write_text("0.63.0")
    npm = programs / "npm"
    npm.write_text("#!/bin/sh\n"
                   'if [ "$1" = install ]; then\n'
                   '  [ "$2" = --global ] && [ "$3" = --prefix ] || exit 2\n'
                   f'  [ "$8" = "{package}@0.64.0" ] || exit 2\n'
                   f'  printf "0.64.0" > "$4/lib/node_modules/{package}/version"\n'
                   '  exit 0\nfi\n'
                   '[ "$1" = outdated ] || exit 3\n'
                   "version=$(cat \"${0%/*}/offered-version\")\n"
                   "printf '%s' \"$version\" > \"${0%/*}/queried-version\"\n"
                   f"printf '{{\"{package}\":{{\"latest\":\"%s\"}}}}\\n' \"$version\"\n"
                   "exit 1\n")
    npm.chmod(0o700)
    os.environ.update(PATH=f"{programs}:/usr/bin:/bin", AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1",
                      PI_CODING_AGENT_DIR=str(scratch / "pi"))
    profile = scratch / "state"
    engine = profile / "engine"
    engine.mkdir(exist_ok=True)
    (engine / "harness-choices.json").write_text(json.dumps({
        "version": 1, "default": {"id": "pi", "model": "fixture/chat-fixture"},
        "scopes": {}, "chats": {}, "reasoning": {},
    }))
    return programs, latest, version_file


def app_updates(exe, folder, scratch):
    programs, latest, version_file = seed_update_offer(scratch)
    profile = scratch / "state"
    saved = profile / "native-window/dismissed-app-updates.json"

    def providers():
        activate(named("Settings", "button"))
        activate(named("AI Providers", "page tab", named("Settings Pages", "page tab list")))
        return named("AI Providers", "scroll pane")

    for restart in (False, True):
        with process(exe, str(folder), fresh_tree=restart,
                     stderr=(scratch / "desktop.log").open("a")) as desktop:
            try:
                focus_window("AmpleFile", (1280, 800))
                if not restart:
                    activate(named("Hide Pi Update", "button"))
                    eventually("dismissal persists the offered version", lambda:
                               json.loads(saved.read_text()).get("pi") == "0.63.0")
                page = providers()
                named("Update Pi", "button", page)
                key("Escape")
                eventually("AI Providers closed", lambda:
                           not any(n.name == "Settings Pages" for n in tree()))
                assert not any(n.name in ("Hide Pi Update", "Update Pi") for n in tree())
                if restart:
                    latest.write_text("0.64.0")
                    page = providers()
                    eventually("AI Providers requested the new advisory", lambda:
                               (programs / "queried-version").read_text() == "0.64.0")
                    key("Escape")
                    eventually("AI Providers closed", lambda:
                               not any(n.name == "Settings Pages" for n in tree()))
                    named("Hide Pi Update", "button")

                    activate(named(f"Planning — {folder.name}", "button"))
                    assert named("Message Worker", "entry").queryEditableText().setTextContents("fixture waiting")
                    activate(named("Send Message", "button"))
                    calls = scratch / "home/peer/calls.jsonl"
                    eventually("Engine accepted the turn before the update", lambda:
                               "fixture waiting" in calls.read_text())
                    activate(named("Update Pi", "button"))
                    named("Waiting to Update Pi…", "status bar")
                    activate(named("Cancel Pi Update", "button"))
                    (scratch / "home/peer/settle").touch()
                    named("The first reply is finished.", "paragraph")
                    update = named("Update Pi", "button")
                    settings = named("Settings", "button")
                    update_y = update.queryComponent().getExtents(at.DESKTOP_COORDS)[1]
                    settings_y = settings.queryComponent().getExtents(at.DESKTOP_COORDS)[1]
                    assert update_y < settings_y
                    activate(update)
                    eventually("sidebar installed the offered version",
                               lambda: version_file.read_text() == "0.64.0")
                    eventually("successful update cleared the offer",
                               lambda: not any(n.name == "Update Pi" for n in tree()))
            finally:
                subprocess.run([exe, "--quit"], timeout=8, check=False)
                desktop.wait(timeout=8)
    print("Pi update dismissal persists per version, Settings keeps the offer, and a waiting update names Pi")


def ask_portal(options, title="Choose a File", method="OpenFile", parent="", bus=None):
    bus = portal_frontend(bus)
    result = []

    def finished(bus, pending, _):
        try:
            result.append(bus.call_finish(pending).unpack())
        except GLib.Error as error:
            result.append(error)

    # A chooser may stay open during several keyboard and visual checks.
    # Each completion still has its own short wait after the final action.
    bus.call(
        PICKER_BUS, PORTAL_PATH, PICKER_INTERFACE, method,
        GLib.Variant("(osssa{sv})", (
            PICKER_REQUEST, "org.example.ATWalk", parent, title, options,
        )), None, Gio.DBusCallFlags.NONE, 60000, None, finished, None,
    )

    def received():
        while GLib.MainContext.default().iteration(False):
            pass
        if result and isinstance(result[0], GLib.Error):
            raise AssertionError(str(result[0]))
        return result

    return received


@contextmanager
def chooser_backend(exe, scratch):
    global observed_frame
    observed_frame = False
    with process(exe, "--file-picker-portal", stderr=(scratch / "picker.log").open("a")) as backend:
        eventually("chooser owns its portal backend", lambda: PICKER_BUS in portal_frontend().call_sync(
            "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
            "ListNames", None, None, Gio.DBusCallFlags.NONE, 2000, None,
        ).unpack()[0])
        yield backend


def chooser_activation(exe, folder, scratch):
    # A separate service directory limits auto-activation to this sandbox.
    services = scratch / "portal-services"
    services.mkdir()
    command = exe.replace("\\", "\\\\").replace('"', '\\"')
    (services / f"{PICKER_BUS}.service").write_text(
        f'[D-BUS Service]\nName={PICKER_BUS}\nExec="{command}" --file-picker-portal\n'
    )
    config = scratch / "portal-bus.conf"
    config.write_text(f"""<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
  "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:abstract=amplefile-picker-test-{os.getpid()}</listen>
  <servicedir>{escape(str(services))}</servicedir>
  <policy context="default">
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
    <allow own="*"/>
  </policy>
</busconfig>
""")
    with process("dbus-daemon", f"--config-file={config}", "--nofork", "--print-address=1",
                 stdout=subprocess.PIPE, text=True) as daemon:
        bus = Gio.DBusConnection.new_for_address_sync(
            daemon.stdout.readline().strip(),
            Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
            None, None,
        )
        try:
            def owner():
                return bus.call_sync(
                    "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                    "GetNameOwner", GLib.Variant("(s)", (PICKER_BUS,)), None,
                    Gio.DBusCallFlags.NO_AUTO_START, 1000, None,
                ).unpack()[0]

            def idle():
                return not bus.call_sync(
                    "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                    "NameHasOwner", GLib.Variant("(s)", (PICKER_BUS,)), None,
                    Gio.DBusCallFlags.NO_AUTO_START, 1000, None,
                ).unpack()[0]

            options = {"current_folder": GLib.Variant("ay", os.fsencode(folder) + b"\0")}
            processes = []
            for title in ("First Activated Chooser", "Second Activated Chooser"):
                assert idle()
                reply = ask_portal(options, title, bus=bus)
                name = eventually("D-Bus activated the chooser", owner)
                pid = bus.call_sync(
                    "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                    "GetConnectionUnixProcessID", GLib.Variant("(s)", (name,)), None,
                    Gio.DBusCallFlags.NO_AUTO_START, 1000, None,
                ).unpack()[0]
                processes.append(pid)
                pidfd = os.pidfd_open(pid)
                try:
                    exited = select.poll()
                    exited.register(pidfd, select.POLLIN)
                    focus_window(title)
                    bus.call_sync(
                        name, PICKER_REQUEST, "org.freedesktop.impl.portal.Request", "Close",
                        None, None, Gio.DBusCallFlags.NO_AUTO_START, 2000, None,
                    )
                    assert eventually("activated chooser cancelled", reply)[0][0] == 1
                    # The journey supervisor can still be holding the exited child for reaping.
                    eventually("idle chooser exited and released its bus name", lambda:
                               idle() and bool(exited.poll(0)), timeout=8)
                finally:
                    os.close(pidfd)
            assert processes[0] != processes[1], processes
        finally:
            bus.close_sync(None)


def chooser(exe, folder, scratch):
    appearance = PortalSettings({
        "org.freedesktop.appearance": {"color-scheme": GLib.Variant("u", 2)},
    })
    registry_path = scratch / "state" / "connected-folder-registry.json"
    registry = json.loads(registry_path.read_text())
    template = registry["connectedFolders"][0]
    for index, label, month in [(2, "Older Folder", 1), (3, "Removing Folder", 3),
                                (4, "Missing Folder", 4), (5, "Newest Folder", 5)]:
        path = folder.parent / label
        identity = dict(template, connectedFolderRoot=str(path), name=label,
                        id=f"space-{index:016x}", updatedAt=f"2026-{month:02d}-02T00:00:00Z")
        if label != "Missing Folder":
            (path / ".amplefile").mkdir(parents=True)
            (path / ".amplefile" / "connected-folder.json").write_text(json.dumps(identity))
        if label == "Removing Folder":
            registry["pendingRemovals"] = [{
                "connectedFolderId": identity["id"], "connectedFolderRoot": str(path), "storage": "linked",
            }]
        registry["connectedFolders"].append(identity)
    registry_path.write_text(json.dumps(registry))
    with x11_parent() as (parent, map_chooser, verify_parent), chooser_backend(exe, scratch) as backend:
        (folder / "part2.md").write_text("A markdown document.\n")
        (folder / "Part10.py").write_text("print(10)\n")
        (folder / ".hidden.txt").write_text("Hidden fixture.\n")
        reply = ask_portal({
            "modal": GLib.Variant("b", True),
            "filters": GLib.Variant("a(sa(us))", [("Text Files", [(0, "*.txt")])]),
            "current_filter": GLib.Variant("(sa(us))", ("Plain Text", [(1, "text/plain")])),
            "choices": GLib.Variant("a(ssa(ss)s)", [
                ("preview", "Preview Changes", [], "false"),
                ("format", "Output Format", [("compact", "Compact"), ("full", "Full")], "compact"),
            ]),
        }, parent=parent)
        child = map_chooser()
        assert focus_window("Choose a File", expected_size=(850, 550)) == child
        verify_parent(child)
        named("Choose a File — AmpleFile", "frame")
        sidebar = named("Sidebar", "landmark")
        brand = named("AmpleFile", "image", sidebar)

        def painted_sidebar(rgb):
            while GLib.MainContext.default().iteration(False):
                pass
            actual = tile_color(sidebar)
            if actual != bytes.fromhex(rgb):
                raise RuntimeError(f"Sidebar is #{actual.hex()} instead of #{rgb}; "
                                   f"extents {sidebar.queryComponent().getExtents(at.DESKTOP_COORDS)}")
            return True

        eventually("chooser follows the portal's light preference", lambda: painted_sidebar("f1f1f4"))
        assert tuple(brand.queryComponent().getExtents(at.DESKTOP_COORDS))[2:] == (130, 24)
        light_logo = image_pixels(brand)
        appearance.change("org.freedesktop.appearance", "color-scheme", GLib.Variant("u", 1))
        eventually("the same open chooser repaints in dark mode", lambda: painted_sidebar("28282c"))
        assert tuple(brand.queryComponent().getExtents(at.DESKTOP_COORDS))[2:] == (130, 24)
        dark_logo = image_pixels(brand)
        assert light_logo != dark_logo
        for logo, background in [(light_logo, "f1f1f4"), (dark_logo, "28282c")]:
            assert len(logo) == 130 * 24 * 3
            assert sum(logo[i:i+3] != bytes.fromhex(background) for i in range(0, len(logo), 3)) > 250
        named("Places", "panel", sidebar)
        registered = named("Connected Folders", "panel", sidebar)
        assert [node.name for node in tree(registered) if node.getRoleName() == "button"] == [
            "Newest Folder", "Older Folder", folder.name,
        ]
        activate(named("Computer", "button", sidebar))
        path = named("Folder path", "entry")
        eventually("at the root", lambda: value(path) == "/")
        assert not named("Parent folder", "button").getState().contains(at.STATE_SENSITIVE)
        activate(named(folder.name, "button", registered))
        path = named("Folder path", "entry")
        eventually("chooser moved to the Connected Folder", lambda: value(path) == str(folder))
        filter_control = named("File type", "combo box")
        assert not named("Open", "button").getState().contains(at.STATE_SENSITIVE)
        items = named("Folder contents", "table")
        for header in ("Name", "Date Modified", "Size", "Kind"):
            named(header, "column header", items)
        stale_row = named("Part10.py", "table row", items)
        named("Part10.py", "table cell", stale_row)
        named("Python source", "table cell", stale_row)
        stale_action = stale_row.queryAction()
        hidden = named("Hidden files", "check box")
        assert not hidden.getState().contains(at.STATE_CHECKED)
        activate(hidden)
        named(".hidden.txt", "table row", items)
        assert hidden.getState().contains(at.STATE_CHECKED)
        activate(hidden)

        def natural_order(before, after):
            names = [n.name for n in tree(items) if n.getRoleName() == "table row"]
            if (".hidden.txt" in names or before not in names or after not in names
                    or names.index(before) >= names.index(after)):
                raise RuntimeError(f"Folder contents: {names}")
            return True

        eventually("hidden files removed and ascending natural order restored", lambda:
                   natural_order("part2.md", "Part10.py"))
        activate(named("Name", "column header", items))
        eventually("descending natural order", lambda: natural_order("Part10.py", "part2.md"))
        activate(filter_control)
        menu = named("File type", "menu")
        key("Escape")
        eventually("Escape closes File type", lambda: not any(
            node.name == "File type" and node.getRoleName() == "menu" for node in tree()
        ))
        named("Choose a File — AmpleFile", "frame")
        assert not reply(), "Escape in File type answered the portal request"
        activate(filter_control)
        menu = named("File type", "menu")
        named("Plain Text", "radio menu item", menu)
        activate(named("Text Files", "radio menu item", menu))
        eventually("changed filter hides markdown and Python", lambda: not any(
            node.name in ("part2.md", "Part10.py") for node in walk(items)
        ))
        try:
            stale_action.doAction(0)
        except GLib.Error:
            pass  # The filtered-out AT-SPI object may already be gone.
        assert not named("Open", "button").getState().contains(at.STATE_SENSITIVE)
        assert not reply(), "a filtered-out row unexpectedly answered the request"
        activate(named("Preview Changes", "check box"))
        activate(named("Output Format", "combo box"))
        options = named("Output Format", "menu")
        # A screen reader can move focus without clicking outside the popup.
        path = named("Folder path", "entry")
        assert path.queryComponent().grabFocus()
        eventually("folder path received focus", lambda: focused(path))
        named("Output Format", "menu")
        key("Escape")
        eventually("Escape closes Output Format", lambda: not any(
            node.name == "Output Format" and node.getRoleName() == "menu" for node in tree()
        ))
        named("Choose a File — AmpleFile", "frame")
        assert not reply(), "Escape in Output Format answered the portal request"
        activate(named("Output Format", "combo box"))
        options = named("Output Format", "menu")
        activate(named("Full", "radio menu item", options))
        note = named("Parity note.txt", "table row", items)
        activate(note)
        eventually("chooser file selected", lambda: selected(note))
        named("Cancel", "button")
        activate(named("Open", "button"))
        code, out = eventually("portal response", reply)[0]
        assert code == 0 and out["uris"] == [(folder / "Parity note.txt").as_uri()], (code, out)
        assert dict(out["choices"]) == {"preview": "true", "format": "full"}, out
        assert out["current_filter"][0] == "Text Files", out

        assert backend.wait(timeout=8) == 0

    with chooser_backend(exe, scratch) as backend:
        save = ask_portal({
            "directory": GLib.Variant("b", True),
            "current_folder": GLib.Variant("ay", os.fsencode(folder) + b"\x00"),
            "current_name": GLib.Variant("s", "Parity note.txt"),
        }, "Save a File", "SaveFile")
        focus_window("Save a File")
        save_window = named("Save a File — AmpleFile", "frame")
        filename = named("File name", "entry", save_window)
        eventually("Save name focused", lambda: focused(filename))
        assert value(filename) == "Parity note.txt"
        key("x")
        eventually("typing replaced the preselected Save name", lambda: value(filename) == "x")
        assert filename.queryEditableText().setTextContents("Parity note.txt")
        eventually("Save name restored through AT-SPI", lambda: value(filename) == "Parity note.txt")
        assert filename.queryEditableText().setTextContents("nested/name")
        eventually("invalid filename entered", lambda: value(filename) == "nested/name")
        activate(named("Save", "button", save_window))
        named("Enter a file name without a slash.", "notification", save_window)
        assert not save(), "an invalid filename answered the Save request"
        alternative = named("Part10.py", "table row", save_window)
        pointer(alternative, "b1d")
        eventually("Save double-click only fills the field", lambda: value(filename) == "Part10.py")
        assert not any(n.getRoleName() == "dialog" for n in tree(save_window))
        assert filename.queryEditableText().setTextContents("Parity note.txt")
        eventually("existing filename returned to the field", lambda: value(filename) == "Parity note.txt")
        activate(named("Save", "button", save_window))
        confirmation = named("Replace “Parity note.txt”?", "dialog", save_window)
        cancel = named("Cancel", "button", confirmation)
        eventually("Cancel is the default for replacement", lambda: focused(cancel))
        activate(cancel)
        filename = named("File name", "entry", save_window)
        eventually("Cancel returned focus to the Save name", lambda: focused(filename))
        assert value(filename) == "Parity note.txt"
        assert not save(), "Cancel in Replace answered the Save request"
        activate(named("Save", "button", save_window))
        confirmation = named("Replace “Parity note.txt”?", "dialog", save_window)
        activate(named("Replace", "button", confirmation))
        code, out = eventually("Save response", save)[0]
        assert code == 0 and out["uris"] == [(folder / "Parity note.txt").as_uri()], (code, out)
        assert (folder / "Parity note.txt").read_text().startswith("A queryable fact")

        assert backend.wait(timeout=8) == 0

    with x11_parent() as (parent, map_chooser, verify_parent), chooser_backend(exe, scratch) as backend:
        cancel_save = ask_portal({
            "modal": GLib.Variant("b", False),
            "current_folder": GLib.Variant("ay", os.fsencode(folder) + b"\x00"),
            "current_name": GLib.Variant("s", "Selected name.txt"),
        }, "Cancel a Save", "SaveFile", parent=parent)
        child = map_chooser()
        assert focus_window("Cancel a Save") == child
        verify_parent(child, expect_modal=False)
        filename = named("File name", "entry", named("Cancel a Save — AmpleFile", "frame"))
        eventually("Save name is focused and filled",
                   lambda: focused(filename) and value(filename) == "Selected name.txt")
        key("a", "Control_L")
        key("Escape")
        code, _ = eventually("one Escape cancelled Save with its name selected", cancel_save)[0]
        assert code == 1
        assert backend.wait(timeout=8) == 0

    empty = folder / "Empty batch folder"
    empty.mkdir()
    with chooser_backend(exe, scratch) as backend:
        pick_folder = ask_portal({
            "directory": GLib.Variant("b", True),
            "current_folder": GLib.Variant("ay", os.fsencode(empty) + b"\x00"),
        }, "")
        focus_window("AmpleFile")
        named("AmpleFile", "frame")
        named("No matching items", "status bar")
        activate(named("Select Folder", "button"))
        code, out = eventually("folder chooser response", pick_folder)[0]
        assert code == 0 and out["uris"] == [empty.as_uri()], (code, out)
        assert backend.wait(timeout=8) == 0

    with chooser_backend(exe, scratch) as backend:
        save_batch = ask_portal({
            "current_folder": GLib.Variant("ay", os.fsencode(empty) + b"\x00"),
            "files": GLib.Variant("aay", [b"a.txt\x00", b"b.txt\x00"]),
        }, "Save multiple files", "SaveFiles")
        focus_window("Save multiple files")
        named("a.txt, b.txt", "label")
        activate(named("Save", "button"))
        code, out = eventually("SaveFiles response", save_batch)[0]
        assert code == 0 and out["uris"] == [(empty / name).as_uri() for name in ("a.txt", "b.txt")]
        assert not any(empty.iterdir())
        assert backend.wait(timeout=8) == 0

    chooser_activation(exe, folder, scratch)
    print("Portal chooser first-map identity, both X11 modal settings, sidebar, filters, choices, Save Escape, Replace confirmation, and D-Bus reactivation passed")


def chooser_keys(exe, folder, scratch):
    report = folder / "Report.pdf"
    report.write_text("A file selected by its path.\n")
    (folder / ".hidden").write_text("Hidden fixture for the shortcut.\n")
    with chooser_backend(exe, scratch) as backend:
        reply = ask_portal({
            "multiple": GLib.Variant("b", True),
            "current_folder": GLib.Variant("ay", os.fsencode(folder) + b"\x00"),
        })
        focus_window("Choose a File")
        items = named("Folder contents", "table")
        row = named("Report.pdf", "table row", items)
        assert items.queryComponent().grabFocus()
        eventually("chooser listing focused", lambda: focused(items))
        path = named("Folder path", "entry")
        key("l", "Control_L")
        eventually("Control+L focused the path field", lambda: focused(path))
        key("End")
        wait_for_caret("Chooser path", path, named("Choose a File — AmpleFile", "frame"))
        pointer(row, "b1c")
        eventually("the painted file row responds after an idle caret blink",
                   lambda: selected(row) and focused(row))
        key("h", "Control_L")
        named(".hidden", "table row", items)
        key("h", "Control_L")
        eventually("Control+H hid the dotfile again", lambda: not any(n.name == ".hidden" for n in walk(items)))
        row = named("Report.pdf", "table row", items)
        at.Registry.generateKeyboardEvent(0xFF57, None, at.KEY_SYM)
        eventually("End selected and announced the final row", lambda: selected(row) and focused(row))
        key("Home")
        first = named("Conflict destination", "table row", items)
        eventually("Home selected and announced the first row", lambda: selected(first) and focused(first))
        key("r")
        key("e")
        eventually("typing re selected Report.pdf", lambda: selected(row))
        key("space")
        eventually("Space toggled selection and retained the active row", lambda: not selected(row) and focused(row))
        key("a", "Control_L")
        eventually("Control+A selected the file", lambda: selected(row))
        first = named("Conflict destination", "table row", items)
        assert not selected(first)
        activate(first)
        eventually("range anchor selected", lambda: selected(first))
        pointer(row, "b1c", "Shift_L")
        eventually("Shift-click selected every row in the range", lambda: all(
            selected(item) for item in tree(items) if item.getRoleName() == "table row" and item.name != "Column Headers"
        ))
        path = named("Folder path", "entry")
        key("l", "Control_L")
        eventually("Control+L focused the path field", lambda: focused(path))
        assert path.queryEditableText().setTextContents(f"~/{folder.name}/Report.pdf")
        eventually("path entered", lambda: value(path).endswith("/Report.pdf"))
        key("Return")
        eventually("file path resolved to its containing folder", lambda: value(path) == str(folder))
        eventually("resolved file selected", lambda: selected(named("Report.pdf", "table row", items)))
        activate(named("Open", "button"))
        code, out = eventually("file path choice returned to the portal", reply)[0]
        assert code == 0 and out["uris"] == [report.as_uri()], (code, out)
        assert backend.wait(timeout=8) == 0

    with chooser_backend(exe, scratch) as backend:
        choose_directory = ask_portal({
            "directory": GLib.Variant("b", True),
            "current_folder": GLib.Variant("ay", os.fsencode(folder) + b"\x00"),
        })
        focus_window("Choose a File")
        items = named("Folder contents", "table")
        dest = named("Conflict destination", "table row", items)
        activate(dest)
        eventually("folder is highlighted", lambda: selected(dest))
        key("Return")
        location = named("Folder path", "entry")
        eventually("Return entered the highlighted folder",
                   lambda: value(location) == str(folder / "Conflict destination"))
        key("Return", "Control_L")
        code, out = eventually("Control+Return selected the current folder", choose_directory)[0]
        assert code == 0 and out["uris"] == [(folder / "Conflict destination").as_uri()]
        assert backend.wait(timeout=8) == 0

    many = folder / "Scrollable items"
    many.mkdir()
    for index in range(80):
        (many / f"Item {index:02d}.txt").touch()
    with chooser_backend(exe, scratch) as backend:
        reply = ask_portal({
            "current_folder": GLib.Variant("ay", os.fsencode(many) + b"\x00"),
        })
        focus_window("Choose a File")
        items = named("Folder contents", "table")
        assert items.queryComponent().grabFocus()
        eventually("virtualized grid received focus", lambda: focused(items))
        key("End")
        last = named("Item 79.txt", "table row", items)
        eventually("End exposed the bottom row as the active descendant",
                   lambda: selected(last) and focused(last))
        key("Home")
        first = named("Item 00.txt", "table row", items)
        eventually("Home exposed the top row as the active descendant",
                   lambda: selected(first) and focused(first))
        activate(named("Open", "button"))
        code, result = eventually("selected first virtual row through the portal", reply)[0]
        assert code == 0 and result["uris"] == [(many / "Item 00.txt").as_uri()]
        assert backend.wait(timeout=8) == 0

    print("Chooser list, filter, path, folder shortcuts and virtualized scrolling passed")


def request_work(exe, scratch):
    script = ROOT / "benchmarks/native/product-parity/request-work/journey.py"
    journey = runpy.run_path(str(script))
    controls = {"Work Across Another Worker", "Use the latest figures", "Continue with Saved Results"}
    activated = set()

    def activate_work_control(label):
        if label not in controls:
            return False
        work = named("Work Progress", "panel")
        if label == "Work Across Another Worker":
            named("Review the figures, In Progress", "label", work)
            chats = named("Chats", "panel", named("Sidebar", "landmark"))
            current = named("Brief Review — Workshop · Working", "button", chats)
            eventually("the running Chat is marked current", lambda: selected(current))
            # The shared sidebar row publishes its trailing action beside the Chat button.
            named("Actions for Brief Review in Workshop", "button", chats)
        elif label == "Continue with Saved Results":
            named("figures.txt", "button", work)
        activate(named(label, "button", work))
        activated.add(label)
        return True

    def select_work_chat(folder, title):
        label = f"{title} — {folder}"

        def scoped_chat():
            matches = [
                node for node in tree()
                if node.getRoleName() == "button"
                and (node.name == label or node.name.startswith(f"{label} · "))
            ]
            return matches[0] if len(matches) == 1 else None

        chat = eventually(f"sidebar Chat {label!r}", scoped_chat)
        activate(chat)

        def current_chat():
            current = scoped_chat()
            return current is not None and has_state(current, at.STATE_SELECTED)

        eventually(f"selected {label!r}", current_chat)

    original_args = sys.argv
    try:
        sys.argv = [str(script), str(scratch / "request-work"), "--build", str(Path(exe).parent)]
        journey["main"](activate_work_control, select_work_chat)
    finally:
        sys.argv = original_args
    assert activated == controls, activated
    print("Running Chat row, Work checklist, delegated question and saved continuation passed through AT-SPI")


def wait_for_caret(phase, entry, frame):
    try:
        rectangle = entry.queryComponent().getExtents(at.DESKTOP_COORDS)
    except NotImplementedError:
        rectangle = frame.queryComponent().getExtents(at.DESKTOP_COORDS)
    x, y, width, height = rectangle
    assert width > 0 and height > 0
    capture = ["import", "-window", "root", "-crop", f"{width}x{height}+{x}+{y}", "rgb:-"]
    time.sleep(0.6)
    image = subprocess.check_output(capture)
    deadline = time.monotonic() + 4
    while time.monotonic() < deadline:
        time.sleep(0.15)
        if image != subprocess.check_output(capture):
            return
    raise AssertionError(f"{phase} caret did not change the input's pixels")


def caret_idle(exe, folder, scratch, chooser_only=False):
    sampler = os.environ["AMPLEFILE_WINDOW_CPU_SAMPLER"]

    def sample(phase, child, entry, frame, tag):
        eventually(f"{phase} input focused", lambda: focused(entry))
        wait_for_caret(phase, entry, frame)
        observation = json.loads(subprocess.check_output(
            [sampler, "--sample-cpu", str(child.pid), tag, "8"],
            env={key: value for key, value in os.environ.items() if key != "AMPLEFILE_WINDOW_TRIAL"},
        ))
        print(json.dumps({"scenario": phase, "desktop": exe, **observation}), flush=True)

    if not chooser_only:
        tag = f"caret-window-{os.getpid()}"
        os.environ["AMPLEFILE_WINDOW_TRIAL"] = tag
        with process(exe, str(folder), stderr=(scratch / "desktop.log").open("w")) as app:
            try:
                focus_window("AmpleFile", (1100, 740))
                key("f", "Control_L")
                search = named(f"Search {folder.name}", "entry")
                sample("File window Search", app, search, named(folder.name, "frame"), tag)
            finally:
                subprocess.run([exe, "--quit"], timeout=8, check=False)

    tag = f"caret-picker-{os.getpid()}"
    os.environ["AMPLEFILE_WINDOW_TRIAL"] = tag
    with chooser_backend(exe, scratch) as backend:
        reply = ask_portal({
            "current_folder": GLib.Variant("ay", os.fsencode(folder) + b"\x00"),
            "current_name": GLib.Variant("s", "Save this file.txt"),
        }, "Save a File", "SaveFile")
        focus_window("Save a File")
        filename = named("File name", "entry")
        key("End")
        sample("Chooser Save name", backend, filename, named("Save a File — AmpleFile", "frame"), tag)
        activate(named("Cancel", "button"))
        assert eventually("chooser cancelled", reply)[0][0] == 1
        assert backend.wait(timeout=8) == 0


@contextmanager
def private_accessibility(session=None):
    if session is None:
        session = Gio.bus_get_sync(Gio.BusType.SESSION)
    with process("dbus-daemon", "--session", "--nofork", "--print-address=1",
                 stdout=subprocess.PIPE, text=True) as bus:
        address = bus.stdout.readline().strip()
        assert address
        previous = os.environ.get("AT_SPI_BUS_ADDRESS")
        os.environ["AT_SPI_BUS_ADDRESS"] = address
        try:
            with process("/usr/libexec/at-spi2-registryd"), process(
                "/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1",
            ):
                registry = Gio.DBusConnection.new_for_address_sync(
                    address,
                    Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
                    None, None,
                )
                try:
                    eventually("AT-SPI registry owns its private bus name", lambda: registry.call_sync(
                        "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                        "NameHasOwner", GLib.Variant("(s)", ("org.a11y.atspi.Registry",)), None,
                        Gio.DBusCallFlags.NONE, 1000, None,
                    ).unpack()[0])
                finally:
                    registry.close_sync(None)
                eventually("accessibility enabled on the session bus", lambda: session.call_sync(
                    "org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties",
                    "Get", GLib.Variant("(ss)", ("org.a11y.Status", "IsEnabled")),
                    None, Gio.DBusCallFlags.NO_AUTO_START, 1000, None,
                ).unpack()[0])
                at.Registry.getDesktop(0)
                yield
        finally:
            if previous is None:
                os.environ.pop("AT_SPI_BUS_ADDRESS", None)
            else:
                os.environ["AT_SPI_BUS_ADDRESS"] = previous


def isolated(mode, exe):
    assert os.environ.get("DISPLAY") and os.environ.get("DBUS_SESSION_BUS_ADDRESS"), \
        "Run in a dedicated Xvfb and D-Bus session"
    target = ROOT / "target"
    target.mkdir(exist_ok=True)
    # The window walk needs the large copy to outlast the progress threshold.
    scratch_root = target if mode == "window" else os.environ.get("AMPLEFILE_ATSPI_SCRATCH", target)
    with tempfile.TemporaryDirectory(prefix="a11y-", dir=scratch_root) as tmp:
        scratch = Path(tmp)
        for key, leaf in (
            ("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
            ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime"),
            ("XDG_STATE_HOME", "xdg-state"),
            ("AMPLEFILE_DESKTOP_STATE_DIR", "state"), ("AMPLEFILE_STATE_DIR", "state"),
        ):
            path = scratch / leaf
            path.mkdir(mode=0o700, exist_ok=True)
            os.environ[key] = str(path)
        os.environ["GSETTINGS_BACKEND"] = "memory"
        os.environ.setdefault("VK_DRIVER_FILES", "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json")
        os.environ["XDG_SESSION_TYPE"] = "x11"
        os.environ["XDG_CURRENT_DESKTOP"] = "KDE"
        os.environ["NO_AT_BRIDGE"] = "0"
        os.environ["TZ"] = "UTC"
        os.environ.pop("WAYLAND_DISPLAY", None)
        # The scratch location can have a short symlink for socket paths. The
        # chooser and file listing expose canonical folders in the interface.
        home = (scratch / "home").resolve()
        folder = home / "Accessibility Folder"
        seed(folder, scratch / "state")
        with private_accessibility(portal_frontend()):
            try:
                if mode == "window":
                    file_window(exe, folder, scratch)
                elif mode == "chats-filter":
                    chats_filter(exe, folder, scratch)
                elif mode == "settings-controls":
                    settings_controls(exe, folder, scratch)
                elif mode == "tour-failures":
                    tour_failures(exe, folder, scratch)
                elif mode == "app-updates":
                    app_updates(exe, folder, scratch)
                elif mode == "nested-folders":
                    nested_folders(exe, folder, scratch)
                elif mode == "folder-activity":
                    folder_activity(exe, folder, scratch)
                elif mode == "chat-status-order":
                    chat_status_order(exe, folder, scratch)
                elif mode == "search-worker":
                    search_worker(exe, folder, scratch)
                elif mode == "notice-cards":
                    notice_cards(exe, folder, scratch)
                elif mode == "ordinary-notice":
                    ordinary_notice(exe, folder, scratch)
                elif mode == "notice-timeout":
                    notice_timeout(exe, folder, scratch)
                elif mode == "trash-show":
                    trash_show(exe, folder, scratch)
                elif mode == "trash-coverage":
                    trash_coverage(exe, folder, scratch)
                elif mode == "drive-menu":
                    drive_menu(exe, folder, scratch)
                elif mode == "folder-tabs":
                    folder_tabs(exe, folder, scratch)
                elif mode == "tab-limit":
                    folder_tabs(exe, folder, scratch, at_limit=True)
                elif mode == "listing-details":
                    listing_details(exe, folder, scratch)
                elif mode == "new-window-position":
                    new_window_position(exe, folder, scratch)
                elif mode == "drives":
                    drives(exe, folder, scratch)
                elif mode == "chooser":
                    chooser(exe, folder, scratch)
                elif mode == "dialogs":
                    dialogs(exe, folder, scratch)
                elif mode == "domain-controls":
                    domain_controls(exe, folder, scratch)
                elif mode == "chooser-keys":
                    chooser_keys(exe, folder, scratch)
                elif mode == "request-work":
                    request_work(exe, scratch)
                elif mode in ("caret-idle", "caret-idle-chooser"):
                    caret_idle(exe, folder, scratch, chooser_only=mode == "caret-idle-chooser")
                else:
                    raise ValueError(mode)
            except Exception:
                for log in ("desktop.log", "engine.log", "picker.log", "request-work/desktop.log", "request-work/latest.txt"):
                    file = scratch / log
                    if file.exists():
                        print(file.read_text(), file=sys.stderr)
                raise


if __name__ == "__main__":
    try:
        isolated(sys.argv[1], str(Path(sys.argv[2]).resolve()))
    except InitialTreeUnavailable as error:
        print(error, file=sys.stderr)
        sys.exit(75)
