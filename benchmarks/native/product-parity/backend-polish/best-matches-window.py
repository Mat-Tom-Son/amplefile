"""Exercise the native window's ranked result limit on a disposable profile."""
import json
import os
from pathlib import Path
import re
import runpy
import sqlite3
import subprocess
import sys
import uuid

repo = Path.cwd()
at = runpy.run_path(str(repo / "benchmarks/native/accessibility/parity.py"))
work = Path(sys.argv[1])
bins = repo / "target/debug"
state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
assert state.is_relative_to(work)
folder = work / "Workshop"
folder.mkdir()
(state / "native-window").mkdir(parents=True)
(state / "native-window/tour-done.json").write_text("true\n")
for index in range(12):
    (folder / f"note-{index:02}.txt").write_text(f"Kingfisher report section {index}.\n")

def cli(*arguments):
    return json.loads(subprocess.check_output([
        bins / "amplefile", *arguments, "--json",
    ], text=True, timeout=20))["data"]

def indexed():
    for path in state.glob("state/connected-folders/*/index/*.sqlite"):
        try:
            with sqlite3.connect(f"file:{path}?mode=ro", uri=True) as db:
                if db.execute("SELECT count(*) FROM files WHERE status='indexed'").fetchone()[0] == 12:
                    return True
        except sqlite3.OperationalError:
            continue
    return False

def rows():
    node = next((n for n in at["tree"]() if n.name == "Search results"), None)
    if node is None:
        return None
    matches = [
        (row.name, row.description or "") for row in at["tree"](node)
        if row.getRoleName() == "list item" and re.fullmatch(r"note-\d\d\.txt", row.name or "")
    ]
    ranked = [name for name, detail in matches if detail.startswith("Line 1 · ")]
    ordinary = [name for name, detail in matches if detail.startswith("Kingfisher report section ")]
    return (ranked, ordinary) if len(ranked) >= 8 and ordinary else None

with at["process"]("dbus-daemon", "--session", "--nofork", "--print-address=1",
                   stdout=subprocess.PIPE, text=True) as accessibility_bus:
    address = accessibility_bus.stdout.readline().strip()
    os.environ["AT_SPI_BUS_ADDRESS"] = address
    with at["process"]("/usr/libexec/at-spi2-registryd",
                       env=dict(os.environ, DBUS_SESSION_BUS_ADDRESS=address)), at["process"](
                           "/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1"):
        with at["process"](bins / "amplefile-desktop", folder):
            try:
                at["focus_window"]("Workshop", (1280, 800))
                at["eventually"]("window Engine session",
                                 (state / "native-host/cli-session").is_file, timeout=20)
                registration = cli("connected-folders", "register", "--path", str(folder),
                                   "--request-id", str(uuid.uuid4()))
                owner = registration["connectedFolder"]["id"]
                (state / "smart-search.json").write_text(json.dumps({
                    "version": 2, "folders": {owner: {"mode": "on", "pictures": False}},
                }))
                at["eventually"]("12 searchable words-only files", indexed, timeout=40)
                at["key"]("r", "Control_L")
                at["eventually"]("Connected Folder in Sidebar", lambda: any(
                    n.name == "Workshop" for n in at["tree"]() if n.getRoleName() == "button"))
                at["key"]("f", "Control_L")
                at["eventually"]("focused search entry", lambda: any(
                    n.getRoleName() == "entry" and (n.name or "").startswith("Search")
                    for n in at["tree"]()))
                for letter in "kingfisher":
                    at["key"](letter)
                ranked, ordinary = at["eventually"]("ranked and ordinary rows in Search", rows, timeout=20)
                assert len(ranked) == len(set(ranked)) == 8, ranked
                evidence = {"indexedFiles": 12, "bestMatches": ranked, "ordinaryHitsVisible": len(ordinary)}
                (work / "result.json").write_text(json.dumps(evidence, indent=2) + "\n")
                subprocess.run(["import", "-window", "root", str(work / "best-matches.png")],
                               check=True, timeout=12)
                print(json.dumps(evidence))
            finally:
                subprocess.run([bins / "amplefile-desktop", "--quit"], timeout=15, check=False)
