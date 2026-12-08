access() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$@"; }
revision() {
    for _ in $(seq 1 40); do
        if test "$(tail -1 "$file")" = "$1"; then return; fi
        sleep .1
    done
    test "$(tail -1 "$file")" = "$1"
}
access act "example.txt"
access act History
access act "Restore Second"
access find "Restored example.txt"
revision "Second revision"
capture restore-toast
access act Undo
revision "Current revision"
access act "Restore First"
access find "Restored example.txt"
access find Undo
sleep 8
access absent "Restored example.txt"
access absent Undo
revision "First revision"
