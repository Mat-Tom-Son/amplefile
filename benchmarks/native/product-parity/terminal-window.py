#!/usr/bin/env python3
"""Drive Open Terminal Here through the real File menu on private X11."""

import os
from pathlib import Path
import runpy
import subprocess
import sys

AT = runpy.run_path(str(Path(__file__).resolve().parents[1] / "accessibility/parity.py"))
Gio, GLib = AT["Gio"], AT["GLib"]
process, eventually = AT["process"], AT["eventually"]
activate, named = AT["activate"], AT["named"]


def main():
    desktop = Path(sys.argv[1]).resolve(strict=True)
    scratch = Path(sys.argv[2]).resolve(strict=True)
    for setting in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME",
                    "XDG_RUNTIME_DIR", "AMPLEFILE_DESKTOP_STATE_DIR"):
        assert Path(os.environ[setting]).resolve().is_relative_to(scratch), setting
    assert os.environ["DISPLAY"] and "unix:path=/run/user/" not in os.environ["DBUS_SESSION_BUS_ADDRESS"]
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    (state / "native-window").mkdir(parents=True)
    (state / "native-window/tour-done.json").write_text("true")
    folder = scratch / "Terminal Folder"
    folder.mkdir()
    tools = scratch / "bin"
    tools.mkdir()
    terminal = tools / "wezterm"
    terminal.write_text(
        '#!/bin/sh\n'
        'printf "%s\\n" "$PWD" "$XDG_CURRENT_DESKTOP" "${CHROME_DESKTOP-unset}" "$@" > .launched\n'
        'mv .launched launched\n'
    )
    fallback = tools / "xdg-terminal-exec"
    fallback.write_text("#!/bin/sh\nexit 1\n")
    for path in (terminal, fallback):
        path.chmod(0o700)
    os.environ.update(PATH=f'{tools}:{os.environ["PATH"]}', TERMINAL="wezterm start --class 'Fixture Class'",
                      XDG_CURRENT_DESKTOP="PreviewLaunch", ORIGINAL_XDG_CURRENT_DESKTOP="FixtureDesktop",
                      CHROME_DESKTOP="fixture.desktop", AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1")

    with process("dbus-daemon", "--session", "--nofork", "--print-address=1",
                 stdout=subprocess.PIPE, text=True) as a11y:
        os.environ["AT_SPI_BUS_ADDRESS"] = a11y.stdout.readline().strip()
        with process("/usr/libexec/at-spi2-registryd"), process(
            "/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1",
        ):
            bus = Gio.bus_get_sync(Gio.BusType.SESSION)
            eventually("private accessibility bus", lambda: bus.call_sync(
                "org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties",
                "Get", GLib.Variant("(ss)", ("org.a11y.Status", "IsEnabled")),
                None, Gio.DBusCallFlags.NO_AUTO_START, 1000, None,
            ).unpack()[0])
            with process(desktop, folder) as window:
                try:
                    AT["focus_window"]("Terminal Folder", (1100, 740))
                    def open_terminal():
                        activate(named("File", "menu item"))
                        activate(named("Open Terminal Here", "menu item", named("File", "menu")))

                    open_terminal()
                    launched = folder / "launched"
                    eventually("the terminal received its arguments", launched.is_file)
                    assert launched.read_text().splitlines() == [
                        str(folder), "FixtureDesktop", "unset", "start", "--class", "Fixture Class",
                    ]
                    terminal.write_text("#!/nonexistent-terminal-interpreter\n")
                    open_terminal()
                    eventually("the plain spawn error is visible", lambda: any(
                        node.name == "AmpleFile couldn’t open a terminal." for node in AT["tree"]()
                    ))
                    print("Open Terminal Here passed the folder and quoted arguments and displayed the released failure text.")
                finally:
                    subprocess.run([desktop, "--quit"], check=True, timeout=20)
                    assert window.wait(timeout=20) == 0


if __name__ == "__main__":
    main()
