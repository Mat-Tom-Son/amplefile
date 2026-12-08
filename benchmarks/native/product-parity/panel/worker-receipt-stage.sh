access() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$@"; }
"$cli" connected-folders worker model --connected-folder "$id" --provider pi --model fixture/chat-fixture --json
mkdir -p "$folder/.amplefile/conversations"
printf '{"id":"title","kind":"conversation_title","role":"system","content":"Test Changes","createdAt":"2026-01-01T12:00:00Z"}\n' > "$folder/.amplefile/conversations/changes.jsonl"
printf 'Draft to remove\n' > "$folder/discard.txt"
"$cli" chat send --connected-folder "$id" --conversation changes --message "Review the saved activity" --json
for _ in $(seq 1 50); do
    if rg -q '"status":"succeeded".*"fileChanges":' "$AMPLEFILE_DESKTOP_STATE_DIR/turns/turns.jsonl"; then break; fi
    sleep .1
done
rg -q '"status":"succeeded".*"fileChanges":' "$AMPLEFILE_DESKTOP_STATE_DIR/turns/turns.jsonl"
rg -q 'A reply from the fixture' "$folder/.amplefile/conversations"
test ! -e "$folder/discard.txt"
access act History
capture worker-receipt-panel
access find "8 added · 1 changed"
access find-prefix "Today at "
access find "and 5 more, marked in the list"
capture worker-change-receipt
access act Done
access absent "8 added · 1 changed"
