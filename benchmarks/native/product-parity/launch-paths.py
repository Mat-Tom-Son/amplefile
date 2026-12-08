#!/usr/bin/env python3
"""Drive an initial file launch and a forwarded file launch on private X11."""
import ctypes as c
from contextlib import contextmanager, nullcontext
from datetime import datetime, timedelta, timezone
import json
import os
import shutil
from pathlib import Path
import signal
import subprocess
import sys
import threading
import time


class WindowAttributes(c.Structure):
    _fields_ = (
        [(name, c.c_int) for name in ("x", "y", "width", "height", "border_width", "depth")]
        + [("visual", c.c_void_p), ("root", c.c_ulong)]
        + [(name, c.c_int) for name in ("window_class", "bit_gravity", "win_gravity", "backing_store")]
        + [("backing_planes", c.c_ulong), ("backing_pixel", c.c_ulong), ("save_under", c.c_int)]
        + [("colormap", c.c_ulong), ("map_installed", c.c_int), ("map_state", c.c_int)]
        + [(name, c.c_long) for name in ("all_event_masks", "your_event_mask", "do_not_propagate_mask")]
        + [("override_redirect", c.c_int), ("screen", c.c_void_p)]
    )


class Display:
    def __init__(self):
        self.x = c.CDLL("libX11.so.6")
        for name, arguments, result in [
            ("XOpenDisplay", [c.c_char_p], c.c_void_p),
            ("XDefaultRootWindow", [c.c_void_p], c.c_ulong),
            ("XQueryTree", [c.c_void_p, c.c_ulong, c.c_void_p, c.c_void_p, c.c_void_p, c.c_void_p], c.c_int),
            ("XGetWindowAttributes", [c.c_void_p, c.c_ulong, c.c_void_p], c.c_int),
            ("XFetchName", [c.c_void_p, c.c_ulong, c.c_void_p], c.c_int),
            ("XFree", [c.c_void_p], c.c_int),
            ("XRaiseWindow", [c.c_void_p, c.c_ulong], c.c_int),
            ("XMoveResizeWindow", [c.c_void_p, c.c_ulong, c.c_int, c.c_int, c.c_uint, c.c_uint], c.c_int),
            ("XSync", [c.c_void_p, c.c_int], c.c_int),
            ("XSetInputFocus", [c.c_void_p, c.c_ulong, c.c_int, c.c_ulong], c.c_int),
            ("XStringToKeysym", [c.c_char_p], c.c_ulong),
            ("XKeysymToKeycode", [c.c_void_p, c.c_ulong], c.c_ubyte),
            ("XCloseDisplay", [c.c_void_p], c.c_int),
        ]:
            fn = getattr(self.x, name)
            fn.argtypes, fn.restype = arguments, result
        self.connection = self.x.XOpenDisplay(None)
        if not self.connection:
            raise RuntimeError("Start a private Xvfb display.")
        self.root = self.x.XDefaultRootWindow(self.connection)

    def windows(self):
        root, parent, length = c.c_ulong(), c.c_ulong(), c.c_uint()
        children = c.POINTER(c.c_ulong)()
        self.x.XQueryTree(self.connection, self.root, c.byref(root), c.byref(parent), c.byref(children), c.byref(length))
        try:
            for window in children[:length.value]:
                attrs = WindowAttributes()
                if not self.x.XGetWindowAttributes(self.connection, window, c.byref(attrs)):
                    continue
                if attrs.map_state != 2 or attrs.width < 700 or attrs.height < 400:
                    continue
                name = c.c_char_p()
                if self.x.XFetchName(self.connection, window, c.byref(name)) and name.value:
                    try:
                        yield window, name.value.decode(errors="replace")
                    finally:
                        self.x.XFree(name)
                else:
                    yield window, ""
        finally:
            if children:
                self.x.XFree(children)
    def find(self, title):
        return next((window for window, name in self.windows() if title is None or title in name), None)

    def close_window(self, window):
        xtest = c.CDLL("libXtst.so.6")
        xtest.XTestFakeKeyEvent.argtypes = [c.c_void_p, c.c_uint, c.c_int, c.c_ulong]
        self.x.XSetInputFocus(self.connection, window, 1, 0)
        ctrl = self.x.XKeysymToKeycode(self.connection, self.x.XStringToKeysym(b"Control_L"))
        w = self.x.XKeysymToKeycode(self.connection, self.x.XStringToKeysym(b"w"))
        for key, pressed in [(ctrl, 1), (w, 1), (w, 0), (ctrl, 0)]:
            xtest.XTestFakeKeyEvent(self.connection, key, pressed, 0)
        self.x.XSync(self.connection, 0)

    def capture(self, window, output):
        self.x.XMoveResizeWindow(self.connection, window, 0, 0, 1120, 760)
        self.x.XRaiseWindow(self.connection, window)
        self.x.XSetInputFocus(self.connection, window, 1, 0)
        self.x.XSync(self.connection, 0)
        time.sleep(0.6)
        def painted():
            subprocess.run(["import", "-window", "root", "-crop", "1120x760+0+0", str(output)],
                           check=True, timeout=10)
            colours = subprocess.check_output(["identify", "-format", "%k", str(output)], timeout=10)
            return int(colours) > 300

        wait_for(painted, "the resized window to paint")


