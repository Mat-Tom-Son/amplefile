#!/usr/bin/python3
"""Exercise real Eject controls against a loop owned by this journey."""
import argparse
from contextlib import contextmanager, nullcontext
import json
import os
from pathlib import Path
import runpy
import signal
import subprocess
from tempfile import TemporaryDirectory
import uuid

ROOT = Path(__file__).resolve().parents[4]
AT = runpy.run_path(str(ROOT / "benchmarks/native/accessibility/parity.py"))
RELEASE = Path(os.environ.get("AMPLEFILE_JOURNEY_RELEASE_DESKTOP", "/opt/AmpleFile/amplefile-desktop"))


def command(*args, check=True, input=None):
    return subprocess.run(args, text=True, capture_output=True, timeout=30, check=check, input=input)


def udisks(action, *args, check=True):
    result = command("udisksctl", action, "--no-user-interaction", *args, check=False)
    print((result.stdout + result.stderr).strip(), flush=True)
    if check:
        result.check_returncode()
    return result


def backing_loops(image):
    for backing in Path("/sys/class/block").glob("loop*/loop/backing_file"):
        try:
            if backing.read_bytes().removesuffix(b"\n") == os.fsencode(image):
                yield backing.parent.parent
        except FileNotFoundError:
            pass


def partitions(loop):
    return sorted(node for node in loop.iterdir() if (node / "partition").is_file())


def device(node):
    return f"/dev/{node.name}"


def mounted_at(node):
    result = command("findmnt", "--noheadings", "--output", "TARGET", "--source",
                     device(node), check=False)
    return Path(result.stdout.strip()) if result.returncode == 0 else None


def create_image(image, names):
    size = 40 * 1024**2
    with image.open("xb") as disk:
        disk.truncate(size * 2 + 2 * 1024**2)
    start = 2048
    length = size // 512
    command("sfdisk", "--no-reread", "--no-tell-kernel", image, input=(
        f"label: dos\nunit: sectors\n\nstart={start}, size={length}, type=c\n"
        f"start={start + length}, size={length}, type=83\n"
    ))
    for index, name in enumerate(names):
        part = image.with_suffix(f".part{index}")
        with part.open("xb") as output:
            output.truncate(size)
        if index == 0:
            command("mkfs.fat", "-F", "32", "-n", name, part)
        else:
            command("mkfs.ext4", "-q", "-F", "-L", name,
                    "-E", f"root_owner={os.getuid()}:{os.getgid()}", part)
        command("dd", f"if={part}", f"of={image}", "bs=512", f"seek={start + index * length}",
                "conv=notrunc", "status=none")
        part.unlink()
    print(command("sfdisk", "--list", image).stdout, flush=True)


@contextmanager
def stand_in(image, names):
    create_image(image, names)
    try:
        setup = udisks("loop-setup", "-f", image, check=False)
        if setup.returncode and "org.freedesktop.UDisks2.Error.NotAuthorized" in setup.stderr:
            print("blocked: UDisks policy refused unprivileged loop setup", flush=True)
            raise SystemExit(77)
        setup.check_returncode()

        def attached():
            loops = list(backing_loops(image))
            if len(loops) == 1 and len(partitions(loops[0])) == 2:
                return loops[0]

        loop = AT["eventually"]("loop with both fixture partitions", attached)
        nodes = partitions(loop)
        files = []
        for node, marker in zip(nodes, ("FAT marker.txt", "ext4 marker.txt"), strict=True):
            assert list(backing_loops(image)) == [loop]
            udisks("mount", "-b", device(node))
            mount = mounted_at(node)
            assert mount and mount.is_mount(), mount
            file = mount / marker
            file.write_text("Disposable eject fixture\n")
            files.append(file)
        yield loop, nodes, files
    finally:
        for loop in list(backing_loops(image)):
            for node in partitions(loop) + [loop]:
                if loop in backing_loops(image) and mounted_at(node):
                    udisks("unmount", "-b", device(node), check=False)
            if loop in backing_loops(image):
                udisks("loop-delete", "-b", device(loop), check=False)
        listed = command("losetup", "-l", "--json", "-O", "BACK-FILE").stdout
        loops = json.loads(listed).get("loopdevices", []) if listed.strip() else []
        assert not list(backing_loops(image)) and all(
            row["back-file"] != str(image) for row in loops
        ), "A loop still refers to the fixture image"
        if "nodes" in locals():
            assert not any(mounted_at(node) for node in nodes), "A fixture mount remains"
        print("losetup -l and sysfs confirm the fixture loop is detached", flush=True)
        image.unlink()


def node(name, roles):
    return AT["eventually"](f"{name} visible in {roles}", lambda: next(
        (item for item in AT["tree"]() if item.name == name and item.getRoleName() in roles),
        None,
    ))


def wait_for_absence(names):
    AT["eventually"]("ejected sidebar rows gone", lambda: not any(
        item.getRoleName() in ("button", "push button") and item.name in names
        for item in AT["tree"]()
    ))


