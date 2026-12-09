"""Find fixture contents in the native Best Matches list in a disposable session."""
import json
import os
from pathlib import Path
import runpy
import shutil
import sqlite3
import subprocess
import sys
import uuid
from zipfile import ZipFile

repo = Path.cwd()
at = runpy.run_path(str(repo / "benchmarks/native/accessibility/parity.py"))
work = Path(sys.argv[1]).resolve()
bins = Path(sys.argv[2]).resolve()
state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
assert state.is_relative_to(work)
folder = work / "Workshop"
folder.mkdir()
(state / "native-window").mkdir(parents=True)
(state / "native-window/tour-done.json").write_text("true\n")
fixtures = repo / "crates/amplefile-core/tests/fixtures/reader"
queries = {
    "jasper": "letter.doc",
    "cinnabar": "talk.ppt",
    "azurite": "report.pages",
    "cardamom": "ledger.numbers",
    "aquifer": "brief.key",
    "4812": "invoice.avif",
    "carnelian": "placard.png",
    "chrysoberyl": "notes.doc",
    "tamarind": "legacy-ledger.numbers",
    "quarterly": "sequence.avif",
    "sequoia": "attachment.pages",
    "quercus": "legacy.pages",
    "clematis": "legacy.numbers",
    "terrain": "legacy.key",
    "bramble": "package.numbers",
    "sandstone": "chart.pages",
    "basalt": "chart.numbers",
    "southern": "chart.key",
    "invoice": "grid-invoice.avif",
}
xml_members = {
    "legacy.pages": ("index.xml", "legacy-pages.xml"),
    "legacy.numbers": ("index.xml", "legacy-numbers.xml"),
    "legacy.key": ("index.apxl", "legacy-keynote.apxl"),
}
for name in queries.values():
    if name in xml_members:
        member, fixture = xml_members[name]
        with ZipFile(folder / name, "w") as archive:
            archive.write(fixtures / fixture, member)
    elif name == "package.numbers":
        (folder / name).mkdir()
        shutil.copyfile(fixtures / "legacy-numbers.xml", folder / name / "index.xml")
    elif name == "attachment.pages":
        with ZipFile(folder / name, "w") as archive:
            archive.writestr("index.xml", "<document><p>Sequoia inventory</p></document>")
            archive.writestr("Data/encrypted-notes.txt", "Synthetic attachment")
    else:
        shutil.copyfile(fixtures / name, folder / name)


def indexed():
    for path in state.glob("state/connected-folders/*/index/*.sqlite"):
        try:
            with sqlite3.connect(f"file:{path}?mode=ro", uri=True) as db:
                if db.execute("SELECT count(*) FROM files WHERE status='indexed'").fetchone()[0] == len(queries):
                    return True
        except sqlite3.OperationalError:
            continue
    return False


def search_hit(filename):
    results = next((n for n in at["tree"]() if n.name == "Search results"), None)
    if results is None:
        return None
    return next((
        n for n in at["tree"](results)
        if n.name == filename and n.getRoleName() == "list item"
    ), None)


with at["process"]("dbus-daemon", "--session", "--nofork", "--print-address=1",
                   stdout=subprocess.PIPE, text=True) as accessibility_bus:
    address = accessibility_bus.stdout.readline().strip()
    os.environ["AT_SPI_BUS_ADDRESS"] = address
    with at["process"]("/usr/libexec/at-spi2-registryd",
                       env=dict(os.environ, DBUS_SESSION_BUS_ADDRESS=address)), at["process"](
                           "/usr/libexec/at-spi-bus-launcher", "--a11y=1", "--screen-reader=1"):
        with at["process"](bins / "amplefile-desktop", folder):
            try:
                at["focus_window"]("AmpleFile", (1280, 800), (1280, 800))
                at["eventually"]("window Engine session",
                                 (state / "native-host/cli-session").is_file, timeout=25)
                reply = subprocess.check_output([
                    bins / "amplefile", "connected-folders", "register", "--path", folder,
                    "--request-id", str(uuid.uuid4()), "--json",
                ], text=True, timeout=20)
                owner = json.loads(reply)["data"]["connectedFolder"]["id"]
                (state / "smart-search.json").write_text(json.dumps({
                    "version": 2, "folders": {owner: {"mode": "on", "pictures": True}},
                }))
                at["eventually"]("fixture contents indexed", indexed, timeout=160)
                at["key"]("r", "Control_L")
                at["eventually"]("Connected Folder in Sidebar", lambda: any(
                    node.name == "Workshop" for node in at["tree"]() if node.getRoleName() == "button"
                ))
                for query, filename in queries.items():
                    at["key"]("f", "Control_L")
                    at["eventually"]("focused search entry", lambda: any(
                        node.getRoleName() == "entry" and (node.name or "").startswith("Search")
                        for node in at["tree"]()
                    ))
                    at["key"]("a", "Control_L")
                    for key in query:
                        at["key"](key)
                    at["eventually"](f"Search hit for {query}", lambda: search_hit(filename), timeout=20)
                print(json.dumps({"window": [1280, 800], "hits": queries}, indent=2))
            finally:
                subprocess.run([bins / "amplefile-desktop", "--quit"], timeout=15, check=False)
