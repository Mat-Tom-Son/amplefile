printf '{"version":9,"purpose":"fixture to retain"}\n' > "$folder/.amplefile/role.json"
input click 1194 324
sleep .5
win=$(input window 'Customize Connected Folder' 325 64 630 672)
input focus "$win"
capture customize
input click 570 159
input key Control_L+a
input type 'Field Notes'
input key Return
sleep .45
python3 - "$manifest" <<'PY'
import json, sys
assert json.load(open(sys.argv[1]))["name"] == "Field Notes"
PY
input key Control_L+a
input type 'Discarded'
input key Escape
capture customize-name-escape
input click 535 265
input type coffee
capture customize-search
input click 360 341
sleep .35
appearance() {
    python3 - "$AMPLEFILE_DESKTOP_STATE_DIR/appearance.json" "$id" "$@" <<'PY'
import json, sys
item = json.load(open(sys.argv[1]))["customizations"][sys.argv[2]]
if sys.argv[3] == "icon":
    assert item["iconName"] == sys.argv[4], item
else:
    assert item["primary"]["referenceHex"] == sys.argv[4], item
PY
}
appearance icon coffee
capture customize-icon
input click 730 415
sleep .35
appearance color '#f43f5e'
capture customize-preset
if [ "${PANEL_TEST_ATSPI:-}" = 1 ]; then
    python3 "$PANEL_SCRIPT_DIR/atspi.py" color
    python3 - "$folder/.amplefile/role.json" <<'INNER'
from pathlib import Path
import sys
assert "fixture to retain" in Path(sys.argv[1]).read_text()
Path(sys.argv[1]).write_text('{"version":1,"purpose":"Help with field notes"}')
INNER
    python3 "$PANEL_SCRIPT_DIR/atspi.py" bad-role
    sleep .4
    python3 "$PANEL_SCRIPT_DIR/atspi.py" recovered-role
fi
input click 680 197
capture customize-options
input click 482 318
export_path="$base/field-notes-appearance.connected-folder.json"
for _ in $(seq 1 25); do
    test ! -e "$export_path" || break
    sleep .15
done
python3 - "$export_path" "$id" <<'PY'
import json, sys
proposal = json.load(open(sys.argv[1]))
assert proposal["kind"] == "amplefile.connected-folder-appearance"
assert proposal["version"] == 1
assert proposal["target"]["connectedFolderId"] == sys.argv[2]
assert proposal["customization"]["iconName"] == "coffee"
assert proposal["customization"]["primary"]["referenceHex"] == "#f43f5e"
PY
input click 382 415
sleep .35
appearance color '#64748b'
input click 680 197
input click 483 289
sleep .6
appearance color '#f43f5e'
capture customize-imported
input click 916 572
capture customize-color
input click 784 698
input key Control_L+a
input type '#9754b2'
input key Return
sleep .6
appearance color '#9754b2'
capture customize-custom-color
input click 390 227
input key Escape
sleep .5
if input window 'Customize Connected Folder' >"$base/remaining-dialog"; then
    echo 'Customize stayed open after Escape.' >&2
    exit 1
fi
capture customize-escape-closed
