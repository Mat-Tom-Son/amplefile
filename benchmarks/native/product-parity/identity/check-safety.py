#!/usr/bin/env python3
"""Exercise released Rust executables and Chromium's actual profile lock."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

bins, electron, scratch, evidence = (Path(value).resolve() for value in sys.argv[1:])
assert os.environ["DISPLAY"] and os.environ["DBUS_SESSION_BUS_ADDRESS"]
assert os.environ["GVFS_DISABLE_FUSE"] == "1"
assert Path(os.environ["HOME"]).resolve().is_relative_to(scratch)
assert Path(os.environ["XDG_CONFIG_HOME"]).resolve().is_relative_to(scratch)
environment = {name: value for name, value in os.environ.items()
               if not name.startswith("AMPLEFILE_") and name not in ("APPDIR", "APPIMAGE", "ARGV0")}


def run(args, extra=None):
    return subprocess.run(args, env=environment | (extra or {}), cwd=scratch,
                          text=True, capture_output=True, timeout=15)


def wait_for(check):
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.05)
    raise AssertionError("The private process did not acquire the profile")


@contextmanager
def background(args, extra):
    with (scratch / "process.log").open("a") as log:
        process = subprocess.Popen(args, env=environment | extra, cwd=scratch,
                                   stdout=log, stderr=log)
        try:
            yield process
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


def denied(result):
    assert result.returncode != 0, result.stdout
    assert "AMPLEFILE_DESKTOP_STATE_DIR" in result.stderr, result.stderr


cli_args = ["connected-folders", "list"]
denied(run([bins / "amplefile", *cli_args]))
denied(run([bins / "amplefile-desktop", "--quit"]))
assert not (Path(environment["XDG_CONFIG_HOME"]) / "AmpleFile").exists()

# An unpacked AppImage layout and its environment do not grant access.
fake_mount = scratch / ".mount_AmpleFile_fixture"
fake_cli = fake_mount / "opt/AmpleFile/amplefile"
fake_cli.parent.mkdir(parents=True)
shutil.copy2(bins / "amplefile", fake_cli)
fake_image = scratch / "fixture.AppImage"
fake_image.write_bytes(b"\x7fELF\0\0\0\0AI\x02")
denied(run([fake_cli, *cli_args], {"APPDIR": str(fake_mount), "APPIMAGE": str(fake_image)}))

state = scratch / "profile"
selected = {"AMPLEFILE_DESKTOP_STATE_DIR": str(state)}
assert run([bins / "amplefile", *cli_args], selected).returncode == 0
assert run([bins / "amplefile", *cli_args], {"AMPLEFILE_CLI_STATE_DIR": str(state)}).returncode == 0

app = scratch / "electron-fixture"
app.mkdir()
(app / "package.json").write_text(json.dumps({"name": "amplefile-desktop", "main": "main.cjs"}))
(app / "main.cjs").write_text("""
const { app } = require('electron');
const fs = require('node:fs');
app.setPath('userData', process.env.AMPLEFILE_DESKTOP_STATE_DIR);
if (!app.requestSingleInstanceLock()) app.exit(42);
else app.whenReady().then(() => fs.writeFileSync(process.env.FIXTURE_READY, 'ready'));
""")
electron_args = [electron, "--ozone-platform=x11", "--disable-gpu", app]
ready = scratch / "electron-ready"
engine = [bins / "amplefile-engine", "--state-root", state]
lock = state / "SingletonLock"
with background(electron_args, selected | {"FIXTURE_READY": str(ready)}) as old:
    wait_for(ready.is_file)
    assert os.readlink(lock).endswith(f"-{old.pid}")
    blocked = run(engine, selected)
    assert blocked.returncode != 0 and "using this profile" in blocked.stderr, blocked.stderr
    assert not (state / "native-host/session").exists()
    assert old.poll() is None

ready.unlink()
with background(engine, selected) as host:
    wait_for((state / "native-host/session").is_file)
    assert os.readlink(lock).endswith(f"-{host.pid}")
    refused = run(electron_args, selected | {"FIXTURE_READY": str(ready)})
    assert refused.returncode == 42, (refused.stdout, refused.stderr)
    assert not ready.exists()
    assert os.readlink(lock).endswith(f"-{host.pid}")
    assert host.poll() is None

assert all(not os.path.lexists(state / name)
           for name in ("SingletonLock", "SingletonSocket", "SingletonCookie"))
with background(electron_args, selected | {"FIXTURE_READY": str(ready)}) as old:
    wait_for(ready.is_file)
    assert os.readlink(lock).endswith(f"-{old.pid}")

evidence.write_text(json.dumps({"checks": [
    "loose release desktop and CLI refused without touching the default profile",
    "unpacked AppImage environment refused", "explicit desktop and CLI profile overrides admitted",
    "Engine refused the live Chromium owner", "Chromium exited while the Engine owned the profile",
    "Chromium reopened after the Engine released all singleton entries",
]}, indent=2) + "\n")
