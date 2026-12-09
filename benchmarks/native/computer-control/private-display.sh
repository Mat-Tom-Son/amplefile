#!/usr/bin/env bash
set -euo pipefail
if [[ ${1:-} != --inside ]]; then
    profile=$(mktemp -d "${TMPDIR:-/tmp}/cc.XXXXXX")
    trap 'rm -rf "$profile"' EXIT
    mkdir -m 700 "$profile/home" "$profile/config" "$profile/cache" "$profile/data" "$profile/bin"
    display_option=-a
    if [[ ${AMPLEFILE_TEST_HUNG_X11:-} == 1 ]]; then
        display_option=-d
        cat >"$profile/bin/Xvfb" <<'XVFB'
#!/bin/sh
echo "$$" >"$AMPLEFILE_TEST_XVFB_PID_FILE"
exec /usr/bin/Xvfb "$@"
XVFB
        chmod +x "$profile/bin/Xvfb"
        export AMPLEFILE_TEST_XVFB_PID_FILE="$profile/xvfb.pid"
        export PATH="$profile/bin:$PATH"
    fi
    env -u WAYLAND_DISPLAY -u AT_SPI_BUS_ADDRESS -u DBUS_SESSION_BUS_ADDRESS HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_CACHE_HOME="$profile/cache" XDG_DATA_HOME="$profile/data" XDG_RUNTIME_DIR="$profile" AMPLEFILE_DESKTOP_STATE_DIR="$profile/state" GSETTINGS_BACKEND=memory GIO_USE_VFS=local GVFS_DISABLE_FUSE=1 dbus-run-session -- xvfb-run "$display_option" -s '-noreset -screen 0 1280x800x24' "$0" --inside "$@"
    exit $?
fi
shift
here=$(cd -- "$(dirname -- "$0")" && pwd)
display=${DISPLAY%%.*}
if [[ -n ${AMPLEFILE_TEST_XVFB_PID_FILE:-} ]]; then
    read -r xvfb_pid <"$AMPLEFILE_TEST_XVFB_PID_FILE"
    [[ $(ps -p "$xvfb_pid" -o comm=) == Xvfb ]]
else
    ps -C Xvfb -o args= | awk -v wanted="$display" '{for (i=2;i<=NF;i++) if ($i==wanted) ok=1} END {exit !ok}'
fi
[[ ${DBUS_SESSION_BUS_ADDRESS:-} == unix:* ]]
scratch=$(mktemp -d)
xvfb=${AMPLEFILE_TEST_XVFB_PID_FILE:-}
launcher='' registry='' wm='' gtk=''
cleanup() {
    if [[ -n $xvfb && -f $xvfb ]]; then
        kill -CONT "$(cat "$xvfb")" 2>/dev/null || :
    fi
    for pid in "$gtk" "$wm" "$registry" "$launcher"; do
        if [[ -n $pid ]]; then
            kill "$pid" 2>/dev/null || :
            wait "$pid" 2>/dev/null || :
        fi
    done
    rm -rf -- "$scratch"
}
trap cleanup EXIT
# shellcheck source=benchmarks/native/window/fixture-manager.sh
source "$here/../window/fixture-manager.sh"
manager=$(select_fixture_manager "$here/../window" "$scratch") || exit $?
if ! command -v xprop >/dev/null; then
    echo 'blocked: needs xprop to verify the private X11 window manager' >&2
    exit 77
fi
export XDG_SESSION_TYPE=x11 GTK_A11Y=atspi GDK_BACKEND=x11
unset NO_AT_BRIDGE
/usr/libexec/at-spi-bus-launcher --a11y=1 --screen-reader=1 >"$scratch/accessibility.log" 2>&1 &
launcher=$!
gdbus wait --session --timeout 5 org.a11y.Bus
address=$(gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress)
AT_SPI_BUS_ADDRESS=$(printf '%s' "$address" | cut -d"'" -f2)
export AT_SPI_BUS_ADDRESS
/usr/libexec/at-spi2-registryd >"$scratch/registry.log" 2>&1 &
registry=$!
if ! gdbus wait --address "$AT_SPI_BUS_ADDRESS" --timeout 5 org.a11y.atspi.Registry; then
    cat "$scratch/accessibility.log" "$scratch/registry.log" >&2
    exit 1
fi
"$manager" --sm-disable >"$scratch/wm.log" 2>&1 &
wm=$!
for _ in $(seq 1 100); do
    if xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 'window id'; then
        break
    fi
    if ! kill -0 "$wm" 2>/dev/null; then break; fi
    sleep 0.05
done
if ! xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 'window id'; then
    cat "$scratch/wm.log" >&2
    echo "$manager did not become the manager of the private display." >&2
    exit 1
fi
/usr/bin/python3 "$here/fixture.py" >"$scratch/gtk.log" 2>&1 &
gtk=$!
if ! "$1" "$gtk"; then
    cat "$scratch/registry.log" "$scratch/gtk.log" "$scratch/wm.log" >&2
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress >&2
    gdbus call --address "$AT_SPI_BUS_ADDRESS" --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.NameHasOwner org.a11y.atspi.Registry >&2
    exit 1
fi
