access() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$@"; }
topic='Cedar delivery schedule with workshop production figures, packing instructions, milestones and inventory.'
printf '%s\n' "$topic" > "$folder/source.md"
printf '%s Confirm the Thursday shipment.\n' "$topic" > "$folder/cedar.txt"
printf '{"notes":"%s Review the Thursday shipment."}\n' "$topic" > "$folder/cedar.json"
input click 1043 330
python3 - "$AMPLEFILE_DESKTOP_STATE_DIR" <<'PY'
from pathlib import Path
import sqlite3
import sys
import time

for _ in range(100):
    db = next(Path(sys.argv[1]).glob("state/**/index.sqlite"), None)
    if db is not None:
        try:
            with sqlite3.connect(db) as index:
                indexed = index.execute("SELECT count(*) FROM files WHERE status='indexed'").fetchone()[0]
            if indexed >= 4:
                break
        except sqlite3.OperationalError:
            pass
    time.sleep(.1)
else:
    raise AssertionError("The fixture files did not become searchable")
PY
input key Control_L+r
access act source.md
access find "Show cedar.txt"
access find "Show cedar.json"
capture related-file-types
python3 - "$base/related-file-types.png" <<'PY'
from PIL import Image
import pyatspi as at
import sys

def descendants(node):
    yield node
    for child in node:
        yield from descendants(child)

frame = Image.open(sys.argv[1]).convert("RGB")
for label, color in [("Show cedar.json", (245, 222, 25)), ("Show cedar.txt", (130, 158, 194))]:
    [control] = [node for node in descendants(at.Registry.getDesktop(0)) if node.name == label]
    x, y, width, height = control.queryComponent().getExtents(at.DESKTOP_COORDS)
    glyph = frame.crop((x, y, x + 32, y + height))
    assert any(all(abs(actual - expected) < 10 for actual, expected in zip(rgb, color))
               for rgb in glyph.getdata()), label
PY
access act "Show cedar.json"
access absent "Show cedar.json"
access find "Show source.md"
