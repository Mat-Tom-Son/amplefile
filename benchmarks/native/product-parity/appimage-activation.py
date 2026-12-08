#!/usr/bin/env python3
"""Verify cold D-Bus activation from the preview's stable AppImage path."""

import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile

from gi.repository import Gio, GLib

HERE = Path(__file__).resolve().parent
AT = runpy.run_path(str(HERE.parent / "accessibility/parity.py"))
process, eventually = AT["process"], AT["eventually"]
named, activate, tree = AT["named"], AT["activate"], AT["tree"]
PORTAL = "org.freedesktop.portal.Desktop"
PORTAL_PATH = "/org/freedesktop/portal/desktop"
PICKER = "org.freedesktop.impl.portal.desktop.amplefile_native"
REVEAL = "com.amplefile.desktop.rust-development.FileManager1"
DBUS = "org.freedesktop.DBus"
DBUS_PATH = "/org/freedesktop/DBus"


def command_bus(bus, method, signature, args):
    return bus.call_sync(DBUS, DBUS_PATH, DBUS, method, GLib.Variant(signature, args),
                         None, Gio.DBusCallFlags.NONE, 5000, None).unpack()[0]


def registered(scratch, name):
    path = scratch / "data/dbus-1/services" / f"{name}.service"
    if path.is_file():
        return next((line for line in path.read_text().splitlines() if line.startswith("Exec=")), None)


def appimage_mounts(image):
    name = image.name.replace("\\", r"\134").replace(" ", r"\040")
    return {line.split()[4] for line in Path("/proc/self/mountinfo").read_text().splitlines()
            if name in line and " - fuse" in line}


def configure(image, scratch, folder, bus):
    mounted_before = appimage_mounts(image)
    with process(image, str(folder)) as app:
        AT["focus_window"]("AmpleFile", (1100, 740))
        if os.environ.get("AMPLEFILE_TEST_REQUIRE_FUSE") == "1":
            mounts = eventually("the AppImage FUSE mount", lambda: appimage_mounts(image) - mounted_before)
        activate(named("Skip", "button"))
        activate(named("Settings", "button"))
        activate(named("File Manager", "page tab", named("Settings Pages", "page tab list")))
        page = named("File Manager", "scroll pane")

        def setting(label):
            return eventually(label, lambda: next(
                (node for node in tree(page) if node.name == label), None,
            ))

        activate(setting("Preview File Reveal"))
        reveal = eventually("file reveal registration", lambda: registered(scratch, REVEAL))
        assert str(image) in reveal, reveal
        eventually("file reveal switch is ready",
                   lambda: command_bus(bus, "NameHasOwner", "(s)", (REVEAL,)))
        activate(setting("Choose Files in Other Apps"))
        picker = eventually("picker registration", lambda: registered(scratch, PICKER))
        assert str(image) in picker and picker.endswith(" --file-picker-portal"), picker
        eventually("picker preference written", lambda:
                   "amplefile-native" in (scratch / "config/xdg-desktop-portal/portals.conf").read_text())
        subprocess.run([image, "--quit"], check=True, timeout=20)
        assert app.wait(timeout=25) == 0
        if os.environ.get("AMPLEFILE_TEST_REQUIRE_FUSE") == "1":
            eventually("the original AppImage mount to disappear",
                       lambda: not (mounts & appimage_mounts(image)))
    print("The chooser and File Reveal registered the stable launcher, and the app quit.")


def request_picker(bus, folder, mount_ready):
    request = []
    subscription = bus.signal_subscribe(
        PORTAL, "org.freedesktop.portal.Request", "Response", None, None,
        Gio.DBusSignalFlags.NONE, lambda *args: request.append(args[5].unpack()),
    )
    try:
        path = bus.call_sync(
            PORTAL, PORTAL_PATH, "org.freedesktop.portal.FileChooser", "OpenFile",
            GLib.Variant("(ssa{sv})", ("", "Choose a File", {
                "handle_token": GLib.Variant("s", "appimage_activation"),
                "current_folder": GLib.Variant("ay", os.fsencode(folder) + b"\0"),
            })), None, Gio.DBusCallFlags.NONE, 20000, None,
        ).unpack()[0]
        AT["focus_window"]("Choose a File", expected_size=(850, 550))
        mount_ready()

        def response():
            while GLib.MainContext.default().iteration(False):
                pass
            return request

        def select_and_open():
            if response():
                return request
            # Open starts with the listing focused. The fixture contains
            # exactly one visible file, whose URI must match below.
            AT["key"]("Down")
            AT["key"]("Return")
            return None

        code, result = eventually(f"portal response for {path}", select_and_open)[0]
        assert code == 0 and result["uris"] == [(folder / "Selected.txt").as_uri()], (code, result)
    finally:
        bus.signal_unsubscribe(subscription)
    print("The real XDG frontend cold-started the chooser and returned the selected URI.")


