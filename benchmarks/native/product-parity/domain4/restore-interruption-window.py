#!/usr/bin/python3
"""Crash a full History restore, then recover the originals in a real window."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import uuid

repo = Path(__file__).resolve().parents[4]
work, bins, fault = (Path(arg).resolve(strict=True) for arg in sys.argv[1:])
for setting in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME",
                "XDG_RUNTIME_DIR", "AMPLEFILE_DESKTOP_STATE_DIR"):
    assert Path(os.environ[setting]).resolve().is_relative_to(work), setting
assert os.environ["DISPLAY"] and "unix:path=/run/user/" not in os.environ["DBUS_SESSION_BUS_ADDRESS"]
at = runpy.run_path(str(repo / "benchmarks/native/accessibility/parity.py"))
process, eventually = at["process"], at["eventually"]
gio, glib = at["Gio"], at["GLib"]
state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
folder = work / "Workshop"
folder.mkdir()
state.mkdir(exist_ok=True)
(state / "native-window").mkdir()
(state / "native-window/tour-done.json").write_text("true\n")
os.environ["AMPLEFILE_CLI_STATE_DIR"] = str(state)
note = folder / "notes.txt"
original = b"Original before restore\0\xff"
note.write_bytes(b"Checkpoint bytes")

def cli(*args):
    result = subprocess.run([bins / "amplefile", *args, "--json"],
                            text=True, capture_output=True, timeout=12, check=False)
    assert result.returncode == 0, (args, result.stdout, result.stderr)
    return json.loads(result.stdout)["data"]

with process(bins / "amplefile-engine", "--state-root", state):
    eventually("prepare Engine", (state / "native-host/cli-session").is_file)
    folder_id = cli("connected-folders", "register", "--path", str(folder))["connectedFolder"]["id"]
    checkpoint = cli("history", "save", "--connected-folder", folder_id)["checkpoint"]["checkpointId"]
note.write_bytes(original)
crashed = subprocess.run([fault, "--exact", "checkpoint::restore_recovery::tests::crash_during_restore"],
                         env=dict(os.environ, AMPLEFILE_RESTORE_CRASH_FIXTURE=str(state),
                                  AMPLEFILE_RESTORE_CRASH_CHECKPOINT=checkpoint), timeout=12)
assert crashed.returncode == 93
assert not note.exists()
note.write_bytes(b"Later occupant")

address = f"unix:abstract=amplefile-restore-check-{uuid.uuid4()}"
os.environ["AT_SPI_BUS_ADDRESS"] = address
with process("dbus-daemon", "--session", "--nofork", f"--address={address}"):
    eventually("accessibility bus", lambda: subprocess.run([
        "gdbus", "call", "--address", address, "--dest", "org.freedesktop.DBus",
        "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.ListNames",
    ], capture_output=True, timeout=3).returncode == 0)
    with process("/usr/libexec/at-spi2-registryd", env=dict(os.environ, DBUS_SESSION_BUS_ADDRESS=address)), process(
        "/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1",
    ):
        bus = gio.bus_get_sync(gio.BusType.SESSION)
        eventually("private accessibility bus", lambda: bus.call_sync(
            "org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "Get",
            glib.Variant("(ss)", ("org.a11y.Status", "IsEnabled")), None,
            gio.DBusCallFlags.NO_AUTO_START, 1000, None,
        ).unpack()[0])
        import gi
        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi

        def matching(expected, prefix=False, actionable=False):
            pending = [Atspi.get_desktop(0)]
            names = []
            while pending and len(names) < 1200:
                node = pending.pop()
                if node is None:
                    continue
                try:
                    name = node.get_name() or ""
                    names.append(name)
                    if (name == expected or (prefix and name.startswith(expected))):
                        if not actionable or node.get_action_iface() is not None:
                            return node
                    pending.extend(node.get_child_at_index(i) for i in range(node.get_child_count()))
                except glib.Error:
                    continue
            (work / "accessibility-names.json").write_text(json.dumps(names))
            return None

        def click(name):
            node = eventually(name, lambda: matching(name, actionable=True))
            assert node.get_action_iface().do_action(0)

        with process(bins / "amplefile-desktop", folder) as window:
            try:
                at["focus_window"]("Workshop", (1280, 800))
                eventually("restarted Engine", (state / "native-host/cli-session").is_file)
                startup = cli("recently-deleted", "list")["entries"]
                assert len(startup) == 1 and startup[0]["reason"] == "history.restore.interrupted", startup
                entry = startup[0]
                cli("connected-folders", "unregister", "--connected-folder", folder_id)
                after_disconnect = cli("recently-deleted", "list")["entries"]
                assert len(after_disconnect) == 1 and after_disconnect[0]["id"] == entry["id"]
                assert after_disconnect[0]["restorable"] == "blocked"
                cli("connected-folders", "register", "--path", str(folder))
                at["key"]("comma", "Control_L")
                click("Recently Deleted")
                eventually("restore note", lambda: matching("Originals from an interrupted History restore", prefix=True))
                click("Restore " + entry["name"])
                bundle = folder / entry["originalPath"]
                saved = bundle / "withdrawn-0"
                eventually("restored bundle", saved.is_file)
                assert saved.read_bytes() == original
                assert note.read_bytes() == b"Later occupant"
                assert cli("recently-deleted", "list")["entries"] == []
                print(json.dumps({"crashCode": crashed.returncode, "startupKeptOriginal": True,
                                  "disconnectKeptOriginal": True, "shownRecoveryNote": True,
                                  "restorePreservedBytes": True, "laterOccupantPreserved": True}))
            finally:
                subprocess.run([bins / "amplefile-desktop", "--quit"], check=True, timeout=20)
                assert window.wait(timeout=20) == 0
