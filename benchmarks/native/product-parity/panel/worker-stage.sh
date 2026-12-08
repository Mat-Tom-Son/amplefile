input click 1194 324
sleep .45
win=$(input window AmpleFile 0 0 1280 800)
input focus "$win"
input click 880 703 5
input click 880 703 5
input click 880 703 5
capture worker-fields
python3 "$PANEL_SCRIPT_DIR/atspi.py" focus-instructions
input type 'Summarize the workshop'
input key Control_L+Return
python3 "$PANEL_SCRIPT_DIR/atspi.py" find Saved
capture worker-saved
input key Control_L+a
input type 'Summarize field notes'
input click 888 89
capture worker-closed
python3 "$PANEL_SCRIPT_DIR/atspi.py" customize-closed
python3 - "$AMPLEFILE_DESKTOP_STATE_DIR/model-preferences.json" "$id" <<'PY'
import json, sys
file, folder = sys.argv[1:]
assert json.load(open(file))["scopes"][f"connected-folder:{folder}"]["instructions"] == "Summarize field notes"
PY
