#!/usr/bin/env python3
"""Replay signed upgrade, detached Engine restart and downgrade in the Fedora container."""
import json
import os
from pathlib import Path
from pwd import getpwnam
import runpy
import shutil
import subprocess
import tempfile

assert Path("/run/.containerenv").is_file()
assert os.environ["GVFS_DISABLE_FUSE"] == "1"
assert os.environ["DISPLAY"] and os.environ["DBUS_SESSION_BUS_ADDRESS"]
home = Path(os.environ["HOME"])
assert home.is_relative_to("/tmp")
proof = Path("/proof")
published = proof / "downloads/AmpleFile-0.4.1-1-linux-x86_64.rpm"
desktop = "/usr/bin/amplefile-desktop"
cli_path = "/usr/bin/amplefile"
initial, replacement = "0.4.5", "0.4.6"
profile = Path(os.environ["XDG_CONFIG_HOME"]) / "AmpleFile"
session = profile / "native-host/session"
repo = Path("/etc/yum.repos.d/amplefile.repo")
folder = home / "Upgrade Proof"


def command(*args, check=True):
    result = subprocess.run(args, text=True, capture_output=True, timeout=60)
    if result.returncode and check:
        raise RuntimeError(f"{args[0]} exited {result.returncode}\n{result.stdout}{result.stderr}")
    return result


def cli(*args):
    data = json.loads(command(cli_path, *args, "--json").stdout)
    assert data["ok"], data
    return data["data"]


def transaction(*args):
    subprocess.run(["dnf", "-y", *args], check=True, timeout=180)


def upgrade(version, *, check=True):
    repo_path = Path("/etc/yum.repos.d/takeover-review.repo")
    repo_path.write_text(
        "[takeover-review]\nname=Takeover release review\n"
        f"baseurl=file://{proof}/review/repository/{version}-1\n"
        f"gpgkey=file://{proof}/review/repository/public.asc\n"
        "gpgcheck=1\nrepo_gpgcheck=1\nenabled=0\n"
    )
    arguments = ("--refresh", "--repo=takeover-review", "upgrade", "amplefile-desktop")
    if not check:
        return command("dnf", "-y", *arguments, check=False)
    transaction(*arguments)
    assert command("rpm", "-q", "--qf", "%{VERSION}-%{RELEASE}", "amplefile-desktop").stdout == f"{version}-1"
    assert Path(cli_path).readlink() == Path("/opt/AmpleFile/amplefile")
    assert cli("version")["version"] == version


def legacy_cli(label):
    assert command("rpm", "-q", "--qf", "%{VERSION}-%{RELEASE}", "amplefile-desktop").stdout == "0.4.1-1"
    assert Path(cli_path).readlink() == Path("/opt/AmpleFile/bin/amplefile")
    with tempfile.TemporaryDirectory(prefix="takeover-legacy-", dir="/tmp") as work:
        scratch = Path(work)
        user = getpwnam("nobody")
        os.chown(scratch, user.pw_uid, user.pw_gid)
        env = ["PATH=/usr/bin:/bin", "GVFS_DISABLE_FUSE=1", "GIO_USE_VFS=local",
               "AMPLEFILE_CLI_TIMEOUT_MS=15000", "AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1"]
        for variable, leaf in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                               ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "runtime")):
            path = scratch / leaf
            path.mkdir(mode=0o700)
            os.chown(path, user.pw_uid, user.pw_gid)
            env.append(f"{variable}={path}")
        response = command("runuser", "-u", "nobody", "--", "env", "-i", *env, "dbus-run-session", "--",
                           "xvfb-run", "-a", "amplefile", "version", "--json")
    assert json.loads(response.stdout)["data"]["version"] == "0.4.1", response
    print(f"{label} returned version 0.4.1 through the published CLI link", flush=True)


walk = runpy.run_path(str(proof / "benchmarks/native/accessibility/parity.py"))
activate, named, eventually, tree, process = (
    walk[key] for key in ("activate", "named", "eventually", "tree", "process")
)


def about():
    if not any(node.name == "About" and node.getRoleName() == "page tab" for node in tree()):
        activate(named("Settings", "button"))
    activate(named("About", "page tab"))


def announcement(label):
    return eventually(label, lambda: next((n for n in tree() if n.name == label), None), timeout=25)


def engine(version):
    name = f"/opt/AmpleFile/releases/{version}-1/amplefile-engine".encode()
    for entry in Path("/proc").iterdir():
        if not entry.name.isdecimal():
            continue
        try:
            args = (entry / "cmdline").read_bytes().split(b"\0")
        except (PermissionError, ProcessLookupError, FileNotFoundError):
            continue
        if args[0] == name and os.fsencode(profile) in args:
            return int(entry.name)
    return None


