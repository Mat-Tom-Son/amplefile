"$cli" history list --connected-folder "$id" --json >"$base/history-before-rename.json"
printf '{"version":9,"purpose":"fixture to retain"}\n' > "$folder/.amplefile/role.json"
input click 1194 324
sleep .5
win=$(input window AmpleFile 0 0 1280 800)
input focus "$win"
capture customize
if [ "${PANEL_TEST_ATSPI:-}" = 1 ]; then
    python3 "$PANEL_SCRIPT_DIR/atspi.py" act "Appearance Options"
    python3 "$PANEL_SCRIPT_DIR/atspi.py" disabled "Undo Appearance"
    python3 "$PANEL_SCRIPT_DIR/atspi.py" disabled "Reset Appearance"
    input key Escape
    python3 "$PANEL_SCRIPT_DIR/atspi.py" find "Close Customize Connected Folder"
fi
input click 570 159
input key Control_L+a
input type 'Field Notes'
input key Return
for _ in $(seq 1 30); do
    if python3 -c 'import json,sys; sys.exit(json.load(open(sys.argv[1]))["name"] != "Field Notes")' "$manifest"; then break; fi
    sleep .1
done
python3 "$PANEL_SCRIPT_DIR/atspi.py" find Saved
"$cli" history list --connected-folder "$id" --json >"$base/history-after-rename.json"
python3 - "$manifest" "$id" "$base/history-before-rename.json" "$base/history-after-rename.json" <<'PYTHON'
import json, sys
from pathlib import Path

manifest, original_id, before, after = sys.argv[1:]
identity = json.loads(Path(manifest).read_text())
assert identity["name"] == "Field Notes"
assert identity["id"] == original_id
def checkpoints(file):
    records = json.loads(Path(file).read_text())["data"]["checkpoints"]
    return [(record["checkpointId"], record.get("label")) for record in records]
assert {label for _, label in checkpoints(before)} == {"First", "Second"}
assert checkpoints(before) == checkpoints(after)
PYTHON
input key Control_L+a
input type 'Discarded'
input key Escape
capture customize-name-escape
input click 535 248
input type coffee
capture customize-search
python3 "$PANEL_SCRIPT_DIR/atspi.py" select-icon Coffee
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
python3 "$PANEL_SCRIPT_DIR/atspi.py" act "Appearance Options"
python3 "$PANEL_SCRIPT_DIR/atspi.py" act "Undo Appearance"
python3 "$PANEL_SCRIPT_DIR/atspi.py" appearance-ready
python3 "$PANEL_SCRIPT_DIR/atspi.py" act "Appearance Options"
python3 "$PANEL_SCRIPT_DIR/atspi.py" disabled "Undo Appearance"
python3 "$PANEL_SCRIPT_DIR/atspi.py" disabled "Reset Appearance"
input key Escape
python3 "$PANEL_SCRIPT_DIR/atspi.py" select-icon Coffee
python3 "$PANEL_SCRIPT_DIR/atspi.py" appearance-ready
appearance icon coffee
capture customize-icon
python3 "$PANEL_SCRIPT_DIR/atspi.py" select-color Rose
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
    python3 "$PANEL_SCRIPT_DIR/atspi.py" edit-role-purpose
    input key Escape
    capture customize-role-escape
    python3 "$PANEL_SCRIPT_DIR/atspi.py" role-edit-cancelled
    rg -q 'Help with field notes' "$folder/.amplefile/role.json"
    python3 "$PANEL_SCRIPT_DIR/atspi.py" recovered-role
    python3 "$PANEL_SCRIPT_DIR/atspi.py" add-role-entry
    python3 "$PANEL_SCRIPT_DIR/atspi.py" fill-role-entry
    python3 "$PANEL_SCRIPT_DIR/atspi.py" save-role
    for _ in $(seq 1 30); do
        if rg -q 'A timeline' "$folder/.amplefile/role.json"; then break; fi
        sleep .1
    done
    rg -q 'A timeline' "$folder/.amplefile/role.json"
    python3 "$PANEL_SCRIPT_DIR/atspi.py" appearance-ready