def verify(image, scratch):
    config = scratch / "config/xdg-desktop-portal"
    config.mkdir()
    (config / "portals.conf").write_text("[preferred]\ndefault=none\n")
    folder = scratch / "Fixture Folder"
    folder.mkdir()
    (folder / "Selected.txt").write_text("AppImage activation fixture.\n")
    with process("dbus-daemon", "--session", "--nofork", "--print-address=1",
                 stdout=subprocess.PIPE, text=True) as a11y:
        os.environ["AT_SPI_BUS_ADDRESS"] = a11y.stdout.readline().strip()
        with process("/usr/libexec/at-spi2-registryd"), process(
            "/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1",
        ):
            registry = Gio.DBusConnection.new_for_address_sync(
                os.environ["AT_SPI_BUS_ADDRESS"],
                Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
                None, None,
            )
            try:
                eventually("private AT-SPI registry",
                           lambda: command_bus(registry, "NameHasOwner", "(s)", ("org.a11y.atspi.Registry",)))
            finally:
                registry.close_sync(None)
            subprocess.run(["dbus-update-activation-environment", "DISPLAY", "XAUTHORITY",
                            "AT_SPI_BUS_ADDRESS"], check=True)
            bus = Gio.bus_get_sync(Gio.BusType.SESSION)
            eventually("private accessibility bus", lambda: bus.call_sync(
                "org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties",
                "Get", GLib.Variant("(ss)", ("org.a11y.Status", "IsEnabled")),
                None, Gio.DBusCallFlags.NO_AUTO_START, 1000, None,
            ).unpack()[0])
            AT["at"].Registry.getDesktop(0)
            configure(image, scratch, folder, bus)
            verify_activation(image, folder, bus)


def verify_activation(image, folder, bus):
    assert not command_bus(bus, "NameHasOwner", "(s)", (PICKER,))
    baseline = appimage_mounts(image)
    require_fuse = os.environ.get("AMPLEFILE_TEST_REQUIRE_FUSE") == "1"

    def mount_ready():
        if require_fuse:
            eventually("the cold-started AppImage mount", lambda: appimage_mounts(image) - baseline)

    def mount_gone():
        if require_fuse:
            eventually("the cold-started AppImage unmounted", lambda: appimage_mounts(image) == baseline)

    previous = command_bus(bus, "GetNameOwner", "(s)", (PORTAL,))
    with process("/usr/libexec/xdg-desktop-portal", "--replace", "--verbose"):
        eventually("the restarted portal frontend",
                   lambda: command_bus(bus, "GetNameOwner", "(s)", (PORTAL,)) != previous)
        request_picker(bus, folder, mount_ready)
        mount_gone()
        assert not command_bus(bus, "NameHasOwner", "(s)", (REVEAL,))
        bus.call_sync(
            REVEAL, "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1",
            "ShowItems", GLib.Variant("(ass)", ([(folder / "Selected.txt").as_uri()], "")),
            None, Gio.DBusCallFlags.NONE, 20000, None,
        )
        try:
            AT["focus_window"]("Fixture Folder")
            mount_ready()
        finally:
            subprocess.run([image, "--quit"], check=True, timeout=20)
        eventually("the File Reveal desktop quit",
                   lambda: not command_bus(bus, "NameHasOwner", "(s)", (REVEAL,)))
        mount_gone()
    print("Preview File Reveal cold-started the desktop and received ShowItems.")


def isolated(image):
    target = HERE.parents[2] / "target"
    with tempfile.TemporaryDirectory(prefix="appimage-activation-", dir=target) as tmp:
        scratch = Path(tmp)
        env = {key: value for key, value in os.environ.items()
               if key in ("PATH", "LANG", "LC_ALL", "VK_DRIVER_FILES", "LP_NUM_THREADS",
                          "FUSERMOUNT_PROG", "APPIMAGE_EXTRACT_AND_RUN", "AMPLEFILE_TEST_REQUIRE_FUSE")}
        for key, leaf in {
            "HOME": "home", "XDG_CONFIG_HOME": "config", "XDG_DATA_HOME": "data",
            "XDG_CACHE_HOME": "cache", "XDG_RUNTIME_DIR": "runtime",
            "AMPLEFILE_DESKTOP_STATE_DIR": "state",
        }.items():
            path = scratch / leaf
            path.mkdir(mode=0o700)
            env[key] = str(path)
        env.update(XDG_CURRENT_DESKTOP="AmpleFileTest", XDG_SESSION_TYPE="x11",
                   AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1", GSETTINGS_BACKEND="memory",
                   NO_AT_BRIDGE="0", TZ="UTC")
        try:
            return subprocess.run(
                ["dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 1280x900x24",
                 sys.executable, __file__, "--private", image, scratch],
                check=False, env=env,
            ).returncode
        finally:
            # The real Documents portal may create a private FUSE mount.
            subprocess.run(["fusermount3", "-uz", scratch / "runtime/doc"],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)


def main():
    if len(sys.argv) == 4 and sys.argv[1] == "--private":
        scratch = Path(sys.argv[3]).resolve(strict=True)
        for key in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME",
                    "XDG_RUNTIME_DIR", "AMPLEFILE_DESKTOP_STATE_DIR"):
            assert Path(os.environ[key]).resolve().is_relative_to(scratch), key
        try:
            verify(Path(sys.argv[2]), scratch)
        except AT["InitialTreeUnavailable"] as error:
            print(error, file=sys.stderr)
            raise SystemExit(75) from error
        return
    if len(sys.argv) != 2:
        raise SystemExit("Usage: appimage-activation.py APPIMAGE")
    image = Path(sys.argv[1]).resolve(strict=True)
    for attempt in range(3):
        status = isolated(image)
        if status != 75:
            raise SystemExit(status)
        if attempt < 2:
            print("Retrying with a fresh display after the initial AT-SPI tree was unavailable.",
                  file=sys.stderr)
    raise SystemExit(75)


if __name__ == "__main__":
    main()
