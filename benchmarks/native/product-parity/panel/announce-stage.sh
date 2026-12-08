"$cli" connected-folders worker model --connected-folder "$id" --provider pi --model fixture/chat-fixture --json
mkdir -p "$folder/.amplefile/conversations"
printf '{"id":"title","kind":"conversation_title","role":"system","content":"Live Reply","createdAt":"2026-01-01T12:00:00Z"}\n' >"$folder/.amplefile/conversations/live-reply.jsonl"
"$cli" chat send --connected-folder "$id" --conversation live-reply --message "Check the announcement" --json
input key Control_L+r
sleep .4
python3 "$PANEL_SCRIPT_DIR/atspi.py" open-chat "Live Reply"
python3 "$PANEL_SCRIPT_DIR/atspi.py" find "Runs on Pi"
python3 "$PANEL_SCRIPT_DIR/announcements.py" "$base" \
    "The Worker replied." "The Worker is working." "The Worker has a question for you." \
    >"$base/announcement-log" &
listener=$!
for _ in $(seq 1 30); do
    if test -f "$base/listening"; then break; fi
    sleep .1
done
test -f "$base/listening"
wait_for_announcement() {
    for _ in $(seq 1 75); do
        if rg -Fxq "$1" "$base/announcement-events" 2>/dev/null; then return; fi
        sleep .1
    done
    cat "$base/announcement-events" >&2 || :
    return 1
}
touch "$HOME/peer/Test Folder-release"
wait_for_announcement "The Worker replied."
next=$("$cli" chat send --connected-folder "$id" --conversation live-reply \
    --message "Check the question announcement" --json)
task=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["data"]["taskId"])' <<<"$next")
wait_for_announcement "The Worker is working."
"$cli" chat ask --connected-folder "$id" --task "$task" --asynchronous \
    --question "Which notes should I use?" --option "Use the field notes" --json
wait "$listener"
listener=
