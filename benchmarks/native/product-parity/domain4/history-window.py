#!/usr/bin/python3
"""Read the Worker Chat's live History notices on isolated X11 and AT-SPI."""
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import uuid

HERE = Path(__file__).resolve().parent
AT = runpy.run_path(str(HERE.parents[1] / "accessibility/parity.py"))
Gio, GLib = AT["Gio"], AT["GLib"]
process, eventually = AT["process"], AT["eventually"]


def main():
    scratch = Path(sys.argv[1]).resolve(strict=True)
    bins = Path(sys.argv[2]).resolve(strict=True)
    for setting in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME",
                    "XDG_RUNTIME_DIR", "AMPLEFILE_DESKTOP_STATE_DIR"):
        assert Path(os.environ[setting]).resolve().is_relative_to(scratch), setting
    assert os.environ["DISPLAY"] and "unix:path=/run/user/" not in os.environ["DBUS_SESSION_BUS_ADDRESS"]

    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    (state / "native-window").mkdir(parents=True)
    (state / "native-window/tour-done.json").write_text("true\n")
    folder = scratch / "Workshop"
    folder.mkdir()
    with (folder / "Large.txt").open("wb") as file:
        file.truncate(100 * 1024 * 1024 + 1)
    tools = scratch / "bin"
    tools.mkdir()
    shutil.copy(HERE.parent / "worker-chat/pi-fixture.py", tools / "pi")
    (tools / "pi").chmod(0o700)
    os.environ.update(PATH=f'{tools}:{os.environ["PATH"]}', AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1",
                      PI_CODING_AGENT_DIR=str(scratch / "pi"), AMPLEFILE_CLI_STATE_DIR=str(state))

    def act(*args):
        command = [bins / "amplefile", *args, "--request-id", str(uuid.uuid4()), "--json"]
        result = subprocess.run(command, capture_output=True, text=True, timeout=15)
        assert result.returncode == 0, (args, result.stdout, result.stderr)
        return json.loads(result.stdout)["data"]

    address = f"unix:abstract=amplefile-domain4-{uuid.uuid4()}"
    os.environ["AT_SPI_BUS_ADDRESS"] = address
    with process("dbus-daemon", "--session", "--nofork", f"--address={address}"):
        eventually("accessibility bus socket", lambda: subprocess.run([
            "gdbus", "call", "--address", address, "--dest", "org.freedesktop.DBus",
            "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.ListNames",
        ], capture_output=True, timeout=3).returncode == 0)
        with process("/usr/libexec/at-spi2-registryd", env=dict(os.environ, DBUS_SESSION_BUS_ADDRESS=address)), process(
            "/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1",
        ):
            bus = Gio.bus_get_sync(Gio.BusType.SESSION)
            eventually("private accessibility bus", lambda: bus.call_sync(
                "org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "Get",
                GLib.Variant("(ss)", ("org.a11y.Status", "IsEnabled")), None,
                Gio.DBusCallFlags.NO_AUTO_START, 1000, None,
            ).unpack()[0])
            import gi
            gi.require_version("Atspi", "2.0")
            from gi.repository import Atspi

            def matching(expected, prefix=False, actionable=False):
                pending = [Atspi.get_desktop(0)]
                seen = []
                while pending and len(seen) < 1000:
                    node = pending.pop()
                    try:
                        name = node.get_name() or ""
                        seen.append(name)
                        if (name == expected or (prefix and name.startswith(expected))):
                            if not actionable or node.get_action_iface() is not None:
                                return node
                        pending.extend(child for index in range(node.get_child_count())
                                       if (child := node.get_child_at_index(index)) is not None)
                    except GLib.Error:
                        continue
                (scratch / "accessibility-names.json").write_text(json.dumps(seen))
                return None

            def notice(text, prefix=False):
                node = eventually(text, lambda: matching(text, prefix))
                return node.get_name()

            with process(bins / "amplefile-desktop", folder) as window:
                try:
                    AT["focus_window"]("Workshop", (1280, 800))
                    eventually("interactive Engine", (state / "native-host/cli-session").is_file)
                    registration = act("connected-folders", "register", "--path", str(folder))
                    owner = registration["connectedFolder"]["id"]
                    chat = ("--connected-folder", owner, "--conversation", "notice-journey")
                    log = folder / ".amplefile/conversations/notice-journey.jsonl"
                    log.parent.mkdir(exist_ok=True)
                    log.write_text(json.dumps({
                        "id": "title", "role": "system", "kind": "conversation_title",
                        "content": "History Notice Journey", "createdAt": "2026-12-08T05:32:00Z",
                    }) + "\n" + json.dumps({
                        "id": "seed", "role": "user", "content": "Check the Workshop.",
                        "createdAt": "2026-12-08T05:30:00Z",
                    }) + "\n")
                    AT["key"]("r", "Control_L")
                    sidebar = eventually("Worker Chat in Sidebar", lambda: matching(
                        "History Notice Journey", prefix=True, actionable=True,
                    ))
                    assert sidebar.get_action_iface().do_action(0)
                    act("chat", "send", *chat, "--message", "fixture waiting")
                    oversized = notice("History skipped 1 oversized file.")
                    (Path(os.environ["HOME"]) / "peer/settle").touch()
                    eventually("first reply", lambda: "The first reply is finished." in log.read_text())
                    history = next((state / "state/connected-folders").iterdir()) / "history"
                    history.rename(history.with_name("saved-history"))
                    history.write_text("A non-directory obstructs History.")
                    act("chat", "send", *chat, "--message", "fixture waiting")
                    warning = notice("History checkpoint warning: ", prefix=True)
                    assert "Not a directory" in warning
                    print(json.dumps({"liveOversized": oversized, "liveFailure": warning}))
                finally:
                    subprocess.run([bins / "amplefile-desktop", "--quit"], check=True, timeout=20)
                    assert window.wait(timeout=20) == 0


if __name__ == "__main__":
    main()
