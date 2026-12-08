access() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$@"; }
put_title() {
    printf '{"id":"title","kind":"conversation_title","role":"system","content":"%s","createdAt":"2026-01-01T12:00:00Z"}\n' "$2" > "$folder/.amplefile/conversations/$1.jsonl"
}
send() {
    "$cli" chat send --connected-folder "$id" --conversation "$1" --message "$2" --json
}

mkdir -p "$folder/.amplefile/conversations"
put_title copy-check "Copy Check"
printf '{"id":"reply","role":"assistant","content":"Here are the field notes.","createdAt":"2026-01-01T12:01:00Z"}\n' >> "$folder/.amplefile/conversations/copy-check.jsonl"
input key Control_L+r
access open-chat "Copy Check"
access act "Copy Message"
access find "Copied Message"
timeout 10 python3 - <<'PY'
import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, Gtk

assert Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).wait_for_text() == "Here are the field notes."
PY
access find "Copy Message"
printf '%s\n' 'Copy Message writes text and clears Copied Message.'

"$cli" connected-folders worker model --connected-folder "$id" --provider pi --model fixture/chat-fixture --json
put_title running-chat "Running Chat"
send running-chat "fixture waiting"
input key Control_L+r
access open-chat "Running Chat"
access find "Stop Worker"
access act "Running Chat"
access find "Running Chat · Working"
input key Escape
mkdir -p "$HOME/peer"
touch "$HOME/peer/pause-abort"
access act "Stop Worker"
access disabled "Stopping"
capture chat-stopping
rm "$HOME/peer/pause-abort"
access find "Send Message"
printf '%s\n' 'Stopping disables Stop Worker until settlement.'

put_title review-notes "Review Notes"
send review-notes "Read the notes"
for _ in $(seq 1 50); do
    if rg -q 'A reply from the fixture' "$folder/.amplefile/conversations/review-notes.jsonl"; then break; fi
    sleep .1
done
rg -q 'A reply from the fixture' "$folder/.amplefile/conversations/review-notes.jsonl"
access act "Running Chat"
access find "Review Notes · New Reply"
input key Escape

put_title check-figures "Check Figures"
task=$(send check-figures "fixture waiting" | python3 -c 'import json,sys; print(json.load(sys.stdin)["data"]["taskId"])')
ask() {
    "$cli" chat ask --connected-folder "$id" --task "$task" --asynchronous --question "$1" --option "$2" --json
}
question=$(ask "Which figures?" "Use the draft" | python3 -c 'import json,sys; print(json.load(sys.stdin)["data"]["question"]["questionId"])')
access act "Running Chat"
access find "Check Figures · Question"
capture chat-title-menu
input key Escape

for subject in source dates totals revenue; do
    ask "Confirm the $subject?" "Use the $subject"
done
access open-chat "Check Figures"
access find "Which figures?"
access find "1 more questions follow these answers."
"$cli" chat answer --connected-folder "$id" --question "$question" --answer "Use the draft" --json
access find "Your saved answer, Use the draft"
access disabled "Continue with Saved Answer"
capture saved-answer
access act "Use the source"
access find "Answer Sent"
sleep 2
access absent "Answer Sent"
