"""Compare multi-row delete and exercise a Worker through the written root."""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import uuid

mode, scratch = sys.argv[1], Path(sys.argv[2]).resolve(strict=True)
assert mode in ("release", "native", "native-fuse")
native = mode.startswith("native")
for key in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME",
            "XDG_RUNTIME_DIR", "TMPDIR", "AMPLEFILE_DESKTOP_STATE_DIR"):
    assert Path(os.environ[key]).resolve().is_relative_to(scratch), key
assert os.environ["DISPLAY"] and "unix:path=/run/user/" not in os.environ["DBUS_SESSION_BUS_ADDRESS"]
repo = Path.cwd()
at = runpy.run_path(str(repo / "benchmarks/native/accessibility/parity.py"))
pointer, key = at["pointer"], at["key"]
eventually, process, tree = at["eventually"], at["process"], at["tree"]
state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
disk = scratch / "Physical"
disk.mkdir(exist_ok=mode == "native-fuse")
link = scratch / "As Chosen"
link.symlink_to(disk)
folder = link / "Project"
folder.mkdir()
contents = {f"Document {i}.txt": f"Restore this document {i}.\n" for i in range(1, 4)}
for name, content in contents.items():
    (folder / name).write_text(content)

if native:
    desktop = repo / "target/debug/amplefile-desktop"
    cli = repo / "target/debug/amplefile"
    args = [folder]
    commands = scratch / "commands"
    commands.mkdir()
    (commands / "pi").symlink_to(repo / "benchmarks/native/product-parity/worker-chat/pi-fixture.py")
    os.environ["PATH"] = f"{commands}:{os.environ['PATH']}"
    (state / "native-window").mkdir()
    (state / "native-window/tour-done.json").write_text("true\n")
else:
    desktop = Path("/opt/AmpleFile/amplefile-desktop")
    cli = Path("/opt/AmpleFile/bin/amplefile")
    args = ["--disable-gpu", "--force-renderer-accessibility", f"--user-data-dir={state}"]


def command(*args):
    completed = subprocess.run(
        [cli, *args, "--json", "--request-id", str(uuid.uuid4())],
        capture_output=True, text=True, timeout=20,
    )
    assert completed.returncode == 0, (args, completed.stdout, completed.stderr)
    return json.loads(completed.stdout)["data"]


def node(name, roles):
    def find():
        nodes = tree()
        (scratch / "names.json").write_text(json.dumps(
            [(item.getRoleName(), item.name) for item in nodes], indent=2))
        return next((item for item in nodes
                     if item.name == name and item.getRoleName() in roles), None)
    return eventually(f"{name} in {roles}", find, timeout=15)


def check_receipts():
    journal = state / "cli/receipts/act.jsonl"
    def settled():
        rows = [json.loads(line) for line in journal.read_text().splitlines()]
        done = [r for r in rows if r["command"] == "files.delete"
                and r["surface"] == "main-window" and r["outcome"] == "ok"]
        return done if len(done) == 3 else None
    rows = eventually("all three row receipts", settled)
    checkpoints = list((state / "state/connected-folders").glob("*/history/checkpoints/*.json"))
    matching = [json.loads(path.read_text()) for path in checkpoints]
    selected = [point for point in matching if point.get("reason") == "pre_delete"]
    assert len(selected) == 1, [(point.get("reason"), point.get("fileCount")) for point in matching]
    checkpoint = selected[0]
    assert sorted(row["path"] for row in checkpoint["files"]) == sorted(contents)
    assert len({row["requestId"] for row in rows}) == 3
    return {"rows": len(rows), "restorePoints": len(selected), "coveredFiles": sorted(contents)}


def worker_through_written_root(desktop, registered):
    at["choose_fixture_worker"](desktop, ("--connected-folder", registered["id"]))
    key("n", "Control_L", "Shift_L")
    message = "Review the saved activity"
    assert node(f"Work in {folder.name}", ("entry",)).queryEditableText().setTextContents(message)
    at["activate"](node("Send Message", ("button",)))
    node("A reply from the fixture.", ("paragraph",))
    calls = Path(os.environ["HOME"]) / "peer/calls.jsonl"
    prompts = [row["message"] for line in calls.read_text().splitlines()
               if (row := json.loads(line))["type"] == "prompt"]
    assert sum(prompt.endswith(message) for prompt in prompts) == 1, prompts
    transcripts = folder / ".amplefile/conversations"
    assert any(message in log.read_text() for log in transcripts.glob("*.jsonl"))

    def captured_history():
        checkpoints = (state / "state/connected-folders").glob("*/history/checkpoints/*.json")
        points = {row["reason"]: {item["path"] for item in row["files"]}
                  for path in checkpoints if (row := json.loads(path.read_text()))}
        return ("pre_turn" in points and "notes.md" not in points["pre_turn"]
                and "notes.md" in points.get("post_turn", set()))

    eventually("Worker History captured the edit through the written root", captured_history)
    assert (folder / "notes.md").read_text() == "Published notes\n"
    return {"workerThroughWrittenRoot": True, "workerHistoryThroughWrittenRoot": True}


