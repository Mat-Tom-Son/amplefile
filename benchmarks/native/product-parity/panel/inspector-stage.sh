check_tree() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$1"; }
check_tree Info
input click 1061 62
input key Right
capture inspector-history
check_tree History
input key Control_L+Left
check_tree History
input key Control_L+i
check_tree Info
input click 1061 62
input key Right
check_tree History
input key Left
capture inspector-info
check_tree Info
python3 "$PANEL_SCRIPT_DIR/atspi.py" open-place 'File System'
capture inspector-root
check_tree root
python3 "$PANEL_SCRIPT_DIR/atspi.py" open-place Documents
capture inspector-unconnected
check_tree unconnected
