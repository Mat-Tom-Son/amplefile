input click 1194 324
sleep .45
win=$(input window 'Customize Connected Folder' 325 64 630 672)
input focus "$win"
input click 918 686 5
input click 918 686 5
input click 918 686 5
capture worker-fields
input click 600 576
input type 'Summarize field notes'
input click 920 94
sleep .6
if input window 'Customize Connected Folder' >/dev/null; then
    echo 'Customize stayed open after a successful save.' >&2
    exit 1
fi
python3 - "$AMPLEFILE_DESKTOP_STATE_DIR/model-preferences.json" "$id" <<'PY'
import json, sys
file, folder = sys.argv[1:]
assert json.load(open(file))["scopes"][f"connected-folder:{folder}"]["instructions"] == "Summarize field notes"
PY
