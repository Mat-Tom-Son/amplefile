set -euo pipefail
base="$PANEL_TEST_RUN"
folder="$HOME/Documents/Test Folder"
manifest="$folder/.amplefile/connected-folder.json"
file="$folder/example.txt"
appid="$PWD/target/debug/amplefile-desktop"
cli="$PWD/target/debug/amplefile"
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
mkdir -p "$folder" "$AMPLEFILE_DESKTOP_STATE_DIR/native-window"
printf 'true\n' > "$AMPLEFILE_DESKTOP_STATE_DIR/native-window/tour-done.json"

app='' engine='' portal='' atspi='' registry='' listener=''
cleanup() {
    if [ -n "$app" ]; then
        timeout 5 "$appid" --quit >>"$base/log" 2>&1 || :
    fi
    for pid in "$app" "$engine" "$registry" "$atspi" "$portal" "$listener"; do
        if [ -n "$pid" ]; then
            kill -TERM "$pid" 2>/dev/null || :
            wait "$pid" 2>/dev/null || :
        fi
    done
}
trap cleanup EXIT

if [ "${PANEL_TEST_ATSPI:-}" = 1 ]; then
    /usr/libexec/at-spi-bus-launcher --launch-immediately >"$base/atspi.log" 2>&1 &
    atspi=$!
    for _ in $(seq 1 15); do
        result=$(gdbus call --session -d org.a11y.Bus -o /org/a11y/bus -m org.a11y.Bus.GetAddress 2>/dev/null) || result=
        case "$result" in *unix:*) break ;; esac
        sleep .1
    done
    AT_SPI_BUS_ADDRESS=$(python3 -c 'import ast,sys; print(ast.literal_eval(sys.argv[1])[0])' "$result")
    export AT_SPI_BUS_ADDRESS
    DBUS_SESSION_BUS_ADDRESS="$AT_SPI_BUS_ADDRESS" /usr/libexec/at-spi2-registryd >"$base/registry.log" 2>&1 &
    registry=$!
    gdbus call --session -d org.a11y.Bus -o /org/a11y/bus \
        -m org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>' >/dev/null
    sleep .25
fi

if [[ "$1" == */announce-stage.sh || "$1" == */chat-controls-stage.sh || "$1" == */worker-receipt-stage.sh ]]; then
    mkdir -p "$base/bin"
    cp "$PANEL_SCRIPT_DIR/../worker-chat/pi-fixture.py" "$base/bin/pi"
    chmod 700 "$base/bin/pi"
    export PATH="$base/bin:$PATH" AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1
    if [[ "$1" == */announce-stage.sh ]]; then
        export AMPLEFILE_WORK_JOURNEY=1
    fi
fi

if [ "${PANEL_TEST_CHOOSER:-}" = 1 ]; then
    python3 "$PANEL_SCRIPT_DIR/chooser.py" >"$base/chooser.log" 2>&1 &
    portal=$!
    for _ in $(seq 1 30); do
        test ! -e "$base/chooser-ready" || break
        sleep .1
    done
    test -f "$base/chooser-ready"
fi

prefix='Keep this line'
if [[ "$1" == */history-stage.sh ]]; then
    prefix=$(seq -f 'Keep line %g' 1 44)
fi
if [[ "$1" == */recovery-stage.sh ]]; then
    mkdir -p "$AMPLEFILE_DESKTOP_STATE_DIR/automations" "$XDG_DATA_HOME/Trash/"{files,info}
    printf 'Invalid automation authority\n' > "$AMPLEFILE_DESKTOP_STATE_DIR/automations/automations.json"
    printf 'Unpaired item\n' > "$XDG_DATA_HOME/Trash/files/Travel itinerary.txt"
fi
printf '%s\nFirst revision\n' "$prefix" > "$file"
"$PWD/target/debug/amplefile-engine" --state-root "$AMPLEFILE_DESKTOP_STATE_DIR" >"$base/engine.log" 2>&1 &
engine=$!
cli_session="$AMPLEFILE_DESKTOP_STATE_DIR/native-host/cli-session"
deadline=$((SECONDS + 45))
until [[ -f "$cli_session" ]]; do
    if ! kill -0 "$engine" 2>/dev/null || (( SECONDS >= deadline )); then
        echo "The panel fixture Engine did not publish its CLI session. See $base/engine.log." >&2
        cat "$base/engine.log" >&2
        exit 1
    fi
    sleep .05
done
"$appid" "$folder" >"$base/log" 2>&1 &
app=$!
if ! "$cli" connected-folders register --path "$folder" --json >"$base/register.json" 2>&1; then
    cat "$base/register.json" >&2
    exit 1
fi
id=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$manifest")
"$cli" history save --connected-folder "$id" --label First --json >"$base/first.json"
printf '%s\nSecond revision\n' "$prefix" > "$file"
"$cli" history save --connected-folder "$id" --label Second --json >"$base/second.json"
printf '%s\nCurrent revision\n' "$prefix" > "$file"

input() { python3 "$PANEL_SCRIPT_DIR/xinput.py" "$@"; }
capture() { sleep .4; magick import -window root "$base/$1.png"; }
for _ in $(seq 1 30); do
    if win=$(input window AmpleFile 0 0 1280 800); then break; fi
    sleep .2
done
test -n "$win"
input focus "$win"
input key Control_L+r
capture window
source "$1"