def check_window(exe, side, evidence, image, loop, nodes, files, names):
    native = side == "native"
    home = Path(os.environ["HOME"])
    (home / "Home marker.txt").touch()
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    if native:
        (state / "native-window").mkdir()
        (state / "native-window/tour-done.json").write_text("true\n")
        args = [home]
    else:
        args = ["--disable-gpu", "--force-renderer-accessibility", f"--user-data-dir={state}"]

    buttons = ("button", "push button")
    notifications = ("notification", "alert", "status bar", "label", "static", "paragraph")
    files_roles = ("list item", "table row", "table cell", "link", "button", "static", "label")
    fat, ext = names
    eject = f"Eject {fat if native else ext}"
    busy = (f"“{fat}” or another drive on its disk (“{ext}”) is in use. "
            "Close the files and apps using them, then try again." if native else
            f"“{ext}” is in use. Close the files and apps using it, then try again.")
    success = f"“{fat if native else ext}” was ejected. You can disconnect it now."
    # Chromium's SingletonSocket has a Unix socket path length limit.
    # Keep the image, profile and captures in the journey evidence directory.
    socket_dir = nullcontext() if native else TemporaryDirectory(prefix="af-eject-", dir="/tmp")
    with (
        socket_dir as short,
        (evidence / "desktop.log").open("w") as log,
        AT["private_accessibility"](),
        AT["process"](exe, *args, env=dict(os.environ, TMPDIR=short) if short else None,
                      stdout=log, stderr=log),
    ):
        try:
            x11 = runpy.run_path(str(ROOT / "benchmarks/native/product-parity/settings/x11.py"))
            if native:
                window = AT["focus_window"]("AmpleFile")
            else:
                windows = AT["eventually"]("mapped file window", x11["windows"])
                window = windows[-1][0]
            x11["move_resize"](x11["display"], window, 0, 0, 1100, 740)
            x11["front"](window)
            size = x11["attributes"](window)
            assert (size.width, size.height) == (1100, 740)
            if not native:
                for item in AT["tree"]():
                    if item.name == "Skip" and item.getRoleName() == "button":
                        AT["activate"](item)
                        break
            if native:
                AT["activate"](node(fat, buttons))
                node(files[0].name, files_roles)
                AT["key"]("t", "Control_L")
                node("Folder Tabs", ("page tab list",))
            AT["activate"](node(ext, buttons))
            node(files[1].name, files_roles)
            if native:
                AT["eventually"]("the current drive row is selected",
                                 lambda: AT["selected"](node(ext, buttons)))
            with files[1].open("rb") as hold:
                assert hold.read(1)
                assert list(backing_loops(image)) == [loop]
                AT["activate"](node(eject, buttons))
                node(busy, notifications)
                assert [mounted_at(part) for part in nodes] == [file.parent for file in files]
                node(files[1].name, files_roles)
                command("import", "-window", str(window), evidence / "busy.png")
            assert list(backing_loops(image)) == [loop]
            AT["activate"](node(eject, buttons))
            node(success, notifications)
            node("Home marker.txt", files_roles)
            if native:
                wait_for_absence({fat, ext, f"Eject {fat}", f"Eject {ext}",
                                  f"Mount {fat}", f"Mount {ext}"})
                AT["eventually"]("both filesystems unmounted and image detached", lambda: (
                    not list(backing_loops(image)) and all(not mounted_at(part) for part in nodes)))
                tabs = AT["tree"](node("Folder Tabs", ("page tab list",)))
                folder_tabs = [item for item in tabs if item.getRoleName() == "page tab"]
                assert len(folder_tabs) == 2
                AT["activate"](folder_tabs[0])
                AT["eventually"]("the former FAT tab is active", lambda: AT["selected"](folder_tabs[0]))
                node("Home marker.txt", files_roles)
            else:
                wait_for_absence({ext, f"Eject {ext}"})
            command("import", "-window", str(window), evidence / "ejected.png")
            result = {
                "side": side,
                "window": "1100x740",
                "busy": busy,
                "bothMountedAfterBusy": True,
                "success": success,
                "returnedHome": True,
                "mountsAfterEject": {label: mounted_at(part) is not None
                                     for label, part in zip(names, nodes, strict=True)},
                "detachedAfterEject": not list(backing_loops(image)),
            }
            if native:
                result["bothTabsReturnedHome"] = True
            (evidence / "result.json").write_text(json.dumps(result, indent=2) + "\n")
            print(json.dumps(result), flush=True)
            final_tree = AT["eventually"]("final Eject accessibility tree", lambda: [
                f"{item.getRoleName()} {item.name}" for item in AT["tree"]()
            ])
            (evidence / "tree.txt").write_text("\n".join(final_tree))
        finally:
            if native:
                command(exe, "--quit", check=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("side", choices=["release", "native"])
    parser.add_argument("evidence", type=Path)
    args = parser.parse_args()
    evidence = args.evidence.resolve()
    assert evidence.is_relative_to(ROOT / "target"), evidence
    assert os.environ["DISPLAY"] and not os.environ["DBUS_SESSION_BUS_ADDRESS"].startswith(
        "unix:path=/run/user/"
    ), "Run in a private Xvfb and D-Bus session"
    assert os.environ.get("GVFS_DISABLE_FUSE") == "1"
    assert os.getuid() != 0
    for key in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME",
                "XDG_RUNTIME_DIR", "AMPLEFILE_DESKTOP_STATE_DIR"):
        assert Path(os.environ[key]).resolve().is_relative_to(ROOT / "target"), key
    os.environ["AMPLEFILE_STATE_DIR"] = os.environ["AMPLEFILE_DESKTOP_STATE_DIR"]
    os.environ["NO_AT_BRIDGE"] = "0"
    # Use the release's non-interactive UDisks fallback in the private session.
    os.environ["GIO_USE_VFS"] = "local"
    evidence.mkdir()
    suffix = uuid.uuid4().hex[:6]
    names = (f"FAT{suffix.upper()}", f"Ext{suffix}")
    image = evidence / "eject.img"
    build = Path(os.environ.get("AMPLEFILE_JOURNEY_BUILD", ROOT / "target/debug"))
    exe = RELEASE if args.side == "release" else build / "amplefile-desktop"
    with stand_in(image, names) as (loop, nodes, files):
        check_window(exe, args.side, evidence, image, loop, nodes, files, names)


def stop(signum, _frame):
    raise SystemExit(128 + signum)


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    main()
