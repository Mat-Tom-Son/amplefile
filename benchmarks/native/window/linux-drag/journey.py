#!/usr/bin/python3
"""Exercise file and link drag gestures between AmpleFile and a separate GTK app."""

import argparse
from contextlib import ExitStack
import ctypes as C
from pathlib import Path
import os
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "accessibility"))
import parity as at
sys.path.insert(0, str(at.ROOT / "benchmarks/native/product-parity/worker-chat"))
from x11 import Display



def pointer(x, y, kind="abs"):
    at.at.Registry.generateMouseEvent(x, y, kind)


def drag(source, destination, *, cancel=False, ready=None, over=None):
    x, y = source
    dx, dy = destination
    pointer(x, y)
    pointer(x, y, "b1p")
    try:
        time.sleep(.12)
        # Cross the toolkit drag threshold while still above the initiating row.
        for offset in (3, 12, 25):
            pointer(x + offset, y)
            time.sleep(.05)
        if ready is not None:
            at.eventually("the desktop owns XdndSelection", ready)
        for step in range(1, 11):
            pointer(x + 25 + (dx - x - 25) * step // 10, y + (dy - y) * step // 10)
            time.sleep(.035)
        time.sleep(.25)
        if over is not None:
            over()
        if cancel:
            at.key("Escape")
            time.sleep(.2)
    finally:
        pointer(dx, dy, "b1r")


def extents(node):
    return tuple(node.queryComponent().getExtents(at.at.DESKTOP_COORDS))


def left_side(node):
    x, y, width, height = extents(node)
    return x + min(42, width // 2), y + height // 2


def show_fixture(receipt, mode, *options, stderr=None):
    return at.process(sys.executable, str(Path(__file__).with_name("fixture.py")),
                      str(receipt), mode, *options, stdout=subprocess.PIPE, text=True, stderr=stderr)


def wait_for_fixture(fixture):
    assert fixture.stdout.readline().strip() == "ready"


def drag_selection_owner():
    xcb = C.CDLL("libX11.so.6")
    xcb.XOpenDisplay.argtypes = [C.c_char_p]
    xcb.XOpenDisplay.restype = C.c_void_p
    xcb.XInternAtom.argtypes = [C.c_void_p, C.c_char_p, C.c_int]
    xcb.XInternAtom.restype = C.c_ulong
    xcb.XGetSelectionOwner.argtypes = [C.c_void_p, C.c_ulong]
    xcb.XGetSelectionOwner.restype = C.c_ulong
    xcb.XCloseDisplay.argtypes = [C.c_void_p]
    display = xcb.XOpenDisplay(None)
    assert display
    try:
        return xcb.XGetSelectionOwner(display, xcb.XInternAtom(display, b"XdndSelection", 0))
    finally:
        xcb.XCloseDisplay(display)


def xdnd_flow_control(source, evidence):
    evidence.mkdir()
    peer = Path(__file__).with_name("xdnd-peer.py")
    with at.process(sys.executable, str(peer), str(evidence), stdout=subprocess.PIPE,
                    text=True) as fixture:
        wait_for_fixture(fixture)
        pointer(*source)
        pointer(*source, "b1p")
        try:
            pointer(source[0] + 24, source[1])
            at.eventually("the source owns the XDND selection", drag_selection_owner)
            offers = subprocess.check_output(
                ["xprop", "-id", str(drag_selection_owner()), "XdndActionList"], text=True)
            assert set(offers.split(" = ")[1].strip().split(", ")) == {"XdndActionCopy", "XdndActionLink"}
            first = (1190, 225)
            pointer(*first)
            positions = evidence / "positions"
            at.eventually("the X11 receiver gets a first position", positions.is_file)
            for x in (1210, 1230, 1250, 1270):
                pointer(x, 225)
                time.sleep(.045)
            assert positions.read_text().splitlines() == ["1190,225"]
            (evidence / "allow-status").touch()
            at.eventually("status releases the latest queued pointer position", lambda:
                          positions.read_text().splitlines() == ["1190,225", "1270,225"])
        finally:
            at.key("Escape")
            pointer(1270, 225, "b1r")
        at.eventually("cancelling a drag with status outstanding cleans up",
                      lambda: not drag_selection_owner())


def outbound(folder, receipt):
    names = ("File #1.txt", "Folder", "Link")
    with show_fixture(receipt, "receive") as fixture:
        wait_for_fixture(fixture)
        at.focus_window("AmpleFile", (980, 760))
        frame = at.named("AmpleFile", "frame")
        nodes = [at.named(name, "table row", frame) for name in names]
        source = left_side(nodes[0])
        pointer(*source, "b1c")
        with at.keycodes() as code, at.hold(code, ["Control_L"]):
            for node in nodes[1:]:
                pointer(*left_side(node), "b1c")
        at.eventually("three source files selected", lambda:
                      all(at.selected(at.named(name, "table row")) for name in names))
        # The first gesture traverses the receiving window and is cancelled.
        drag(source, (1280, 240), cancel=True, ready=drag_selection_owner)
        at.eventually("Escape releases the XDND selection", lambda: not drag_selection_owner())
        assert not list(receipt.iterdir()), "a cancelled drag was delivered"
        # The second gesture moves to an area with no receiving window.
        drag(source, (1050, 875), ready=drag_selection_owner)
        at.eventually("the refusal releases the XDND selection", lambda: not drag_selection_owner())
        assert not list(receipt.iterdir()), "a refused drag was delivered"
        # The next drag must still reach the target and expose every original URI.
        drag(source, (1280, 240), ready=drag_selection_owner)
        copied = receipt / "copy"
        at.eventually("the independent GTK recipient gets the copy", copied.is_file)
        expected = {(folder / name).as_uri() for name in names}
        assert set(copied.read_text().splitlines()) == expected, copied.read_bytes()
        at.eventually("the copy releases XdndSelection", lambda: not drag_selection_owner())
        copied.unlink()
        for modifier, action in [("Shift_L", "copy"), ("Alt_L", "link")]:
            with at.keycodes() as code, at.hold(code, [modifier]):
                drag(source, (1280, 240), ready=drag_selection_owner)
            output = receipt / action
            at.eventually(f"the independent GTK recipient gets the {action}", output.is_file)
            assert set(output.read_text().splitlines()) == expected
            at.eventually("the completed drop releases XdndSelection", lambda: not drag_selection_owner())
        assert (folder / names[0]).is_file()
        assert (folder / names[1]).is_dir()
        assert (folder / names[2]).is_symlink()
        assert not (receipt / "move").exists()
        # A new physical button press must leave the source ready to drag again.
        pointer(*source)
        pointer(*source, "b1p")
        try:
            pointer(source[0] + 24, source[1])
            at.eventually("the interrupted gesture acquired XdndSelection", drag_selection_owner)
            pointer(source[0] + 24, source[1], "b3p")
            at.eventually("another button press releases XdndSelection", lambda: not drag_selection_owner())
        finally:
            pointer(*source, "b3r")
            pointer(*source, "b1r")
        at.key("Escape")
        print("GTK received Copy and Link. Shift preserved the originals, and cancellation recovered.")
    xdnd_flow_control(source, receipt.parent / "xdnd-flow-control")


def external_app(folder, evidence, mode):
    expected = "File #1.txt"
    if mode == "chrome":
        target = evidence / "upload.html"
        target.write_text("""
<!doctype html><title>Upload Fixture</title>
<style>body{margin:0} input{width:100vw;height:100vh;box-sizing:border-box}</style>
<input type="file" multiple aria-label="Choose files">
<script>
const upload = document.querySelector('input');
upload.onchange = () => {
  document.title = 'Delivered ' + Array.from(upload.files, (file) => file.name).join(', ');
};
upload.ondragover = (event) => {
  event.preventDefault();
  document.title = 'Offered ' + Array.from(event.dataTransfer.types).join(', ');
};
upload.ondrop = (event) => {
  event.preventDefault();
  upload.files = event.dataTransfer.files;
  upload.onchange();
};
</script>
""")
        command = ["google-chrome", "--ozone-platform=x11", "--no-first-run", "--disable-gpu",
                   "--disable-sync", "--disable-background-networking",
                   "--password-store=basic", "--host-resolver-rules=MAP * ~NOTFOUND",
                   f"--user-data-dir={evidence / 'chrome'}", target.as_uri()]
        title = "Upload Fixture"
    else:
        target = evidence / "Nautilus Destination"
        target.mkdir()
        command = ["nautilus", "--new-window", str(target)]
        title = target.name
    if shutil.which(command[0]) is None:
        print(f"blocked: {command[0]} is unavailable", file=sys.stderr)
        sys.exit(77)

    display = Display()
    source_title = folder.name if mode == "nautilus" else "AmpleFile"
    source = at.focus_window(source_title, (900, 760))
    with ExitStack() as peer_scope:
        env = os.environ.copy()
        if mode == "chrome":
            # Chrome puts SingletonSocket under TMPDIR. Keep the fixture on
            # disk but give that Unix-domain socket a short path.
            alias_dir = Path(peer_scope.enter_context(TemporaryDirectory(dir="/tmp", prefix="afc-")))
            alias = alias_dir / "scratch"
            alias.symlink_to(evidence, target_is_directory=True)
            env["TMPDIR"] = str(alias)
        log = peer_scope.enter_context((evidence / f"{mode}.log").open("w"))
        peer_scope.enter_context(at.process(*command, stderr=log, env=env))

        def peer_window():
            if mode == "chrome":
                return display.client(None, (350, 300), exclude=source)
            return display.client(title, (200, 160))
        peer = at.eventually(f"{mode} mapped its window", peer_window, timeout=75)

        def browser_title():
            return subprocess.check_output(["xprop", "-id", str(peer), "_NET_WM_NAME"], text=True)

        if mode == "chrome":
            at.eventually("Chrome loaded the local upload fixture", lambda:
                          title in browser_title(), timeout=50)
        x11 = C.CDLL("libX11.so.6")
        x11.XMoveResizeWindow.argtypes = [C.c_void_p, C.c_ulong, C.c_int, C.c_int,
                                        C.c_uint, C.c_uint]
        x11.XMoveResizeWindow(display.display, peer, 982, 120, 450, 660)
        display.sync(display.display, 0)
        at.focus_window(source_title, (900, 760))
        row = at.named(expected, "table row")
        start = left_side(row)
        destination = (1270, 510 if mode == "nautilus" else 410)
        if mode == "nautilus":
            with at.keycodes() as code, at.hold(code, ["Shift_L"]):
                drag(start, destination, ready=drag_selection_owner)
        else:
            drag(start, destination, ready=drag_selection_owner)
        if mode == "chrome":
            def uploaded():
                current = browser_title()
                if f"Delivered {expected}" not in current:
                    raise RuntimeError(current.strip())
                return True
            at.eventually("the browser's upload field lists the actual file", uploaded)
        else:
            at.eventually("Nautilus copied the file into its displayed folder",
                          lambda: (target / expected).is_file())
            assert (folder / expected).is_file(), "Shift-drag moved the original out of AmpleFile"
            assert (target / expected).read_bytes() == (folder / expected).read_bytes()
        if mode == "nautilus":
            print("Nautilus copied a Shift-dragged file and left the Connected Folder original intact.")
        else:
            print(f"{mode} accepted a file dragged from the native file list.")


def links(receipt):
    file = receipt.parent / "Dropped Reference #1.txt"
    file.write_text("fixture")
    mixed_file = receipt.parent / "Mixed Reference.txt"
    mixed_file.write_text("mixed URI fixture")
    plain_file = receipt.parent / "Plain URI Reference.txt"
    plain_file.write_text("a text payload must not attach this file")
    for mode, labels in [("text", ("https://example.org/plain",)),
                         ("uris", ("https://example.org/uri?id=1",)),
                         ("file", (file.name,)),
                         ("mixed", (mixed_file.name, "https://example.org/mixed")),
                         ("plain-file", ())]:
        with show_fixture(receipt, mode) as fixture:
            wait_for_fixture(fixture)
            at.focus_window("AmpleFile", (980, 760))
            at.key("j", "Control_L")
            agent = at.named("AmpleFile Agent", "frame")
            x, y, width, height = extents(agent)
            destination = x + width // 2, y + height // 2
            drag((1280, 240), destination, over=lambda: at.named(
                "Drop to Add. Files, folders, or links", "status bar", agent))
            def staged(label):
                return any(label in node.name or label in (node.description or "")
                           for node in at.tree(agent))
            for label in labels:
                at.eventually(f"an inert reference chip for {label}", lambda: staged(label))
            if mode == "plain-file":
                at.eventually("the drop overlay disappears", lambda: not staged("Drop to Add"))
                assert not staged(plain_file.name), "a text file URI was attached as a file"
            at.key("j", "Control_L")
            at.eventually("the Agent closed before the next source starts", lambda: not any(
                node.name == "AmpleFile Agent" and node.getRoleName() == "frame" for node in at.tree()
            ))
    print("The Agent staged both link formats and preserved a mixed URI list. Plain text did not attach a file.")


def zoom(desktop, folder):
    def listing():
        return at.named("File #1.txt", "table row", frame)

    frame = at.named("AmpleFile", "frame")
    original_window = extents(frame)
    original_row = extents(listing())
    menu_bar = at.named("Application Menu", "menu bar", frame)
    at.activate(at.named("View", "menu item", menu_bar))
    menu = at.named("View", "menu")
    for command in ("Actual Size", "Zoom Out", "Toggle Full Screen"):
        at.named(command, "menu item", menu)
    at.activate(at.named("Zoom In", "menu item", menu))
    at.eventually("zoom enlarges the exposed file row", lambda: extents(listing())[3] > original_row[3])
    zoomed_row = extents(listing())
    assert abs(zoomed_row[3] - original_row[3] * 1.2 ** .5) < 2
    assert extents(frame) == original_window
    pointer(*left_side(listing()), "b1c")
    at.eventually("the scaled file row still receives pointer events", lambda: at.selected(listing()))
    peer = folder.parent / "Zoom Peer"
    peer.mkdir()
    marker = peer / "Peer Row.txt"
    marker.touch()
    # A multi-folder activation navigates the current window to the first
    # location and creates a separate file window for the second.
    subprocess.run([desktop, folder, peer], check=True, timeout=10)
    peer_row = at.named(marker.name, "table row")
    at.eventually("the new window inherits the active zoom",
                  lambda: extents(peer_row)[3] == zoomed_row[3])
    at.key("0", "Control_L")
    at.eventually("Actual Size updates the original and peer windows",
                  lambda: extents(listing())[3] == extents(peer_row)[3] == original_row[3])
    at.key("equal", "Control_L")
    at.eventually("zoom updates the two existing windows",
                  lambda: extents(listing())[3] == extents(peer_row)[3] == zoomed_row[3])
    at.key("minus", "Control_L")
    at.eventually("Zoom Out reverses Zoom In exactly in both windows",
                  lambda: extents(listing()) == original_row and extents(peer_row)[3] == original_row[3])
    at.key("minus", "Control_L")
    at.eventually("Zoom Out shrinks the row", lambda: extents(listing())[3] < original_row[3])
    at.key("0", "Control_L")
    at.eventually("Actual Size restores the file geometry", lambda: extents(listing()) == original_row)
    print("The View menu zooms the rendered file row, preserves hit testing, and restores Actual Size.")


def agent_popover():
    at.key("j", "Control_L")
    agent = at.named("AmpleFile Agent", "frame")
    assert extents(agent)[2:] == (400, 560), extents(agent)
    at.focus_window("AmpleFile Agent")
    at.key("Escape")
    at.eventually("Escape dismisses the Agent", lambda: not any(
        node.name == "AmpleFile Agent" and node.getRoleName() == "frame" for node in at.tree()
    ))
    print("The 400 × 560 Agent opened and dismissed with Escape.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("desktop", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("mode", choices=["outbound", "links", "zoom", "popover", "chrome", "nautilus"])
    args = parser.parse_args()
    assert os.environ["HOME"].startswith(str(at.ROOT / "target/"))
    evidence = args.evidence.resolve()
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    folder = evidence / "Drag Fixture"
    if args.mode == "nautilus":
        at.seed(folder, state)
    preferences = state / "native-window"
    preferences.mkdir(parents=True, exist_ok=True)
    (preferences / "tour-done.json").write_text("true")
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "File #1.txt").write_text("fixture")
    (folder / "Folder").mkdir()
    (folder / "Link").symlink_to("File #1.txt")
    receipt = evidence / "drop"
    receipt.mkdir()
    desktop = args.desktop.resolve()

    os.environ["NO_AT_BRIDGE"] = "0"
    portal = at.PortalSettings({})
    with (at.private_accessibility(portal.bus),
          (evidence / "desktop.log").open("w") as log,
          at.process(desktop, folder, stderr=log)):
        try:
            title = folder.name if args.mode == "nautilus" else "AmpleFile"
            wid = at.focus_window(title, (980, 760))
            Display().expose(wid)
            at.named(title, "frame")
            if args.mode == "outbound":
                outbound(folder, receipt)
            elif args.mode == "links":
                links(receipt)
            elif args.mode == "zoom":
                zoom(desktop, folder)
            elif args.mode == "popover":
                agent_popover()
            else:
                external_app(folder, evidence, args.mode)
        finally:
            subprocess.run([desktop, "--quit"], check=True, timeout=10)


if __name__ == "__main__":
    try:
        main()
    except at.InitialTreeUnavailable as error:
        print(error, file=sys.stderr)
        sys.exit(75)
