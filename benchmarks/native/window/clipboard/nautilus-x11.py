#!/usr/bin/env python3
"""Round-trip files between two real file windows under private X11, D-Bus and HOME."""

import argparse
import ast
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def wait(callback, label, timeout=12):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        result = callback()
        if result:
            return result
        time.sleep(0.06)
    raise RuntimeError("Timed out waiting for " + label)


@contextmanager
def accessibility_bus():
    launcher = subprocess.Popen([
        "/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1",
    ])
    registry = None
    try:
        subprocess.run(["gdbus", "wait", "--session", "--timeout", "5", "org.a11y.Bus"],
                       check=True)
        (address,) = ast.literal_eval(subprocess.check_output([
            "gdbus", "call", "--session", "--dest", "org.a11y.Bus",
            "--object-path", "/org/a11y/bus", "--method", "org.a11y.Bus.GetAddress",
        ], text=True, timeout=5))
        os.environ["AT_SPI_BUS_ADDRESS"] = address
        registry = subprocess.Popen(["/usr/libexec/at-spi2-registryd"])
        subprocess.run(["gdbus", "wait", "--address", address, "--timeout", "5",
                        "org.a11y.atspi.Registry"], check=True)
        yield
    finally:
        for service in (registry, launcher):
            if service is not None:
                service.terminate()
                service.wait(timeout=5)


