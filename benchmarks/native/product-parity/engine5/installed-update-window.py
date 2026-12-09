"""Replace the preview in a private install prefix and exercise both restart controls."""

import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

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
upgrade = f"{major}.{minor}.{patch + 1}"

for name in ("amplefile-desktop", "amplefile-engine", "amplefile"):
    shutil.copy2(built / name, package / name)

manifest = dict(version=1, packageName="amplefile-native-local",
                appId="com.amplefile.desktop.rust-development",
                applicationVersion=version, files={
                    name: {"bytes": (package / name).stat().st_size}
                    for name in ("amplefile-desktop", "amplefile-engine")
                })


def write_manifest():
    temporary = package / "new-manifest.json"
    temporary.write_text(json.dumps(manifest))
    temporary.replace(package / "installed-update.json")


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
with (work / "desktop.log").open("w") as log:
    app = subprocess.Popen([package / "amplefile-desktop", folder], start_new_session=True,
                           stdout=log, stderr=subprocess.STDOUT)
    try:
        window = wait_window("AmpleFile")
        front(window, resize=True)
        session_before = until(token, "The Engine never started")
        identifier = cli("connected-folders", "register", "--path", str(folder))["connectedFolder"]["id"]
        scope = ("--connected-folder", identifier)
        model = ("--harness", "pi", "--model", "fixture/chat-fixture")
        worker = cli("chat", "send", *scope, "--new", *model, "--message", "fixture waiting")
        agent = cli("agent", "send", "--new", *model, "--message", "fixture waiting")
        peer = work / "home/peer/calls.jsonl"
        until(lambda: peer.exists() and peer.read_text().count("fixture waiting") >= 2,
              "Both Workers must be active in their protocol peer")

        newer = package / "new-desktop"
        shutil.copy2(built / "amplefile-desktop", newer)
        newer.replace(package / "amplefile-desktop")
        manifest["applicationVersion"] = upgrade
        write_manifest()

        activate("push button", f"Restart to Update: AmpleFile {upgrade}", "--wait")
        keys("Control_L+comma")
        activate("page tab", "About")
        activate("push button", "Restart to Update")
        warning = until(shown_warning, "About did not open the restart warning")
        assert warning == (
            f"Your system's software updates already installed version {upgrade}. "
            "AmpleFile quits and opens again on its own to use it. "
            "1 Worker Chat is working (Reports), and the AmpleFile Agent is working. "
            "Restarting stops this work, and it is not run again. Queued messages are dropped."
        ), warning
        capture(window, "native-restart-confirmation")
        keys("Escape", "Escape")
        assert token() == session_before

        activate("push button", f"Restart to Update: AmpleFile {upgrade}")
        until(shown_warning, "Sidebar did not open the restart warning")
        activate("push button", "Restart")
        until(lambda: token() and token() != session_before, "The Engine session did not retire and relaunch", 40)
        assert Path(f"/proc/{app.pid}/exe").stat().st_ino == (package / "amplefile-desktop").stat().st_ino
        # X11 can reuse a client slot and its window ID across exec.
        until(lambda: any("AmpleFile" in title for _, title in windows()),
              "The replacement desktop did not open")
        for kind, args, record in (("chat", scope, worker), ("agent", (), agent)):
            result = cli(kind, "status", *args, "--task", record["taskId"])
            assert result["waitState"] == "settled", result
        assert peer.read_text().count("fixture waiting") == 2, "An interrupted prompt was replayed"
        print(warning)
        print("PASS About and sidebar confirm, Cancel keeps work alive, and Restart settles work and opens the new preview inode.")
    finally:
        stop(app)
