#!/usr/bin/env python3
"""Check the released profile in the real Rust window and Engine on a private bus."""
import hashlib
import json
import os
import re
from pathlib import Path
import runpy
import socket
import struct
import subprocess
import sys

from gi.repository import GLib

HERE = Path(__file__).resolve().parent
walk = runpy.run_path(str(HERE.parents[1] / "accessibility/parity.py"))
activate, named, eventually, tree, process = (
    walk[key] for key in ("activate", "named", "eventually", "tree", "process"))
portal = walk["portal_frontend"]()
desktop, cli, fixture, receipt = map(Path, sys.argv[1:])
state = fixture / "state"
seed = json.loads((fixture / "fixture.json").read_text())
folder = fixture / "Linux test folder"
record = state / "secure-settings/google.bin"
original = hashlib.sha256(record.read_bytes()).digest()
placements = (state / "window-state.json").read_bytes()
requests = []


def open_folder(bus, sender, _path, _interface, _method, params, call):
    _parent, title, options = params.unpack()
    path = (f"/org/freedesktop/portal/desktop/request/"
            f"{sender[1:].replace('.', '_')}/{options['handle_token']}")
    requests.append((title, bytes(options["current_folder"])))
    call.return_value(GLib.Variant("(o)", (path,)))
    bus.emit_signal(sender, path, "org.freedesktop.portal.Request", "Response",
                    GLib.Variant("(ua{sv})", (1, {})))


def chooser_requests():
    while GLib.MainContext.default().iteration(False):
        pass
    return requests


portal_node = walk["Gio"].DBusNodeInfo.new_for_xml("""
<node><interface name="org.freedesktop.portal.FileChooser">
<method name="OpenFile"><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
</interface></node>""")
portal.register_object("/org/freedesktop/portal/desktop", portal_node.interfaces[0],
                       open_folder, None, None)


def engine(method):
    native = state / "native-host"
    route = Path((native / "socket-path").read_text())
    # Connect through a directory descriptor when the private fixture exceeds
    # Linux's sockaddr_un path length.
    fd = os.open(route.parent, os.O_DIRECTORY)
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
            client.settimeout(5)
            client.connect(f"/proc/self/fd/{fd}/{route.name}")
            payload = json.dumps({"version": 1, "token": (native / "session").read_text(),
                                  "command": {"method": method}}).encode()
            client.sendall(struct.pack(">I", len(payload)) + payload)
            with client.makefile("rb") as stream:
                size, = struct.unpack(">I", stream.read(4))
                return json.loads(stream.read(size))["Value"]
    finally:
        os.close(fd)


def command(*args):
    check = subprocess.run([cli, *args, "--json"], cwd=fixture,
                           capture_output=True, text=True, check=True, timeout=15)
    return json.loads(check.stdout)["data"]


def image_provider_labels():
    gio = walk["Gio"]
    service = "org.freedesktop.secrets"
    paths = portal.call_sync(
        service, "/org/freedesktop/secrets", "org.freedesktop.Secret.Service", "SearchItems",
        GLib.Variant("(a{ss})", ({"xdg:schema": "com.amplefile.ImageProvider"},)),
        None, gio.DBusCallFlags.NONE, 2000, None).unpack()
    return {portal.call_sync(
        service, path, "org.freedesktop.DBus.Properties", "Get",
        GLib.Variant("(ss)", ("org.freedesktop.Secret.Item", "Label")), None,
        gio.DBusCallFlags.NONE, 2000, None).unpack()[0] for group in paths for path in group}


def present(label, role=None, scope=None):
    return next((node for node in tree(scope)
                 if node.name == label and (role is None or node.getRoleName() == role)), None)


