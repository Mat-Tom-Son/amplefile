access() { python3 "$PANEL_SCRIPT_DIR/history-atspi.py" "$@"; }
access menu
capture history-menu
access open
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
access menu
access open
access versions
