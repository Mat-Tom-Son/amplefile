"""Exercise the actual desktop portal and AmpleFile web view on a private bus and X display."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
if "--private" not in sys.argv:
    with tempfile.TemporaryDirectory(prefix="amplefile-picker-test-") as temp:
        base = Path(temp)
        env = dict(os.environ, HOME=temp, XDG_CONFIG_HOME=temp + "/config", XDG_DATA_HOME=temp + "/data",
                   XDG_RUNTIME_DIR=temp + "/run", XDG_CACHE_HOME=temp + "/cache", XDG_CURRENT_DESKTOP="AmpleFileTest",
                   XDG_DESKTOP_PORTAL_DIR=temp + "/portals", GDK_BACKEND="x11", GTK_A11Y="none",
                   WEBKIT_DISABLE_DMABUF_RENDERER="1", LIBGL_ALWAYS_SOFTWARE="1")
        env.pop("WAYLAND_DISPLAY", None)
        (base / "run").mkdir(mode=0o700)
        (base / "portals").mkdir()
        shutil.copy(ROOT / "desktop/linux/file-picker/amplefile.portal", base / "portals")
        config = base / "config/xdg-desktop-portal"
        config.mkdir(parents=True)
        (config / "portals.conf").write_text("[preferred]\ndefault=none\norg.freedesktop.impl.portal.FileChooser=amplefile\n")
        shutil.copy(config / "portals.conf", base / "portals")
        status = subprocess.call(["dbus-run-session", "--", "xvfb-run", "-a", sys.executable, __file__, "--private"], env=env)
        # The document portal unmounts as the private bus exits. Wait for
        # normal teardown before removing the disposable runtime directory.
        mount = base / "run/doc"
        for _ in range(40):
            if not os.path.ismount(mount):
                break
            time.sleep(0.05)
        if os.path.ismount(mount):
            unmount = subprocess.run(["fusermount3", "-uz", str(mount)], capture_output=True, text=True)
            if unmount.returncode and os.path.ismount(mount):
                raise RuntimeError(unmount.stderr)
        sys.exit(status)

sys.path.insert(0, str(ROOT / "out/linux-file-picker"))
import portal
from gi.repository import Gio, GLib, Gtk, WebKit

Gtk.init()
backend = portal.Backend()
loop = GLib.MainLoop()
bus = backend.bus
Gio.bus_own_name_on_connection(bus, portal.BUS_NAME, Gio.BusNameOwnerFlags.NONE, None, None)
folder = Path.home() / "Examples"
folder.mkdir()
(folder / "a #1.txt").touch()
(folder / "b.txt").touch()
(folder / "Folder").mkdir()
v = GLib.Variant
common = {"current_folder": v("ay", bytes(folder) + b"\0")}
calls = [
    ("OpenFile", {"directory": v("b", True)}, ["Folder"], [folder / "Folder"]),
    ("OpenFile", {"multiple": v("b", True), "filters": v("a(sa(us))", [("Text", [(1, "text/plain")])]),
                  "choices": v("a(ssa(ss)s)", [("toggle", "Example", [], "true")])}, ["a #1.txt", "b.txt"], [folder / "a #1.txt", folder / "b.txt"]),
    ("SaveFile", {"current_name": v("s", "New Note.txt")}, [], [folder / "New Note.txt"]),
    ("SaveFiles", {"files": v("aay", [b"b.txt\0", b"c.txt\0"])}, [], [folder / "b (1).txt", folder / "c.txt"]),
    ("SaveFile", {"current_name": v("s", "b.txt")}, [], [folder / "b.txt"]),
    ("OpenFile", {}, None, None),
    ("OpenFile", {}, "withdraw", None),
]
state = {"case": 0, "failure": "", "acted": False, "busy": False, "deadline": 0}

def failed(error):
    state["failure"] = str(error)
    loop.quit()
    return False

def begin():
    state.update(acted=False, busy=False, deadline=time.monotonic() + 35)
    method, options, *_ = calls[state["case"]]
    args = v("(ssa{sv})", ("", "AmpleFile picker test", common | options))
    def opened(connection, result):
        try:
            connection.call_finish(result)
        except Exception as error:
            failed(error)
    bus.call(portal.FRONTEND, portal.OBJECT, "org.freedesktop.portal.FileChooser", method, args,
             GLib.VariantType.new("(o)"), Gio.DBusCallFlags.NONE, 30000, None, opened)
    return False

def response(bus, sender, path, iface, signal, params):
    try:
        method, options, selected, expected = calls[state["case"]]
        if selected == "withdraw" and not path.endswith("/overlap"):
            return
        code, result = params.unpack()
        if expected is None:
            assert code == 1, (code, result)
        else:
            assert code == 0, (code, result)
            assert result["uris"] == [target.as_uri() for target in expected], result
            if "filters" in options:
                assert result["current_filter"] == ("Text", [(1, "text/plain")]), result
                assert result["choices"] == [("toggle", "true")], result
        print(method, selected, "passed", flush=True)
        assert not (folder / "New Note.txt").exists()
        assert (folder / "b.txt").read_bytes() == b""
        state["case"] += 1
        if state["case"] == len(calls):
            loop.quit()
        else:
            GLib.idle_add(begin)
    except Exception as error:
        failed(repr(error))

def interact():
    if state["deadline"] and time.monotonic() > state["deadline"]:
        return failed(f"Case {state['case']} timed out, requests={list(backend.requests)} acted={state['acted']}")
    if state["case"] == 4 and state["acted"]:
        for window in Gtk.Window.list_toplevels():
            if isinstance(window, Gtk.MessageDialog):
                if state.get("declined_overwrite"):
                    window.response(Gtk.ResponseType.ACCEPT)
                else:
                    state["declined_overwrite"] = True
                    window.response(Gtk.ResponseType.CANCEL)
                    state["acted"] = False
    if state["busy"] or state["acted"] or not backend.requests:
        return True
    picker = next(iter(backend.requests.values()))
    method, _, selected, _ = calls[state["case"]]
    if selected == "withdraw":
        state["acted"] = True
        def withdraw_first():
            if len(backend.requests) != 2:
                return True
            def withdrawn(connection, result):
                try:
                    connection.call_finish(result)
                except Exception as error:
                    failed(error)
            bus.call(portal.FRONTEND, picker.handle, "org.freedesktop.portal.Request", "Close", None,
                     None, Gio.DBusCallFlags.NONE, 2000, None, withdrawn)
            def check_closed():
                if picker.handle in backend.requests:
                    return True
                if len(backend.requests) != 1:
                    return failed("Withdrawal also closed the second picker")
                remaining = next(iter(backend.requests.values()))
                if not remaining.handle.endswith("/overlap"):
                    return failed("The wrong picker was withdrawn")
                remaining.window.close()
                print("Caller withdrew one of two simultaneous requests", flush=True)
                return False
            GLib.timeout_add(50, check_closed)
            return False
        overlap = common | {"handle_token": v("s", "overlap")}
        def opened(connection, result):
            try:
                connection.call_finish(result)
            except Exception as error:
                failed(error)
        bus.call(portal.FRONTEND, portal.OBJECT, "org.freedesktop.portal.FileChooser", "OpenFile",
                 v("(ssa{sv})", ("", "Second picker", overlap)), GLib.VariantType.new("(o)"),
                 Gio.DBusCallFlags.NONE, 2000, None, opened)
        GLib.timeout_add(50, withdraw_first)
        return True
    # Interact with the shared file rows and the actual buttons. The test has
    # a reference to its own view. Production exports no automation endpoint.
    script = """(() => {
      if (!document.querySelector('[data-fm-path="Folder"]')) return false;
      const names = NAMES;
      if (names === null) { document.querySelector('.cancel').click(); return true; }
      for (const [i, name] of names.entries()) {
        const row = [...document.querySelectorAll('[data-fm-path]')].find(x => x.dataset.fmPath === name);
        if (!row) throw Error('Missing row ' + name);
        row.dispatchEvent(new MouseEvent('click', {bubbles: true, ctrlKey: i > 0}));
      }
      setTimeout(() => document.querySelector('.primary').click(), 850);
      return true;
    })()""".replace("NAMES", json.dumps(selected))
    case = state["case"]
    state["busy"] = True
    def inspected(web, res):
        if case != state["case"]:
            return
        state["busy"] = False
        try:
            state["acted"] = web.evaluate_javascript_finish(res).to_boolean()
            screenshot = os.environ.get("AMPLEFILE_PICKER_SMOKE_IMAGE")
            if screenshot and case == 1 and state["acted"]:
                def snapshot(view, result):
                    view.get_snapshot_finish(result).save_to_png(screenshot)
                GLib.timeout_add(400, lambda: web.get_snapshot(WebKit.SnapshotRegion.VISIBLE, WebKit.SnapshotOptions.NONE, None, snapshot))
        except Exception as error:
            if not state["acted"] and backend.requests:
                failed(error)
    picker.web.evaluate_javascript(script, -1, None, None, None, inspected)
    return True

bus.signal_subscribe(portal.FRONTEND, "org.freedesktop.portal.Request", "Response", None, None,
                     Gio.DBusSignalFlags.NONE, response)
GLib.timeout_add(100, interact)
GLib.idle_add(begin)
loop.run()
if state["failure"]:
    sys.exit(state["failure"])