fi
python3 "$PANEL_SCRIPT_DIR/atspi.py" act "Appearance Options"
capture customize-options
python3 "$PANEL_SCRIPT_DIR/atspi.py" act Export
export_path="$base/field-notes-appearance.connected-folder.json"
for _ in $(seq 1 25); do
    test ! -e "$export_path" || break
    sleep .15
done
node --import "$PANEL_SCRIPT_DIR/resolve-appearance-ts.mjs" scripts/amplefile-appearance.ts \
    validate "$export_path" --json >"$base/export-validation.json"
python3 - "$base/export-validation.json" "$id" <<'PYTHON'
import json, sys
from pathlib import Path

validation = json.loads(Path(sys.argv[1]).read_text())
assert validation["valid"] is True
proposal = validation["proposal"]
assert proposal["target"]["connectedFolderId"] == sys.argv[2]
assert proposal["customization"]["iconName"] == "coffee"
assert proposal["customization"]["primary"]["referenceHex"] == "#f43f5e"
PYTHON
cp "$export_path" "$base/field-notes-appearance.proposal"
python3 "$PANEL_SCRIPT_DIR/atspi.py" select-color Slate
sleep .35
appearance color '#64748b'
python3 "$PANEL_SCRIPT_DIR/atspi.py" act "Appearance Options"
python3 "$PANEL_SCRIPT_DIR/atspi.py" act Import
sleep .6
appearance color '#f43f5e'
capture customize-imported
python3 "$PANEL_SCRIPT_DIR/atspi.py" act "Appearance Options"
python3 "$PANEL_SCRIPT_DIR/atspi.py" act Import
sleep .6
python3 - "$base/open-tokens" <<'PY'
from pathlib import Path
import sys

tokens = Path(sys.argv[1]).read_text().splitlines()
assert len(tokens) == len(set(tokens)) == 2, tokens
PY
python3 "$PANEL_SCRIPT_DIR/atspi.py" appearance-ready
input click 886 515
capture customize-color
input click 995 785
input key Control_L+a
input type '#9754b2'
input key Return
sleep .6
appearance color '#9754b2'
capture customize-custom-color
input click 886 515
input click 995 785
input key Control_L+a
input type '#ffffff'
input key Return
sleep .5
appearance color '#ffffff'
python3 "$PANEL_SCRIPT_DIR/atspi.py" contrast-warning
capture customize-contrast-warning
input click 390 227
input key Escape
sleep .5
python3 "$PANEL_SCRIPT_DIR/atspi.py" customize-closed
capture customize-escape-closed

# A symbol late in the All catalog should be visible immediately on reopening.
"$cli" connected-folders appearance apply --connected-folder "$id" --icon smile --json >"$base/last-icon.json"
input click 1194 324
sleep .5
win=$(input window AmpleFile 0 0 1280 800)
input focus "$win"
capture customize-selected-icon-page
python3 "$PANEL_SCRIPT_DIR/atspi.py" selected-icon-page
input key Escape
python3 "$PANEL_SCRIPT_DIR/atspi.py" customize-closed
input key Control_L+t
capture customize-two-tabs
python3 "$PANEL_SCRIPT_DIR/atspi.py" two-folder-tabs
python3 "$PANEL_SCRIPT_DIR/atspi.py" act "Customize"
sleep .4
python3 "$PANEL_SCRIPT_DIR/atspi.py" find "Close Customize Connected Folder"
input key Control_L+w
python3 "$PANEL_SCRIPT_DIR/atspi.py" customize-closed
python3 "$PANEL_SCRIPT_DIR/atspi.py" two-folder-tabs
python3 "$PANEL_SCRIPT_DIR/atspi.py" act "Customize"
sleep .4
python3 "$PANEL_SCRIPT_DIR/atspi.py" focus-customize-card
input key Control_L+w
python3 "$PANEL_SCRIPT_DIR/atspi.py" customize-closed
python3 "$PANEL_SCRIPT_DIR/atspi.py" two-folder-tabs
