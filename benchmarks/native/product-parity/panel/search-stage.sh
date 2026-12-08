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
import signal
import sys

lock = Path(sys.argv[1]).parent.parent / "index-refresh.lock"
with lock.open("ab") as lease:
    fcntl.flock(lease, fcntl.LOCK_EX)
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
capture search-reading
access act "Pause"
access find "Resume"
capture search-paused
access act "Details"
access find "Technical Details"
access act "Resume"
access find "Pause"
kill -TERM "$listener"
wait "$listener" || :
listener=
