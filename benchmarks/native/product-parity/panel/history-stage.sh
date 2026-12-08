access() { python3 "$PANEL_SCRIPT_DIR/history-atspi.py" "$@"; }
input click 311 129 3
capture history-menu
input click 372 377
capture history-versions
access versions
access compare
capture history-current
access current
access saved
capture history-saved
input key Escape
access versions
access compare
capture history-current-again
access technical
input click 963 740 5
input click 963 740 5
capture history-saved-text
input key Alt_L+Left
access versions
access restore
capture history-confirm
test "$(tail -1 "$file")" = "Current revision"
access confirm
capture history-restored
test "$(tail -1 "$file")" = "Second revision"
access undo
capture history-undone
test "$(tail -1 "$file")" = "Current revision"
access undone
access open
access versions
