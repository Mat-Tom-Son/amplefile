access() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$@"; }
access act Customize
access find 'Close Customize Connected Folder'
input click 880 703 5
input click 880 703 5
input click 880 703 5
instructions='Summarize field notes from the café'
access worker-instructions "$instructions"
capture worker-fields
access worker-instructions 'Summarize the workshop'
input key Control_L+Return
python3 "$PANEL_SCRIPT_DIR/atspi.py" find Saved
capture worker-saved
access worker-instructions "$instructions"
access close-customize
access customize-closed
capture worker-closed
python3 - "$AMPLEFILE_DESKTOP_STATE_DIR/model-preferences.json" "$id" "$instructions" <<'PY'
import json, sys
file, folder, expected = sys.argv[1:]
assert json.load(open(file))["scopes"][f"connected-folder:{folder}"]["instructions"] == expected
PY
