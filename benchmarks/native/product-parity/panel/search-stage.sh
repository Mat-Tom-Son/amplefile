access() { python3 "$PANEL_SCRIPT_DIR/atspi.py" "$@"; }
input click 1043 330
db=
for _ in $(seq 1 60); do
    db=$(find "$AMPLEFILE_DESKTOP_STATE_DIR/state" -name index.sqlite -print -quit 2>/dev/null) || :
    if [ -n "$db" ]; then break; fi
    sleep .1
done
test -n "$db"
# Hold the same lease as an active index refresh so the window can observe it.
python3 - "$db" "$base" <<'PY' &
from pathlib import Path
import fcntl
import json
import signal
import sqlite3
import sys

db = Path(sys.argv[1])
lock = db.parent.parent / "index-refresh.lock"
with lock.open("ab") as lease:
    fcntl.flock(lease, fcntl.LOCK_EX)
    with sqlite3.connect(db) as index:
        index.executemany(
            "INSERT INTO files(path,size,mtime_ms,status,reason) VALUES(?,10,0,'unreadable','locked')",
            [(f"locked-{number:02}.pdf",) for number in range(1, 52)],
        )
    progress = lock.with_name("index-progress.json")
    progress.write_text(json.dumps({"phase": "readingFiles", "done": 6, "total": 19}))
    (Path(sys.argv[2]) / "index-held").touch()
    signal.pause()
PY
listener=$!
for _ in $(seq 1 50); do
    if test -e "$base/index-held"; then break; fi
    sleep .1
done
test -e "$base/index-held"
input key Control_L+r
access find "Smart Search: Reading Files"
capture search-tile-reading
access act "Smart Search: Reading Files"
access find "Pause"
access find "6 of 19"
capture search-reading
python3 - "${db%/*}/../index-progress.json" <<'PY'
from pathlib import Path
import sys

progress = Path(sys.argv[1])
replacement = progress.with_suffix(".next")
replacement.write_text('{"phase":"meaning","done":12,"total":24,"secondsLeft":95}')
replacement.replace(progress)
PY
access find "About 2 Minutes Left"
capture search-meaning
access act "Pause"
access find "Resume"
capture search-paused
access act "Details"
access find "Technical Details"
access act "Show Files"
access find "locked-01.pdf"
access act "More Files"
access find "locked-51.pdf"
capture search-second-page
access act "Previous Files"
access find "locked-01.pdf"
access act "Hide Files"
access act "Resume"
access find "Pause"
kill -TERM "$listener"
wait "$listener" || :
listener=
