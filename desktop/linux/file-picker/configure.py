#!/usr/bin/python3
"""Select the AmpleFile FileChooser while preserving the desktop's other portal choices."""
import argparse
import fcntl
import hashlib
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

NAME = "org.freedesktop.impl.portal.desktop.amplefile"
KEY = "org.freedesktop.impl.portal.FileChooser"
MISSING = "# AmpleFile added the following FileChooser preference.\n"
OWNED = "# Installed by AmpleFile\n"


def locations():
    config = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    data = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
    desktops = [d.lower() for d in os.environ.get("XDG_CURRENT_DESKTOP", "").split(":") if re.fullmatch(r"[\w-]+", d)]
    names = [d + "-portals.conf" for d in desktops] + ["portals.conf"]
    bases = [config, *map(Path, (os.environ.get("XDG_CONFIG_DIRS") or "/etc/xdg").split(":")), Path("/etc"), data,
             *map(Path, (os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share").split(":"))]
    candidates = [base / "xdg-desktop-portal" / name for base in bases for name in names]
    path = next((p for p in candidates[:len(names)] if p.is_file()), candidates[0])
    inherited = next((p for p in candidates[len(names):] if p.is_file()), None)
    return path, inherited, data


def preference(body, action):
    group = re.search(r"(?m)^\[preferred\][ \t]*\r?$", body)
    if not group:
        if action != "enable":
            return body, False
        body += ("\n" if body and not body.endswith("\n") else "") + "[preferred]\n"
        group = re.search(r"(?m)^\[preferred\]$", body)
    start = group.end()
    next_group = re.search(r"(?m)^\[", body[start:])
    end = start + next_group.start() if next_group else len(body)
    section = body[start:end]
    line = re.search(r"(?m)^(" + re.escape(KEY) + r"[ \t]*=[ \t]*)([^\r\n]*)", section)
    current = line.group(2) if line else ""
    on = current.split(";")[0].strip() == "amplefile"
    if action == "enable" and not on:
        if line:
            section = section[:line.start(2)] + "amplefile;" + section[line.start(2):]
        else:
            section = "\n" + MISSING + KEY + "=amplefile;\n" + section.removeprefix("\n")
    elif action == "disable" and on:
        own_line = MISSING + KEY + "=amplefile;\n"
        if own_line in section:
            section = section.replace(own_line, "", 1)
        else:
            section = section[:line.start(2)] + current.partition(";")[2] + section[line.end(2):]
    return body[:start] + section + body[end:], on


def atomic(path, content):
    path = path.resolve()
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=path.parent)
    try:
        with os.fdopen(fd, "w") as writer:
            writer.write(content)
        os.replace(tmp, path)
    finally:
        Path(tmp).unlink(missing_ok=True)


def stable_bundle(directory, data):
    """An AppImage mount ends when its window closes. Keep its chooser available."""
    files = [directory / name for name in ("configure.py", "portal.py", "model.py")]
    files.extend(sorted(path for path in (directory / "ui").rglob("*") if path.is_file()))
    digest = hashlib.sha256()
    for path in files:
        digest.update(str(path.relative_to(directory)).encode() + b"\0" + hashlib.sha256(path.read_bytes()).digest())
    root = data / "amplefile/file-picker"
    root.mkdir(parents=True, exist_ok=True)
    target = root / digest.hexdigest()
    if not target.exists():
        with tempfile.TemporaryDirectory(dir=root) as stage:
            copy = Path(stage) / "bundle"
            for path in files:
                dest = copy / path.relative_to(directory)
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, dest)
            copy.rename(target)
    return target


def configure(action):
    path, inherited, data = locations()
    default = inherited.read_text() if inherited else ""
    body = path.read_text() if path.exists() else default
    new, on = preference(body, action)
    if action == "status":
        print("on" if on else "off")
        return
    directory = Path(__file__).resolve().parent
    if action == "enable" and os.environ.get("APPIMAGE"):
        directory = stable_bundle(directory, data)
    files = {
        data / "dbus-1/services" / (NAME + ".service"):
            f"[D-BUS Service]\nName={NAME}\nExec=/usr/bin/python3 {shlex.quote(str(directory / 'portal.py'))}\n",
        data / "xdg-desktop-portal/portals/amplefile.portal":
            f"[portal]\nDBusName={NAME}\nInterfaces={KEY};\n",
    }
    if action == "enable":
        # Fail before routing any request to an incomplete installation.
        import portal  # requires the native GTK and WebKit typelib versions
        if not (directory / "ui/file-picker.html").is_file():
            raise RuntimeError("The AmpleFile picker interface has not been built.")
        for dest in files:
            if dest.exists() and not dest.read_text().startswith(OWNED):
                raise RuntimeError(f"Another installation owns {dest}.")
        for dest, text in files.items():
            atomic(dest, OWNED + text)
        subprocess.run(["gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
                        "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.ReloadConfig"],
                       check=True, stdout=subprocess.DEVNULL)
    if new != body:
        if not path.exists() and action == "enable":
            new = "# Copied by AmpleFile\n" + new
        if action == "disable" and new in ("# Copied by AmpleFile\n" + default, "# Copied by AmpleFile\n[preferred]\n" if not default else None) and not path.is_symlink():
            path.unlink()
        else:
            atomic(path, new)
    if action == "disable":
        for dest in files:
            if dest.exists() and dest.read_text().startswith(OWNED):
                dest.unlink()
    print("on" if action == "enable" else "off")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["enable", "disable", "status"])
    action = parser.parse_args().action
    try:
        if action == "status":
            configure(action)
        else:
            lock = Path(os.environ.get("XDG_RUNTIME_DIR") or Path.home() / ".cache") / "amplefile-picker.lock"
            lock.parent.mkdir(exist_ok=True, parents=True)
            with lock.open("a") as stream:
                fcntl.flock(stream, fcntl.LOCK_EX)
                configure(action)
    except Exception as error:
        sys.exit(str(error))