with (walk["private_accessibility"](portal),
      receipt.with_suffix(".desktop.log").open("w") as log,
      process(str(desktop), stderr=log) as app):
    def windows():
        observed = subprocess.run(["xdotool", "search", "--onlyvisible", "--class",
                                   "^amplefile-desktop$"], capture_output=True, text=True)
        return observed.stdout.split() if len(observed.stdout.split()) == 2 else None
    ids = eventually("both 0.4.1 windows restored with the released X11 class", windows, timeout=45)
    def placements_restored():
        geometry = [subprocess.check_output(["xdotool", "getwindowgeometry", item], text=True)
                    for item in ids]
        for saved in json.loads(placements)["windows"]:
            actual = next((item for item in geometry
                           if f"Geometry: {saved['width']}x{saved['height']}" in item), "")
            position = re.search(r"Position: (-?\d+),(-?\d+)", actual)
            # Allow the test window manager's outer border and title decoration.
            if not position or any(abs(int(value) - saved[axis]) > 25
                                   for value, axis in zip(position.groups(), ("x", "y"))):
                return None
        return geometry

    geometry = eventually("both windows restored at their 0.4.1 placements", placements_restored)

    print("Rust restored both released placements and uses the released X11 class.", flush=True)
    assert any(item["id"] == seed["connectedFolderId"] for item in
               command("connected-folders", "list")["connectedFolders"])
    chats = command("chats", "list", "--connected-folder", seed["connectedFolderId"])
    assert seed["conversationId"] in json.dumps(chats)
    history = command("history", "list", "--connected-folder", seed["connectedFolderId"])
    assert seed["checkpointId"] in json.dumps(history)
    request = command("requests", "show", "--request", seed["requestId"])
    assert seed["requestId"] in json.dumps(request)
    settings = engine("image_settings")
    assert any(row["id"] == "google" and row["configured"] and not row["requiresReentry"]
               and row["previousReleaseKeyRetained"]
               for row in settings["providers"]), settings
    print("Rust read the released registration, Chat, History, request and image key.", flush=True)

    primary = next(item for item, area in zip(ids, geometry) if "Geometry: 1100x760" in area)
    subprocess.run(["xdotool", "windowactivate", "--sync", primary], check=True, timeout=5)
    name = folder.name
    target = eventually("the restored folder tab",
                        lambda: present(name, "frame") or present("AmpleFile", "frame"), timeout=20)
    assert eventually("released sidebar folder", lambda: present("Sidebar Place", scope=target))
    assert eventually("released Show Hidden Files is active",
                      lambda: present(".qualification-hidden.txt", scope=target))

    sidebar = named("Sidebar", "landmark", target)
    walk["pointer"](named("Settings", "button", sidebar), "b1c")
    activate(named("File Manager", "page tab", target))
    page = named("File Manager", "scroll pane", target)
    toggle = named("Open Folders with AmpleFile", "toggle button", page)
    checked = walk["at"].STATE_PRESSED
    assert eventually("the released folder default displays On", lambda: walk["has_state"](toggle, checked))
    activate(toggle)
    mime = Path(os.environ["XDG_CONFIG_HOME"]) / "mimeapps.list"
    eventually("turning Off restores the previous file manager",
               lambda: "inode/directory=fixture-files.desktop;" in mime.read_text())
    assert "inode/directory=amplefile-desktop.desktop;" not in mime.read_text()

    activate(named("AI Providers", "page tab", target))
    providers = named("AI Providers", "scroll pane", target)
    activate(named("Change Google API Key", "button", providers))
    named("If you go back to AmpleFile 0.4.1, it will still use the API key saved there.",
          "label", providers)
    subprocess.run(["xdotool", "type", "fixture-only-google-provider-key"], check=True, timeout=5)
    activate(named("Save Google API Key", "button", providers))
    eventually("the saved provider item uses the released label",
               lambda: "AmpleFile image provider" in image_provider_labels())
    assert hashlib.sha256(record.read_bytes()).digest() == original
    activate(named("Change Google API Key", "button", providers))
    activate(named("Remove Google API Key", "button", providers))
    eventually("Rust stopped using the removed key", lambda: any(
        row["id"] == "google" and not row["configured"] and row["previousReleaseKeyRetained"]
        for row in engine("image_settings")["providers"]))

    activate(named("Close Settings", "button", target))
    eventually("Settings closed", lambda: present("Close Settings", "button", target) is None)
    bar = named("Application Menu", "menu bar", target)
    activate(named("File", "menu item", bar))
    entry = eventually("Open Recent item", lambda: present("Open Recent", "menu item", target))
    activate(entry)
    eventually("prior Connected Folder in Open Recent", lambda: present(name, "menu item", target))
    activate(named("Connect Folder...", "menu item", named("File", "menu", target)))
    eventually("folder chooser invoked with the saved starting path", chooser_requests)
    assert requests[-1] == ("Connect Folder", os.fsencode(fixture / "Picker Start") + b"\0"), requests

    # The visible folder and native process are views of the same profile.
    subprocess.run([desktop, "--quit"], check=True, timeout=15)
    assert app.wait(timeout=15) == 0

assert hashlib.sha256(record.read_bytes()).digest() == original
assert (state / "window-state.json").read_bytes() == placements
assert not (state / "image-provider-keys.json").exists()
assert list((state / "secure-settings").iterdir()) == [record]
receipt.write_text(json.dumps({
    "checks": ["released window class and placements", "restored folder tab", "sidebar folder",
               "Open Recent", "Connected Folder registration", "Chat", "History", "request",
               "remembered folder picker location", "Show Hidden Files",
               "existing folder default On and restores the prior app",
               "configured Electron Secret Service key",
               "Google key removal disclosed the retained 0.4.1 key",
               "replacement key uses the released Secret Service item label",
               "untouched ciphertext and window placement"],
}, indent=2) + "\n")
