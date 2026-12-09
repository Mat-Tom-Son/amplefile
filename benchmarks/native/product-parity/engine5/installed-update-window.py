"""Replace the preview in a private install prefix and exercise both restart controls."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import sys
import time
import uuid
from contextlib import contextmanager

import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib

work, repo = map(Path, sys.argv[1:])
sys.path.insert(0, str(repo / "benchmarks/native/product-parity/settings"))
from x11 import capture, front, keys, wait_window, windows

package = Path("/opt/amplefile-native-local")
built = repo / "target/debug"
profile = work / "state"
folder = work / "Reports"
folder.mkdir()
settings = profile / "native-window"
settings.mkdir()
(settings / "tour-done.json").write_text("true")
cargo = (repo / "Cargo.toml").read_text()
version = next(line.split('"')[1] for line in cargo.splitlines() if line.startswith("version ="))
major, minor, patch = (int(chunk) for chunk in version.split("."))
downgrade = (f"{major}.{minor}.{patch - 1}" if patch else
             f"{major}.{minor - 1}.99" if minor else f"{major - 1}.99.99")
desktop = package / "amplefile-desktop"

for name in ("amplefile-desktop", "amplefile-engine", "amplefile"):
    shutil.copy2(built / name, package / name)

def package_file(path):
    with path.open("rb") as image:
        return {"bytes": path.stat().st_size, "sha256": hashlib.file_digest(image, "sha256").hexdigest()}


manifest = dict(version=1, packageName="amplefile-native-local",
                appId="com.amplefile.desktop.rust-development",
                applicationVersion=version,
                files={name: package_file(package / name)
                       for name in ("amplefile-desktop", "amplefile-engine")})


def write_manifest():
    temporary = package / "new-manifest.json"
    temporary.write_text(json.dumps(manifest))
    temporary.replace(package / "installed-update.json")


def install(replacement_version):
    staged = package / "new-desktop"
    shutil.copy2(built / desktop.name, staged)
    with staged.open("ab") as image:
        image.write(f"\nreplacement package {replacement_version}\n".encode())
    staged.replace(desktop)
    manifest["files"][desktop.name] = package_file(desktop)
    manifest["applicationVersion"] = replacement_version
    write_manifest()


def cli(*args):
    result = subprocess.run([package / "amplefile", *args, "--json"],
                            cwd=work, text=True, capture_output=True, timeout=15)
    assert result.returncode == 0, result.stdout + result.stderr
    return json.loads(result.stdout)["data"]


def activate(role, name, action="--activate"):
    subprocess.run([sys.executable, repo / "benchmarks/native/window/activate-control.py",
                    action, role, name], check=True, timeout=15)


def accessible_text():
    names = []
    queue = [Atspi.get_desktop(0)]
    while queue:
        node = queue.pop()
        if node is not None:
            try:
                names.append(node.get_name() or "")
                queue.extend(node.get_child_at_index(i) for i in range(node.get_child_count()))
            except GLib.Error:
                pass
    return names


def until(check, description, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(.1)
    raise AssertionError(description)


def token():
    session = profile / "native-host/session"
    try:
        return session.read_text()
    except FileNotFoundError:
        return ""


def host_request(method, params=None):
    host = profile / "native-host"
    endpoint = Path(os.fsdecode((host / "socket-path").read_bytes()))
    command = {"method": method}
    if params is not None:
        command["params"] = params
    payload = json.dumps({"version": 1, "token": token(), "command": command}).encode()
    with socket.socket(socket.AF_UNIX) as connection:
        connection.settimeout(5)
        fd = os.open(endpoint.parent, os.O_DIRECTORY | os.O_NOFOLLOW)
        try:
            connection.connect(f"/proc/self/fd/{fd}/{endpoint.name}")
        finally:
            os.close(fd)
        connection.sendall(len(payload).to_bytes(4, "big") + payload)
        with connection.makefile("rb") as reply:
            response = json.loads(reply.read(int.from_bytes(reply.read(4), "big")))
    assert "Value" in response, response
    return response["Value"]


def agent_turn(task):
    return next(turn for turn in host_request("list_agent") if turn["request"]["id"] == task)


@contextmanager
def paused_engine():
    command = [os.fsencode(package / "amplefile-engine"), b"--desktop-state-root", os.fsencode(profile)]
    matches = []
    for entry in Path("/proc").glob("[0-9]*/cmdline"):
        try:
            if entry.read_bytes().split(b"\0")[:-1] == command:
                matches.append(int(entry.parent.name))
        except OSError:
            continue
    [pid] = matches
    fd = os.pidfd_open(pid)
    try:
        signal.pidfd_send_signal(fd, signal.SIGSTOP)
        try:
            yield
        finally:
            signal.pidfd_send_signal(fd, signal.SIGCONT)
    finally:
        os.close(fd)


def shown_warning():
    return next((line for line in accessible_text()
                 if line.startswith("Your system's software updates already installed")), None)


def stop(app):
    # Ask the real desktop to quit and retire its detached Engine before tearing
    # down the display. The sandbox also terminates its children on failure.
    try:
        subprocess.run([package / "amplefile-desktop", "--quit"], timeout=15)
        app.wait(timeout=10)
    finally:
        if app.poll() is None:
            os.killpg(app.pid, signal.SIGTERM)
            try:
                app.wait(timeout=6)
            except subprocess.TimeoutExpired:
                os.killpg(app.pid, signal.SIGKILL)
                app.wait()


write_manifest()
log_path = work / "desktop.log"
with log_path.open("w") as log:
    app = subprocess.Popen([desktop, folder], start_new_session=True,
                           stdout=log, stderr=subprocess.STDOUT)
    try:
        window = wait_window("AmpleFile")
        front(window, resize=True)
        session_before = until(token, "The Engine never started")
        identifier = cli("connected-folders", "register", "--path", str(folder))["connectedFolder"]["id"]
        scope = ("--connected-folder", identifier)
        model = ("--harness", "pi", "--model", "fixture/chat-fixture")
        worker = cli("chat", "send", *scope, "--new", *model, "--message", "fixture waiting")
        agent = cli("agent", "send", "--new", *model, "--message", "seed compaction")
        until(lambda: cli("agent", "status", "--task", agent["taskId"])["waitState"] == "settled",
              "The Agent seed turn did not settle")
        peer = work / "home/peer"
        calls = peer / "calls.jsonl"
        pause_compact = peer / "pause-compact"
        pause_compact.touch()
        compact_task = str(uuid.uuid4())
        compact = host_request("compact_chat", {"id": compact_task, "scope": None,
                                                "chat": agent["conversationId"]})
        assert compact["compaction"] and compact["status"] == "running", compact
        until(lambda: (peer / "compact-entered").exists() and "fixture waiting" in calls.read_text(),
              "The Worker turn and Agent compaction must both be active")

        install(version)
        activate("push button", f"Restart to Update: AmpleFile {version}", "--wait")
        keys("Control_L+comma")
        activate("page tab", "About")
        same_version_copy = "AmpleFile was updated. Restart AmpleFile to use the update."
        until(lambda: same_version_copy in accessible_text(), "About did not show the same-version copy")
        capture(window, "same-version-about")
        activate("push button", "Restart to Update")
        warning = until(shown_warning, "About did not open the restart warning")
        assert warning == (
            f"Your system's software updates already installed version {version}. "
            "AmpleFile quits and opens again on its own to use it. "
            "1 Worker Chat is working (Reports), and the AmpleFile Agent is working. "
            "Restarting stops this work, and it is not run again. Queued messages are dropped."
        ), warning
        capture(window, "native-restart-confirmation")
        keys("Escape")
        until(lambda: same_version_copy in accessible_text(), "Cancel did not return to About")
        assert token() == session_before
        assert agent_turn(compact_task)["status"] == "running"

        activate("push button", "Restart to Update")
        until(shown_warning, "About did not reopen the restart warning")
        with paused_engine():
            activate("push button", "Restart")
            until(lambda: "Restarting AmpleFile..." in accessible_text(), "About did not show restart progress")
            capture(window, "restarting-about")
            keys("Escape")
            activate("push button", "Restarting to Update", "--wait")
            capture(window, "restarting-sidebar")
            assert Path(f"/proc/{app.pid}/exe").stat().st_ino != desktop.stat().st_ino
            pause_compact.unlink()
        until(lambda: token() and token() != session_before, "The Engine session did not retire and relaunch", 40)
        assert Path(f"/proc/{app.pid}/exe").stat().st_ino == desktop.stat().st_ino
        # The isolated display has no window manager to focus the new window.
        front(wait_window("AmpleFile"), resize=True)
        result = cli("chat", "status", *scope, "--task", worker["taskId"])
        assert result["waitState"] == "settled", result
        assert agent_turn(compact_task)["status"] != "running"
        assert calls.read_text().count("fixture waiting") == 1, "An interrupted prompt was replayed"
        print(warning)
        print("PASS Same-version About copy, Agent compaction in the confirmation, both restart indicators, and a clean relaunch.")

        install(downgrade)
        activate("push button", f"Restart to Update: AmpleFile {downgrade}")
        until(lambda: (shown_warning() or "").startswith(
            f"Your system's software updates already installed version {downgrade}."),
            "Sidebar did not offer the replacement with a lower version")
        with paused_engine():
            activate("push button", "Restart")
            until(lambda: "could not shut down cleanly before restarting" in log_path.read_text(),
                  "The unresponsive Engine did not trigger the shutdown error", 40)
            until(lambda: Path(f"/proc/{app.pid}/exe").stat().st_ino == desktop.stat().st_ino,
                  "The desktop did not exec the replacement after the Engine timed out")
        until(lambda: any("AmpleFile" in title for _, title in windows()),
              "The replacement desktop did not open after the shutdown error", 30)
        print("PASS Sidebar offered a downgrade and the desktop reopened after a 30-second Engine shutdown timeout.")
    finally:
        stop(app)