def standard_search_and_trash(desktop):
    plain = scratch / "Standard Search"
    (plain / "a folder").mkdir(parents=True)
    (plain / "z root.txt").write_text("needle at the root\n")
    (plain / "a folder/child.txt").write_text("needle in a subfolder\n")
    journals = [state / "cli/receipts" / name for name in ("act.jsonl", "act-reads.jsonl")]

    def journal_bytes():
        return [path.read_bytes() if path.is_file() else b"" for path in journals]

    before = journal_bytes()
    subprocess.run([desktop, plain], check=True, timeout=20)
    at["focus_window"]("Standard Search", (1280, 800))
    key("f", "Control_L")
    eventually("Standard Folder search field", lambda: any(
        item.getRoleName() == "entry" and (item.name or "").startswith("Search")
        for item in tree()))
    for letter in "needle":
        key(letter)

    def rows():
        result = next((item for item in tree() if item.name == "Search results"), None)
        if result is None:
            return None
        names = [item.name for item in tree(result)]
        matches = [name for name in names if name in ("z root.txt", "child.txt")]
        return matches if len(matches) == 2 else None

    matches = eventually("both standard text matches", rows, timeout=20)
    assert matches == ["z root.txt", "child.txt"], matches
    key("Escape")
    at["activate"](node("Trash", ("button",)))
    at["focus_window"]("Trash")
    assert journal_bytes() == before
    return {"filesBeforeSubfolders": True, "standardSearchAndTrashUnjournaled": True}


with ExitStack() as stack:
    bus = stack.enter_context(process("dbus-daemon", "--session", "--nofork", "--print-address=1",
                                      stdout=subprocess.PIPE, text=True))
    address = bus.stdout.readline().strip()
    assert address
    os.environ["AT_SPI_BUS_ADDRESS"] = address
    stack.enter_context(process("/usr/libexec/at-spi2-registryd",
                                env=dict(os.environ, DBUS_SESSION_BUS_ADDRESS=address)))
    stack.enter_context(process("/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1"))
    log = stack.enter_context((scratch / "app.log").open("w"))
    window = stack.enter_context(process(desktop, *args, stdout=log, stderr=subprocess.STDOUT))
    try:
        if native:
            at["focus_window"]("Project", (1280, 800), (1280, 800))
        else:
            x11 = runpy.run_path(str(repo / "benchmarks/native/product-parity/settings/x11.py"))
            windows = eventually("released file window", x11["windows"], timeout=20)
            wid = windows[-1][0]
            x11["front"](wid, resize=True)
            bounds = x11["attributes"](wid)
            assert (bounds.width, bounds.height) == (1280, 800)
            at["activate"](node("Skip", ("button",)))
        if native:
            eventually("Engine's private command session", (state / "native-host/cli-session").is_file)
        else:
            eventually("released private profile", lambda: (state / "cli").is_dir(), timeout=20)
        registered = command("connected-folders", "register", "--path", str(folder))["connectedFolder"]
        assert registered["connectedFolderRoot"] == str(folder)
        if native:
            key("r", "Control_L")
        else:
            project = node("Project", ("button", "tree item", "list item"))
            pointer(project, "b1c")
        node("As Chosen", ("link", "button"))
        first, _, last = contents
        roles = ("list item", "row", "table row", "table cell", "button")
        pointer(node(first, roles), "b1c")
        node("As Chosen", ("link", "button"))
        pointer(node(last, roles), "b1c", "Shift_L")
        key("BackSpace", "Control_L")
        if mode == "release" and all((folder / name).exists() for name in contents):
            key("Delete")
        eventually("three original paths removed", lambda: all(
            not (folder / name).exists() for name in contents))
        evidence = check_receipts()
        key("z", "Control_L")
        eventually("Undo restores all the original bytes", lambda: all(
            (folder / name).read_text() == content for name, content in contents.items()))
        evidence.update(writtenRoot=True, undoRestored=True, display="1280×800", lane=mode)
        if native:
            nested = folder / "Nested"
            nested.mkdir()
            key("r", "Control_L")
            pointer(node("Nested", roles), "b3c")
            action = node("Connect This Folder", ("menu item",))
            command("connected-folders", "register", "--path", str(nested))
            at["activate"](action)
            node("Nested already has its own Worker.", ("label", "alert", "status bar", "static", "notification"))
            evidence["nestedConnectRefusal"] = "Nested already has its own Worker."
            evidence.update(worker_through_written_root(desktop, registered))
            evidence.update(standard_search_and_trash(desktop))
        (scratch / "result.json").write_text(json.dumps(evidence, indent=2) + "\n")
        print(json.dumps(evidence))
    finally:
        if native:
            subprocess.run([desktop, "--quit"], timeout=20, check=False)
        else:
            key("q", "Control_L")
        try:
            window.wait(timeout=8)
        except subprocess.TimeoutExpired:
            pass