command("rpm", "-K", published)
legacy_cli("Baseline")
alias = Path(cli_path)
released_link = alias.readlink()
alias.unlink()
alias.symlink_to("/usr/bin/true")
try:
    refused = upgrade(initial, check=False)
    assert refused.returncode and "belongs to another installation" in refused.stdout + refused.stderr, refused
    assert alias.readlink() == Path("/usr/bin/true")
    assert command("rpm", "-q", "--qf", "%{VERSION}-%{RELEASE}", "amplefile-desktop").stdout == "0.4.1-1"
finally:
    alias.unlink()
    alias.symlink_to(released_link)
print("RPM preinstall refused an unrelated CLI link and left 0.4.1 installed", flush=True)
upgrade(initial)
print(f"Signed DNF upgrade to {initial}-1 passed", flush=True)
entry = repo.read_text().replace("enabled=1\n", "enabled=0\n")
assert "enabled=0\n" in entry
repo.write_text(entry)
folder.mkdir()
window_state = profile / "native-window"
window_state.mkdir(parents=True)
(window_state / "tour-done.json").write_text("true\n")
provider = profile / "engine/userdata"
provider.mkdir(parents=True)
fixture = home / "pi-proof"
shutil.copyfile(proof / "review/upgrade-worker.py", fixture)
fixture.chmod(0o700)
(provider / "settings.json").write_text(json.dumps({
    "providerInstances": {"pi": {"enabled": True, "config": {"binaryPath": str(fixture)}}}
}))

with walk["private_accessibility"](walk["portal_frontend"]()), process("openbox"):
    with process(desktop, folder) as first:
        about()
        announcement(f"Version {initial}")
        announcement("Updates are not available in this build.")
        activate(named("Close Settings", "button"))
        before = eventually("first Engine session", session.read_bytes, timeout=25)
        old_pid = eventually("first Engine process", lambda: engine(initial), timeout=25)
        registration = cli("connected-folders", "register", "--path", folder)
        folder_id = registration["connectedFolder"]["id"]
        scope = ["--connected-folder", folder_id]
        turn = cli("chat", "send", *scope, "--new", "--harness", "pi", "--model", "fixture/small",
                   "--message", "Use the installed CLI after the package replacement.")
        eventually("accepted turn reached its external harness", lambda: (folder / "worker-accepted").is_file())
        upgrade(replacement)
        assert not Path(f"/opt/AmpleFile/releases/{initial}-1").exists()
        assert repo.read_text() == entry
        assert session.read_bytes() == before
        label = f"AmpleFile {replacement} was installed. Restart AmpleFile to use it."
        about()
        announcement(label)
        print("Old window offered Restart to Update with its repository disabled", flush=True)
        activate(named("Close Settings", "button"))
        command("xdotool", "key", "ctrl+shift+w")
        assert first.wait(timeout=25) == 0
        assert engine(initial) == old_pid and session.read_bytes() == before

    with process(desktop, folder) as second:
        about()
        announcement("AmpleFile was updated. Restart AmpleFile to use the update.")
        assert engine(initial) == old_pid and session.read_bytes() == before and not engine(replacement)
        print("Fresh desktop detected the live old Engine and offered Restart to Update", flush=True)
        blocked = command(cli_path, "chat", "send", *scope, "--new", "--message", "Rejected after replacement",
                          "--harness", "pi", "--json", check=False)
        assert blocked.returncode and "Restart AmpleFile to use the update." in blocked.stdout + blocked.stderr, blocked
        (folder / "worker-continue").touch()
        helper = json.loads(eventually("accepted Worker launched the pinned CLI",
                                       lambda: (folder / "helper-version.json").read_text()))
        helper_path = Path(helper["executable"])
        assert helper_path.parent.parent == profile / "engine" and helper_path.is_file(), helper
        assert helper["result"]["ok"] and helper["result"]["data"]["version"] == initial, helper
        print(f"Accepted Worker launched the pinned {initial} CLI after RPM removed its release folder", flush=True)
        result = command("env", f"AMPLEFILE_CLI_STATE_DIR={profile}", helper_path, "chat", "wait",
                         *scope, "--task", turn["taskId"], "--json")
        assert "CLI helper ran." in result.stdout, result
        activate(named("Restart to Update", "button"))
        activate(named("Restart", "button", named("Restart AmpleFile to Update?", "dialog")))
        eventually("new Engine session", lambda: session.read_bytes() != before and engine(replacement), timeout=40)
        eventually("old Engine retired", lambda: engine(initial) is None)
        about()
        announcement(f"Version {replacement}")
        assert cli("chat", "status", *scope, "--task", turn["taskId"])["task"]["state"] == "succeeded"
        command(desktop, "--quit")
        assert second.wait(timeout=40) == 0
        print(f"Restart settled the old Engine; the {replacement} CLI read the completed turn from the new session", flush=True)

transaction("--disablerepo=*", "--setopt=localpkg_gpgcheck=1", "downgrade", published)
legacy_cli("Downgrade")
upgrade(replacement)
print(f"Second signed upgrade to {replacement}-1 returned the installed Rust CLI", flush=True)
