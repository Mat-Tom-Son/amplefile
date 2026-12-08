access() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$@"; }
access open-customize
for _ in $(seq 1 40); do
    if win=$(input window 'Customize Connected Folder' 325 64 630 672); then break; fi
    sleep .1
done
test -n "$win"
input focus "$win"
access worker-instructions 'Summarize field notes'
capture worker-fields
access close-customize
for _ in $(seq 1 40); do
    if ! input window 'Customize Connected Folder' >/dev/null; then break; fi
    sleep .1
done
if input window 'Customize Connected Folder' >/dev/null; then
    echo 'Customize stayed open after a successful save.' >&2
    exit 1
fi
python3 - "$AMPLEFILE_DESKTOP_STATE_DIR/model-preferences.json" "$id" <<'PY'
import json, sys
file, folder = sys.argv[1:]
assert json.load(open(file))["scopes"][f"connected-folder:{folder}"]["instructions"] == "Summarize field notes"
PY
