"""Count live AT-SPI announcements while the fixture settles one turn."""
import json
from pathlib import Path
import sys
from gi.repository import GLib
import pyatspi

base = Path(sys.argv[1])
messages = []

def record(event):
    if str(event.any_data) == "The Worker replied.":
        messages.append(str(event.any_data))

pyatspi.Registry.registerEventListener(record, "object:announcement")
(base / "listening").touch()
GLib.timeout_add_seconds(5, lambda: pyatspi.Registry.stop() or False)
pyatspi.Registry.start()
assert messages == ["The Worker replied."], messages
(base / "announcements.json").write_text(json.dumps({"messages": messages}) + "\n")
