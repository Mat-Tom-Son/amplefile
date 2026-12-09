#!/usr/bin/env python3
"""Run inside the disposable Fedora container after installing Linux 0.4.1."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys

from gi.repository import Gio, GLib

proof = Path("/proof")
assert Path("/run/.containerenv").exists()
assert os.environ["GVFS_DISABLE_FUSE"] == "1"
assert os.environ["DISPLAY"] and os.environ["DBUS_SESSION_BUS_ADDRESS"]
for variable in ("AMPLEFILE_DESKTOP_STATE_DIR", "AMPLEFILE_STATE_DIR", "AMPLEFILE_CLI_STATE_DIR"):
    assert variable not in os.environ
scratch = Path(os.environ["HOME"])
assert scratch.is_relative_to("/tmp")
initial, replacement = sys.argv[1:]
profile = Path(os.environ["XDG_CONFIG_HOME"]) / "AmpleFile"
data = Path(os.environ["XDG_DATA_HOME"])
service = data / "dbus-1/services/org.freedesktop.FileManager1.service"
seed = json.loads((scratch / "seed.json").read_text())
assert seed["version"] == "0.4.1"
folder_id, chat = seed["folder"], seed["chat"]
folder = scratch / "Released Connected Folder"
selected_file = folder / "Show This.txt"
repo = Path("/etc/yum.repos.d/amplefile.repo")
entry = repo.read_bytes().replace(b"enabled=0\n", b"enabled=1\n")
assert b"enabled=1\n" in entry

walk = runpy.run_path(str(proof / "benchmarks/native/accessibility/parity.py"))
activate, named, eventually, tree, process = (
    walk[key] for key in ("activate", "named", "eventually", "tree", "process")
)
desktop = "/usr/bin/amplefile-desktop"
cli_path = "/usr/bin/amplefile"
released_desktop = "/opt/AmpleFile/amplefile-desktop"
legacy_cli = "/opt/AmpleFile/bin/amplefile"
clean_key = proof / "release-proof/public.asc"


def command(*args, check=True):
    result = subprocess.run(args, text=True, capture_output=True, timeout=45)
    if check and result.returncode:
        raise RuntimeError(f"{args[0]} exited {result.returncode}\n{result.stdout}{result.stderr}")
    return result


def cli(*args):
    return json.loads(command(cli_path, *args, "--json").stdout)["data"]


def edition():
    return command("rpm", "-q", "--qf", "%{VERSION}-%{RELEASE}", "amplefile-desktop").stdout


def upgrade(version, check=True):
    source = proof / "release-proof" / version
    test_repo = Path("/etc/yum.repos.d/takeover-proof.repo")
    test_repo.write_text(
        f"[takeover-proof]\nname=Takeover proof\nbaseurl=file://{source}\n"
        f"gpgkey=file://{clean_key}\ngpgcheck=1\nrepo_gpgcheck=1\nenabled=1\n"
    )
    result = subprocess.run(
        ["dnf", "-y", "--refresh", "--repo=takeover-proof", "upgrade", "amplefile-desktop"],
        text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=180,
    )
    print(result.stdout, flush=True)
    if check:
        assert result.returncode == 0, result.returncode
        assert edition() == version
        assert sorted(Path("/usr/share/applications").glob("*amplefile*")) == [
            Path("/usr/share/applications/amplefile-desktop.desktop")
        ]
    return result


def element(label, role=None):
    return next((node for node in tree() if node.name == label
                 and (role is None or node.getRoleName() == role)), None)


def see(label, role=None):
    try:
        return eventually(label, lambda: element(label, role), timeout=25)
    except AssertionError as error:
        observed = [(node.getRoleName(), node.name) for node in tree() if node.name]
        raise AssertionError(f"{error}\n{observed[:120]}") from error


def about():
    if element("About", "page tab") is None:
        activate(named("Settings", "button"))
    activate(named("About", "page tab"))


def file_manager():
    if element("File Manager", "page tab") is None:
        activate(named("Settings", "button"))
    activate(named("File Manager", "page tab"))


def quit_app(app):
    assert command(desktop, "--quit").returncode == 0
    assert app.wait(timeout=40) == 0


assert f"Exec={released_desktop}" in service.read_text()
assert folder.is_dir() and selected_file.is_file()
print("Using the folder, Chat and FileManager1 service written by the sandboxed 0.4.1 desktop", flush=True)

opt_out = entry.replace(b"enabled=1\n", b"enabled=0\n")
cli_link = Path(cli_path)
if edition() == "0.4.1-1":
    repo.write_bytes(opt_out)
    assert cli_link.readlink() == Path(legacy_cli)
    cli_link.unlink()
    cli_link.symlink_to("/usr/bin/true")
    try:
        refused = upgrade(initial, check=False)
        assert refused.returncode and "belongs to another installation" in refused.stdout
        assert edition() == "0.4.1-1"
        assert cli_link.readlink() == Path("/usr/bin/true")
    finally:
        cli_link.unlink()
        cli_link.symlink_to(legacy_cli)
    upgrade(initial)
else:
    assert edition() == initial, "Resume only after completing the first upgrade"
assert repo.read_bytes() == opt_out
assert Path("/etc/pki/rpm-gpg/RPM-GPG-KEY-amplefile").read_bytes() == (proof / "downloads/old-key").read_bytes()
assert cli_link.resolve() == Path(f"/opt/AmpleFile/releases/{initial}/amplefile")
assert cli("version")["version"] == initial.rsplit("-", 1)[0]
print("DNF preserved the opt-out, public key, one launcher and CLI", flush=True)

(session := profile / "native-window").mkdir(exist_ok=True)
(session / "tour-done.json").write_text("true\n")
with walk["private_accessibility"](walk["portal_frontend"]()), process("openbox"):
    with process(desktop, folder) as app:
        see("Released Connected Folder")
        def inherited_chat():
            result = cli("chat", "status", "--connected-folder", folder_id,
                         "--conversation", chat)["conversation"]
            return result["id"] == chat and result["title"] == "Chat written by Linux 0.4.1"
        eventually("the default profile opens the release-written Chat", inherited_chat, timeout=25)
        print("Rust opened the Chat in the released profile without a profile override", flush=True)
        about()
        see("Updates are not available in this build.")
        see(f"Version {initial.rsplit('-', 1)[0]}")
        file_manager()
        see("AmpleFile is answering.")
        assert command("xdg-mime", "query", "default", "inode/directory").stdout.strip() == "amplefile-desktop.desktop"
        quit_app(app)

    # Preserve the release-written service format and simulate a former copy at a different path.
    service.write_text(service.read_text().replace(released_desktop, "/previous/amplefile-desktop"))
    repo.write_bytes(entry)
    with process(desktop, folder) as app:
        file_manager()
        see("Set up for another copy of AmpleFile (/previous/amplefile-desktop). Turn this on to use this copy.")
        group = named("Show Files from Other Apps", "panel")
        activate(named("Turn On", "button", group))
        see("AmpleFile is answering.")
        assert released_desktop in service.read_text()
        activate(named("Close Settings", "button"))
        bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        bus.call_sync("org.freedesktop.FileManager1", "/org/freedesktop/FileManager1",
                      "org.freedesktop.FileManager1", "ShowItems",
                      GLib.Variant("(ass)", ([selected_file.as_uri()], "")),
                      None, Gio.DBusCallFlags.NONE, 5000, None)
        def file_selected():
            node = element(selected_file.name)
            while node is not None:
                if walk["has_state"](node, walk["at"].STATE_SELECTED):
                    return True
                node = node.parent
            return False
        eventually("FileManager1 selected the requested file",
                   file_selected)
        print("Show Files repointed the 0.4.1 registration and selected the requested file", flush=True)

        about()
        see("AmpleFile updates arrive with your system's software updates.")
        engine_session = profile / "native-host/session"
        before = eventually("initial Engine session", engine_session.read_bytes, timeout=25)
        upgrade(replacement)
        rejected = command(cli_path, "chat", "send", "--connected-folder", folder_id, "--conversation", chat,
                           "--message", "A turn after the RPM swap", "--harness", "pi", "--json", check=False)
        assert rejected.returncode and "Restart AmpleFile to use the update." in rejected.stdout + rejected.stderr, rejected
        assert engine_session.read_bytes() == before
        version = replacement.rsplit("-", 1)[0]
        see(f"AmpleFile {version} was installed. Restart AmpleFile to use it.")
        activate(see("Restart to Update", "button"))
        dialog = named("Restart AmpleFile to Update?", "dialog")
        activate(named("Cancel", "button", dialog))
        activate(named("Close Settings", "button"))
        see(f"AmpleFile {version} was installed. Restart to Update is at the bottom of the sidebar.", "status bar")
        activate(see(f"Restart to Update: AmpleFile {version}", "button"))
        activate(named("Restart", "button", named("Restart AmpleFile to Update?", "dialog")))
        eventually("Engine session retired after confirming restart",
                   lambda: engine_session.read_bytes() != before, timeout=40)
        assert Path(f"/proc/{app.pid}/exe").resolve() == Path(
            f"/opt/AmpleFile/releases/{replacement}/amplefile-desktop"
        )
        assert cli("version")["version"] == version
        see("Released Connected Folder")
        about()
        see(f"Version {version}")
        quit_app(app)
print("DNF replacement refused the turn and announced a shared restart into the new RPM", flush=True)
