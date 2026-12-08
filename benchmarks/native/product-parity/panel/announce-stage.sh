"$cli" connected-folders worker model --connected-folder "$id" --provider pi --model fixture/chat-fixture --json
mkdir -p "$folder/.amplefile/conversations"
printf '{"id":"title","kind":"conversation_title","role":"system","content":"Live Reply","createdAt":"2026-01-01T12:00:00Z"}\n' >"$folder/.amplefile/conversations/live-reply.jsonl"
"$cli" chat send --connected-folder "$id" --conversation live-reply --message "Check the announcement" --json
input key Control_L+r
sleep .4
python3 "$PANEL_SCRIPT_DIR/atspi.py" open-announcement-chat
python3 "$PANEL_SCRIPT_DIR/atspi.py" find "Runs on Pi"
python3 "$PANEL_SCRIPT_DIR/announcements.py" "$base" >"$base/announcement-log" &
listener=$!
for _ in $(seq 1 30); do
    if test -f "$base/listening"; then break; fi
    sleep .1
done
test -f "$base/listening"
touch "$HOME/peer/Test Folder-release"
wait "$listener"
listener=
