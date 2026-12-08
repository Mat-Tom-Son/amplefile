access() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$@"; }
access find-prefix "Couldn’t load Automations."
access act "Try Again"
access find-prefix "Couldn’t load Automations."
capture automation-failure

input click 44 99
access act "Travel itinerary.txt"
access find "Its Trash record can’t be read."
capture trash-info
test -f "$XDG_DATA_HOME/Trash/files/Travel itinerary.txt"