def run(desktop, root):
    import gi

    gi.require_version("Gdk", "3.0")
    gi.require_version("Gtk", "3.0")
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, Gdk, GLib, Gtk

    style = "application/x-kde-cutselection"
    gnome = "x-special/gnome-copied-files"
    home = Path(os.environ["HOME"])
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    prefs = state / "native-window"
    prefs.mkdir(parents=True)
    (prefs / "tour-done.json").write_text("true")
    source = home / "Outgoing"
    reverse = home / "Incoming"
    peer = home / "Peer destination"
    dest = home / "AmpleFile destination"
    for d in (source, reverse, peer, dest):
        d.mkdir(parents=True)
    a = "01 space #100% café.txt"
    b = "02 next.txt"
    c = "03 moved.txt"
    d = "From Nautilus #1%.txt"
    (dest / "Existing.txt").write_bytes(b"unchanged")
    for path, data in (
        (source / a, b"first"),
        (source / b, b"second"),
        (reverse / d, b"peer bytes"),
    ):
        path.write_bytes(data)
    log = (root / "apps.log").open("w")

    def xd(*args):
        p = subprocess.run(["xdotool", *map(str, args)], text=True, capture_output=True, timeout=5)
        return p.stdout.strip()

    def names():
        return [
            (wid, xd("getwindowname", wid))
            for wid in xd("search", "--onlyvisible", "--name", ".").splitlines()
        ]

    def title(name):
        return wait(
            lambda: next((i for i, n in names() if n == name or n.startswith(name + " —")), None),
            name,
        )

    def focus(w):
        subprocess.run(["xdotool", "windowactivate", "--sync", w], timeout=5, check=True)

    def keep_both():
        todo = [Atspi.get_desktop(0)]
        try:
            while todo:
                node = todo.pop()
                if node.get_role() == Atspi.Role.PUSH_BUTTON and node.get_name() == "Keep Both":
                    return node
                todo.extend(child for i in range(node.get_child_count())
                            if (child := node.get_child_at_index(i)) is not None)
        except GLib.Error:
            return None

    def confirm_conflict(window):
        focus(window)
        button = wait(keep_both, "Keep Both in the file window")
        assert button.get_action_iface().do_action(0)
        wait(lambda: not keep_both(), "closed conflict review")

    child = subprocess.Popen([desktop, source], stdout=log, stderr=log)
    clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
    selection_time = None

    def clipboard_acquired(_clipboard, event):
        nonlocal selection_time
        change = getattr(event, "owner_change", event)
        if change.reason == Gdk.OwnerChange.NEW_OWNER:
            selection_time = change.selection_time

    clipboard.connect("owner-change", clipboard_acquired)

    def text(fmt):
        if fmt == "TARGETS":
            _, atoms = clipboard.wait_for_targets()
            return " ".join(a.name() for a in (atoms or []))
        selection = clipboard.wait_for_contents(Gdk.Atom.intern(fmt, False))
        return (selection.get_data() or b"").decode("utf-8", errors="replace") if selection else ""

    def native(path, first=False):
        if not first:
            subprocess.run([desktop, path], stdout=log, stderr=log, timeout=4, check=True)
        w = title(path.name + " — AmpleFile")
        focus(w)
        xd("windowsize", w, 1280, 800)
        time.sleep(0.23)
        xd("mousemove", "--window", w, 330, 128, "click", "1")
        return w

    def files(path, select=False):
        subprocess.Popen(
            ["nautilus", "--select" if select else "--new-window", path], stdout=log, stderr=log
        )
        w = title((path.parent if select else path).name)
        focus(w)
        return w

    def publish(path, cut=False):
        w = files(path, select=True)
        operation = "cut" if cut else "copy"
        # Dispatch any pending ownership event before asking Nautilus to
        # acquire this selection. Recutting can publish the same URI bytes.
        text("TARGETS")
        before = selection_time

        def copied():
            # --select is delivered asynchronously, including when Files reuses
            # an existing window. Only a matching single-file payload is ready.
            focus(w)
            # In each fixture the named source is the first tile. Focus its
            # content view, since a reused Files window can focus its toolbar.
            xd("mousemove", "--window", w, 280, 130, "click", "1")
            xd("key", "ctrl+x" if cut else "ctrl+c")
            time.sleep(0.08)
            value = text(gnome).strip("\x00\r\n").splitlines()
            return selection_time != before and value == [operation, path.as_uri()]

        wait(copied, operation + " from Nautilus " + path.name)
        return w

    def paste(w):
        focus(w)
        xd("key", "ctrl+v")

    def paths_with_contents(directory, expected):
        return all(
            (directory / n).exists() and (directory / n).read_bytes() == value
            for n, value in expected.items()
        )

    results = {}
    try:
        n = native(source, first=True)
        xd("key", "ctrl+a", "ctrl+c")
        wait(lambda: text(gnome).startswith("copy\n"), "native Copy file MIME")
        assert text(style) == "0"
        targets = text("TARGETS")
        assert gnome in targets and "text/uri-list" in targets
        results["nativeOfferedFormats"] = [gnome, "text/uri-list", style]
        peer_window = files(peer)
        paste(peer_window)
        wait(
            lambda: paths_with_contents(peer, {a: b"first", b: b"second"}),
            "two exact bytes in Nautilus",
        )
        assert paths_with_contents(source, {a: b"first", b: b"second"})
        results["nativeToNautilusCopy"] = True
        (source / c).write_bytes(b"move me")
        publish(reverse / d)
        n = native(dest)
        paste(n)
        wait(
            lambda: paths_with_contents(dest, {d: b"peer bytes"}), "Nautilus copy in native folder"
        )
        assert (reverse / d).read_bytes() == b"peer bytes"
        results["nautilusToNativeCopy"] = True
        move_dest = home / "External cut destination"
        move_dest.mkdir()
        (move_dest / "Existing.txt").write_text("keep")
        publish(reverse / d, cut=True)
        n = native(move_dest)
        paste(n)
        wait(
            lambda: (
                paths_with_contents(move_dest, {d: b"peer bytes"}) and not (reverse / d).exists()
            ),
            "external cut moved once",
        )
        results["nautilusToNativeCut"] = True
        (reverse / d).write_bytes(b"new occupant")
        replay = home / "Replay destination"
        replay.mkdir()
        (replay / "Existing.txt").write_text("keep")
        n = native(replay)
        paste(n)
        time.sleep(0.5)
        assert (reverse / d).read_bytes() == b"new occupant" and not (replay / d).exists()
        results["repeatedExternalCutPreservedNewFile"] = True
        # Recutting the replacement explicitly is a new move.
        publish(reverse / d, cut=True)
        paste(n)
        wait(
            lambda: (
                paths_with_contents(replay, {d: b"new occupant"}) and not (reverse / d).exists()
            ),
            "recut replacement",
        )
        results["freshExternalCutMovedReplacement"] = True
        # Change the system clipboard while a conflict decision is visible.
        (reverse / d).write_bytes(b"conflict source")
        publish(reverse / d)
        n = native(dest)
        paste(n)
        wait(keep_both, "the initial copy conflict review")
        publish(peer / a)
        confirm_conflict(n)
        time.sleep(0.5)
        assert sorted(p.name for p in dest.iterdir()) == sorted(["Existing.txt", d])
        assert (dest / d).read_bytes() == b"peer bytes"
        results["changedClipboardRefusedConflictPaste"] = True
        # The source paths and on-disk inodes are identical on both offers.
        # A new acquisition after the review still invalidates that review.
        publish(reverse / d, cut=True)
        paste(n)
        wait(keep_both, "the initial cut conflict review")
        publish(reverse / d, cut=True)
        confirm_conflict(n)
        time.sleep(0.5)
        assert sorted(p.name for p in dest.iterdir()) == sorted(["Existing.txt", d])
        assert (reverse / d).read_bytes() == b"conflict source"
        results["recutSamePathRefusedEarlierConflictReview"] = True
        # The same offer is accepted when the person leaves it alone.
        paste(n)
        confirm_conflict(n)
        wait(
            lambda: (
                not (reverse / d).exists()
                and any(p.read_bytes() == b"conflict source" for p in dest.iterdir())
            ),
            "unchanged reviewed cut",
        )
        assert (dest / d).read_bytes() == b"peer bytes"
        results["unchangedCutConfirmedWithKeepBoth"] = True

        one = home / "One cut"
        one.mkdir()
        (one / c).write_bytes(b"move me")
        n = native(one)

        def cut_from_amplefile(path):
            text("TARGETS")
            before = selection_time
            xd("key", "ctrl+x")
            wait(lambda: text(gnome).strip("\x00\r\n").splitlines() == ["cut", path.as_uri()]
                 and selection_time != before, f"AmpleFile Cut for {path.name}")

        cut_from_amplefile(one / c)
        assert text(style) == "1"
        paste(peer_window)
        wait(
            lambda: paths_with_contents(peer, {c: b"move me"}) and not (one / c).exists(),
            "native cut moved in Files",
        )
        results["nativeToNautilusCut"] = True
        (one / c).write_bytes(b"renewed")
        n = native(one)
        cut_from_amplefile(one / c)
        held = one / "held-original"
        (one / c).rename(held)
        (one / c).write_bytes(b"replacement")
        n = native(dest)
        paste(n)
        time.sleep(0.55)
        assert (one / c).read_bytes() == b"replacement" and not (dest / c).exists()
        results["staleOwnCutPreservedNewFile"] = True
        # A second application's copied text can look exactly like a file URI.
        # Escape may cancel an old cut; it must preserve this newer clipboard.
        uri = (one / c).as_uri()
        clipboard.set_text(uri, -1)
        xd("key", "Escape")
        paste(n)
        until = time.monotonic() + 1
        while time.monotonic() < until:
            while Gtk.events_pending():
                Gtk.main_iteration_do(False)
            time.sleep(0.01)
        assert text("UTF8_STRING") == uri and not (dest / c).exists()
        assert (one / c).read_bytes() == b"replacement"
        results["plainUriRemainedTextAfterCancelAndPaste"] = True
        (root / "checks.json").write_text(json.dumps(results, indent=2) + "\n")
        print(json.dumps(results), flush=True)
    finally:
        (root / "last-window-titles.txt").write_text(str(names()))
        (root / "last-targets.txt").write_text(str(text("TARGETS")))
        subprocess.run(["import", "-window", "root", str(root / "last-window.png")])
        subprocess.run([desktop, "--quit"], stdout=log, stderr=log, timeout=5)
        child.wait(timeout=6)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("desktop", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--inner", action="store_true")
    a = p.parse_args()
    desktop = a.desktop.resolve(strict=True)
    root = a.output.resolve()
    if a.inner:
        assert Path(os.environ["HOME"]) == root / "home"
        with accessibility_bus():
            run(desktop, root)
        return
    root.mkdir()
    env = os.environ.copy()
    for k in (
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "AT_SPI_BUS_ADDRESS",
        "DBUS_SESSION_BUS_ADDRESS",
    ):
        env.pop(k, None)
    runtime = Path(tempfile.mkdtemp(prefix="amplefile-clipboard-", dir="/tmp"))
    env.update(
        HOME=str(root / "home"),
        XDG_DATA_HOME=str(root / "home/.local/share"),
        XDG_CONFIG_HOME=str(root / "home/.config"),
        XDG_CACHE_HOME=str(root / "home/.cache"),
        XDG_STATE_HOME=str(root / "home/.local/state"),
        XDG_RUNTIME_DIR=str(runtime),
        TMPDIR=str(runtime),
        XDG_SESSION_TYPE="x11",
        GDK_BACKEND="x11",
        GSETTINGS_BACKEND="memory",
        AMPLEFILE_DESKTOP_STATE_DIR=str(root / "state"),
        AMPLEFILE_CLI_STATE_DIR=str(root / "state"),
        AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1",
    )
    (root / "home").mkdir()
    wm = env.get("AMPLEFILE_PILOT_OPENBOX", "openbox")
    auto_display = (
        "-d"
        if "--auto-display" in subprocess.check_output(["xvfb-run", "--help"], text=True)
        else "-a"
    )
    try:
        subprocess.run(
            [
                "xvfb-run",
                auto_display,
                "-s",
                "-noreset -screen 0 1440x900x24",
                "dbus-run-session",
                "--",
                "sh",
                "-c",
                '"$1" --sm-disable >/dev/null 2>&1 & shift; sleep .3; exec "$@"',
                "sh",
                wm,
                sys.executable,
                __file__,
                str(desktop),
                str(root),
                "--inner",
            ],
            env=env,
            check=True,
        )
    finally:
        import shutil

        shutil.rmtree(runtime)


if __name__ == "__main__":
    main()
