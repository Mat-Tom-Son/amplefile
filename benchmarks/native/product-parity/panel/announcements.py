"""Check the order and wording of live AT-SPI announcements."""
import json
from pathlib import Path
import sys
from gi.repository import GLib
import pyatspi

base = Path(sys.argv[1])
expected = sys.argv[2:]
messages = []
event_log = base / "announcement-events"

def record(event):
    message = str(event.any_data)
    if not message.startswith("The Worker "):
        return
    messages.append(message)
    with event_log.open("a") as log:
        print(message, file=log)
    if len(messages) == len(expected):
        GLib.timeout_add(750, stop)

def stop():
    pyatspi.Registry.stop()
    return False

pyatspi.Registry.registerEventListener(record, "object:announcement")
(base / "listening").touch()
GLib.timeout_add_seconds(35, stop)
pyatspi.Registry.start()
assert messages == expected, messages
(base / "announcements.json").write_text(json.dumps({"messages": messages}) + "\n")
