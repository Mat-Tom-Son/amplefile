access() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$@"; }
mkdir -p "$folder/.amplefile/conversations" "$AMPLEFILE_DESKTOP_STATE_DIR/generated-images"
magick -size 24x20 xc:steelblue "PNG32:$base/fixture.png"
picture_id=11111111111111111111111111111111
images="$AMPLEFILE_DESKTOP_STATE_DIR/generated-images"
python3 - "$base/fixture.png" "$images" "$folder" "$picture_id" <<'PY'
from pathlib import Path
import hashlib
import json
import sys

source, images, folder = map(Path, sys.argv[1:4])
picture = {
    "id": sys.argv[4], "name": "Field Notes.png", "mimeType": "image/png",
    "width": 24, "height": 20,
}
timestamp = "2026-01-01T12:00:00Z"
data = source.read_bytes()
record = dict(picture, size=len(data), sha256=hashlib.sha256(data).hexdigest(), createdAt=timestamp)
(images / (picture["id"] + ".json")).write_text(json.dumps(record))
messages = [
    {"id": "title", "kind": "conversation_title", "role": "system", "content": "Picture Check"},
    {"id": "reply", "role": "assistant", "content": "Here is the picture.",
     "workTrail": [{"image": picture}]},
]
(folder / ".amplefile/conversations/picture-check.jsonl").write_text(
    "".join(json.dumps(dict(message, createdAt=timestamp)) + "\n" for message in messages)
)
PY
input key Control_L+r
access open-chat "Picture Check"
access find "Couldn’t load Field Notes.png."
capture picture-missing
cp "$base/fixture.png" "$images/$picture_id.png"
access act "Try Again"
access act "Copy Picture"
access find "Copied"
capture picture-copied
timeout 10 python3 - "$base" <<'PY'
from pathlib import Path
import json
import sys
import gi
gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk

image = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).wait_for_image()
assert image is not None and (image.get_width(), image.get_height()) == (24, 20)
assert tuple(image.get_pixels()[:3]) == (70, 130, 180)
(Path(sys.argv[1]) / "picture.json").write_text(
    json.dumps({"retried": True, "clipboardSize": [24, 20], "firstPixel": [70, 130, 180]}) + "\n"
)
PY
access find "Copy Picture"