def wait_for(predicate, label, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if result := predicate():
            return result
        time.sleep(0.05)
    raise AssertionError(f"Timed out waiting for {label}")


def state_selection(state, expected):
    for path in (state / "native-window").glob("tabs*.json"):
        tabs = json.loads(path.read_text())
        view = tabs["tabs"][tabs["active"]]["view"]
        if view["selected"] == [list(os.fsencode(expected))]:
            return True
    return False



def run_after_close(cli, display, window, desktop, work, source, destination):
    def call(*args):
        result = subprocess.run([cli, *args, "--json"], cwd=work, capture_output=True, timeout=8)
        assert result.returncode == 0, result.stderr.decode()
        return json.loads(result.stdout)["data"]

    probe_turn = call("agent", "send", "--harness", "pi", "--model", "test/model",
                      "--message", "Can the Engine find the shell tool?")
    completed = call("agent", "wait", "--task", probe_turn["taskId"], "--timeout", "10")
    assert completed["message"]["content"] == "Fixture completed."
    print("The Engine reached a harness available only through shell startup.")

    owner = call("connected-folders", "register", "--path", source)["connectedFolder"]["id"]
    target = call("connected-folders", "register", "--path", destination)["connectedFolder"]["id"]
    inbox = destination / "Inbox"
    inbox.mkdir()
    at = datetime.now(timezone.utc) + timedelta(seconds=8)
    proposal = work / "scheduled.json"
    proposal.write_text(json.dumps({
        "kind": "amplefile.automation", "version": 6, "id": "automation-close-test",
        "createdAt": datetime.now(timezone.utc).isoformat(), "createdBy": "human",
        "title": "Copy after last window closes",
        "trigger": {"kind": "at", "at": at.isoformat(), "ifMissed": "run"},
        "steps": [{"id": "copy", "kind": "files", "fromConnectedFolder": owner,
                   "from": {"kind": "paths", "paths": ["first unselected.txt"]},
                   "toConnectedFolder": target, "to": "Inbox"}],
    }))
    call("automations", "enable", "--proposal", proposal)
    display.close_window(window)
    assert desktop.wait(timeout=6) == 0
    assert datetime.now(timezone.utc) < at, "The desktop closed after the scheduled slot"
    copy = inbox / "first unselected.txt"
    wait_for(copy.is_file, "scheduled copy after the last window had closed", seconds=25)
    assert copy.read_bytes() == (source / "first unselected.txt").read_bytes()
    def committed():
        receipt = call("automations", "receipts", "--automation", "automation-close-test")
        return any(row.get("scope") == "run" and row.get("outcome") == "succeeded"
                   for row in receipt["receipts"])

    wait_for(committed, "the scheduled run receipt")
    print("The Automation copied the file and recorded its outcome after the final window closed.")



@contextmanager
def private_session_manager(state):
    from gi.repository import Gio, GLib

    service = "org.gnome.SessionManager"
    manager_path = "/org/gnome/SessionManager"
    client_path = f"{manager_path}/Client1"
    client_interface = f"{service}.ClientPrivate"
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    result = bus.call_sync(
        "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        "RequestName", GLib.Variant("(su)", (service, 4)), None,
        Gio.DBusCallFlags.NONE, 2000, None,
    ).unpack()[0]
    assert result == 1, result

    client = []
    replies = []
    unregistered = []
    manager_definition = Gio.DBusNodeInfo.new_for_xml(f"""
        <node><interface name="{service}"><method name="RegisterClient">
          <arg type="s" direction="in"/><arg type="s" direction="in"/>
          <arg type="o" direction="out"/>
        </method><method name="UnregisterClient">
          <arg type="o" direction="in"/>
        </method></interface></node>
    """)
    client_definition = Gio.DBusNodeInfo.new_for_xml(f"""
        <node><interface name="{client_interface}"><method name="EndSessionResponse">
          <arg type="b" direction="in"/><arg type="s" direction="in"/>
        </method></interface></node>
    """)

    def registration(_bus, sender, _path, _interface, method, parameters, invocation):
        if method == "RegisterClient":
            client.append((sender, parameters.unpack()[0]))
            invocation.return_value(GLib.Variant("(o)", (client_path,)))
        else:
            unregistered.append((sender, parameters.unpack()[0]))
            invocation.return_value(GLib.Variant("()", ()))

    def respond(_bus, _sender, _path, _interface, _method, parameters, invocation):
        replies.append((parameters.unpack(), (state / "native-host/cli-session").exists()))
        invocation.return_value(GLib.Variant("()", ()))

    registrations = [
        bus.register_object(manager_path, manager_definition.interfaces[0], registration, None, None),
        bus.register_object(client_path, client_definition.interfaces[0], respond, None, None),
    ]
    loop = GLib.MainLoop()
    dispatch = threading.Thread(target=loop.run)
    dispatch.start()

    def registered_client():
        wait_for(lambda: client, "the desktop to register for logout")
        sender, desktop = client.pop(0)
        assert desktop == "com.amplefile.desktop.rust-development.desktop", desktop
        return sender

    def normal_quit(app, start):
        sender = registered_client()
        assert start("--quit").wait(timeout=10) == 0
        assert app.wait(timeout=10) == 0
        assert (sender, client_path) in unregistered, unregistered
        print("Normal Quit called UnregisterClient on the GNOME Session Manager.")

    def logout(app):
        sender = registered_client()
        bus.emit_signal(sender, client_path, client_interface, "QueryEndSession", GLib.Variant("(u)", (0,)))
        assert wait_for(lambda: replies, "logout query acknowledgment")[0] == ((True, ""), True)
        bus.emit_signal(sender, client_path, client_interface, "CancelEndSession", None)
        assert app.poll() is None
        bus.emit_signal(sender, client_path, client_interface, "QueryEndSession", GLib.Variant("(u)", (0,)))
        wait_for(lambda: len(replies) == 2, "second logout query acknowledgment")
        bus.emit_signal(sender, client_path, client_interface, "EndSession", GLib.Variant("(u)", (0,)))
        wait_for(lambda: len(replies) == 3, "logout completion acknowledgment")
        assert replies[-1] == ((True, ""), False), replies

    try:
        yield logout, normal_quit
    finally:
        loop.quit()
        dispatch.join(timeout=5)
        for registration in registrations:
            bus.unregister_object(registration)


def run_signal_shutdown(cli, app, state, work, fixture, selected, logout=None):
    def call(*args):
        result = subprocess.run([cli, *args, "--json"], cwd=work, capture_output=True, timeout=20)
        assert result.returncode == 0, result.stderr.decode()
        return json.loads(result.stdout)["data"]

    def inhibitors():
        result = subprocess.run(["systemd-inhibit", "--list", "--no-pager", "--no-legend"],
                                capture_output=True, text=True, timeout=4, check=True)
        return {line for line in result.stdout.splitlines()
                if "AmpleFile Rust Development" in line and "AmpleFile is working on a task" in line}

    prior = inhibitors() if os.environ.get("AMPLEFILE_TEST_LOGIND_INHIBITOR") == "1" else None
    owner = call("connected-folders", "list")["connectedFolders"]
    owner = next(row["id"] for row in owner if Path(row["connectedFolderRoot"]) == fixture)
    (work / "child.started").unlink(missing_ok=True)
    (work / "child.release").unlink(missing_ok=True)
    sent = call("chat", "send", "--connected-folder", owner, "--harness", "pi",
                "--model", "test/model", "--new", "--message", "Hold child.")
    wait_for((work / "child.started").exists, "an admitted Worker turn")
    if prior is not None:
        sleep_block = wait_for(lambda: inhibitors() - prior, "the Worker's logind inhibitor")
        assert len(sleep_block) == 1 and "sleep" in next(iter(sleep_block)).split(), sleep_block
        print("The running Worker holds a logind sleep block.")

    if logout is None:
        app.send_signal(signal.SIGTERM)
        trigger = "SIGTERM"
    else:
        logout(app)
        trigger = "GNOME logout"
    assert app.wait(timeout=20) == 0, f"{trigger} did not take the normal Quit path"
    wait_for(lambda: not (state / "native-host/cli-session").exists(), "the Engine quitting")
    if prior is not None:
        wait_for(lambda: inhibitors() == prior, "logind releasing the preview inhibitor")
        print("The logind inhibitor cleared as the Worker settled on Quit.")

    assert state_selection(state, selected), f"{trigger} did not save the selected file"
    turn_file = state / "native-engine-v1" / "turns" / (sent["taskId"] + ".json")
    turn = json.loads(turn_file.read_text())
    assert turn["status"] == "stopped", turn["status"]
    print(f"{trigger} saved the selected file, stopped the active Worker and retired the Engine.")


def main():
    binary, work, variant, *options = sys.argv[1:]
    assert options in ([], ["--logout"]), options
    work = Path(work).resolve()
    for key in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_RUNTIME_DIR"):
        assert Path(os.environ[key]).resolve().is_relative_to(work), key
    assert "unix:path=/run/user/" not in os.environ["DBUS_SESSION_BUS_ADDRESS"]
    binary = Path(binary).resolve()
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"]).resolve()
    assert state.is_relative_to(work)
    os.environ["AMPLEFILE_CLI_STATE_DIR"] = str(state)
    fixture = work / "Reveal Fixture"
    fixture.mkdir()
    first = fixture / "first: report.txt"
    first.write_text("first file\n")
    other = work / "Forward Fixture"
    other.mkdir()
    second = other / "-second report.txt"
    second.write_text("second file\n")
    first_extra = fixture / "first unselected.txt"
    second_extra = other / "second unselected.txt"
    first_extra.write_text("same first folder\n")
    second_extra.write_text("same second folder\n")
    (fixture / ".pi").mkdir()
    extra = work / "Extra Fixture"
    extra.mkdir()
    if variant == "native":
        (state / "native-window").mkdir(parents=True)
        (state / "native-window/tour-done.json").write_text("true")
        tools = work / "shell-tools"
        tools.mkdir()
        peer = Path(__file__).resolve().parents[3] / "crates/amplefile-cli/tests/fixtures/pi"
        shutil.copyfile(peer, tools / "pi")
        (tools / "pi").chmod(0o700)
        shell = work / "fixture-shell"
        shell.write_text(
            '#!/bin/sh\n[ "$1" = -ilc ] || exit 2\nexport PATH="$AMPLEFILE_TEST_PI_GATES/shell-tools:$PATH"\nexec /bin/sh -c "$2"\n'
        )
        shell.chmod(0o700)
        os.environ.update({
            "SHELL": str(shell), "PATH": "/usr/bin:/bin", "AMPLEFILE_TEST_PI_GATES": str(work),
            "AMPLEFILE_DISABLE_LOGIN_SHELL_ENV": "0",
        })
        os.environ.pop("TERM", None)

    else:
        service = Path(os.environ["XDG_DATA_HOME"]) / "dbus-1/services/org.freedesktop.FileManager1.service"
        service.parent.mkdir(parents=True)
        service.write_text(
            f"# Written by AmpleFile\n[D-BUS Service]\n"
            f"Name=org.freedesktop.FileManager1\nExec={binary}\n"
        )

    display = Display()
    children = []
    with (work / "launch.log").open("wb") as log:
        def start(*args, cwd=work):
            process = subprocess.Popen([binary, *args], cwd=cwd, stdin=subprocess.DEVNULL,
                                       stdout=log, stderr=log, start_new_session=True)
            children.append(process)
            return process

        try:
            if variant == "released":
                initial = start("--ozone-platform=x11", first)
            else:
                initial = start(first.name, first_extra.name, cwd=fixture)
            window = wait_for(lambda: display.find(None if variant == "released" else "Reveal Fixture"), "the file's containing folder")
            if variant == "native":
                wait_for(lambda: state_selection(state, first), "the initial file selection")
            display.capture(window, work / "initial.png")
            if variant == "released":
                def owns_service():
                    result = subprocess.run([
                        "gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
                        "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.NameHasOwner",
                        "org.freedesktop.FileManager1",
                    ], capture_output=True, check=True, timeout=4)
                    return b"true" in result.stdout

                def reveal(*paths):
                    uris = repr([path.as_uri() for path in paths])
                    subprocess.run([
                        "gdbus", "call", "--session", "--dest", "org.freedesktop.FileManager1",
                        "--object-path", "/org/freedesktop/FileManager1", "--method",
                        "org.freedesktop.FileManager1.ShowItems", uris, "",
                    ], check=True, timeout=6, stdout=log)

                wait_for(owns_service, "the released private FileManager1 service")
                reveal(first, first_extra)
                time.sleep(0.7)
                assert len(list(display.windows())) == 1, "Release did not group the first folder"
                reveal(first, first_extra, second, second_extra)
                wait_for(lambda: len(list(display.windows())) > 1, "the second release window")
                time.sleep(0.7)
                windows = list(display.windows())
                assert len(windows) == 2, "Release did not group the second folder"
                extra_window = next(item for item, _ in windows if item != window)
                display.capture(extra_window, work / "second.png")
                print("Release FileManager1 grouped one and two folders.")
                return
            assert start("--quit").wait(timeout=10) == 0
            assert initial.wait(timeout=10) == 0
            assert state_selection(state, first), "Initial file was not selected"
            saved = json.loads((state / "native-window/windows.json").read_text())
            assert len(saved["windows"]) == 1, "Same-folder files opened extra windows at launch"
            socket_dir = state / "native-window/instance"
            assert socket_dir.stat().st_mode & 0o777 == 0o700

            initial = start(fixture)
            window = wait_for(lambda: display.find("Reveal Fixture"), "the original window")
            forwarded = start("--unrelated-option", "missing", fixture / ".pi", second.as_uri(), second_extra, "--", first, first_extra, first)
            assert forwarded.wait(timeout=10) == 0
            assert wait_for(lambda: display.find("Forward Fixture"), "the forwarded file") == window
            assert wait_for(lambda: display.find("Reveal Fixture"), "the additional window") != window
            wait_for(lambda: state_selection(state, second), "the forwarded file selection")
            wait_for(lambda: state_selection(state, first), "the other folder's first file selection")
            display.capture(window, work / "second.png")
            assert start("--quit").wait(timeout=10) == 0
            assert initial.wait(timeout=10) == 0
            assert state_selection(state, second), "Forwarded file was not selected"
            saved = json.loads((state / "native-window/windows.json").read_text())
            assert len(saved["windows"]) == 2, "Ignored or duplicate input opened extra windows"
            print("Initial selection, forwarding, URI decoding, ignored paths, deduplication and Quit passed.")
            # Use a fresh window set with exactly one file window for the close.
            for saved in (state / "native-window").glob("windows.json"):
                saved.unlink()
            app = start(fixture)
            window = wait_for(lambda: display.find("Reveal Fixture"), "the Automation test window")
            token = state / "native-host/cli-session"
            wait_for(token.exists, "the interactive Engine")
            session = token.read_bytes()
            run_after_close(binary.with_name("amplefile"), display, window, app, work, fixture, extra)
            reopened = start(fixture)
            wait_for(lambda: display.find("Reveal Fixture"), "the reopened file window")
            assert token.read_bytes() == session, "Reopening replaced the retained Engine session"
            assert start("--quit").wait(timeout=10) == 0
            assert reopened.wait(timeout=10) == 0
            wait_for(lambda: not (state / "native-host/cli-session").exists(), "the Engine quitting")

            logout_fixture = private_session_manager(state) if options else nullcontext((None, None))
            with logout_fixture as (logout, normal_quit):
                if normal_quit is not None:
                    app = start(first)
                    wait_for(lambda: display.find("Reveal Fixture"), "the normal Quit test window")
                    normal_quit(app, start)
                app = start(first)
                wait_for(lambda: display.find("Reveal Fixture"), "the shutdown test window")
                wait_for(lambda: state_selection(state, first), "selection before shutdown")
                wait_for(token.exists, "the new CLI session before shutdown")
                run_signal_shutdown(binary.with_name("amplefile"), app, state, work, fixture, first, logout)

        finally:
            for child in reversed(children):
                if child.poll() is None:
                    os.killpg(child.pid, signal.SIGTERM)
                    try:
                        child.wait(timeout=4)
                    except subprocess.TimeoutExpired:
                        os.killpg(child.pid, signal.SIGKILL)
                        child.wait()
            if variant == "native" and (state / "native-host/cli-session").exists():
                subprocess.run([binary, "--quit"], cwd=work, check=False, timeout=10,
                               stdout=log, stderr=log)
            display.x.XCloseDisplay(display.connection)


if __name__ == "__main__":
    main()
