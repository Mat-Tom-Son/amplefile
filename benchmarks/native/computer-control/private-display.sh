#!/usr/bin/env bash
set -euo pipefail
if [[ ${1:-} != --inside ]]; then
    profile=$(mktemp -d)
    trap 'rm -rf "$profile"' EXIT
    mkdir -m 700 "$profile/home" "$profile/config" "$profile/cache"
    env -u WAYLAND_DISPLAY -u AT_SPI_BUS_ADDRESS -u DBUS_SESSION_BUS_ADDRESS HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_CACHE_HOME="$profile/cache" XDG_RUNTIME_DIR="$profile" GSETTINGS_BACKEND=memory GIO_USE_VFS=local dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1280x800x24' "$0" --inside "$@"
    exit $?
fi
shift
display=${DISPLAY%%.*}
ps -C Xvfb -o args= | awk -v wanted="$display" '{for (i=2;i<=NF;i++) if ($i==wanted) ok=1} END {exit !ok}'
[[ ${DBUS_SESSION_BUS_ADDRESS:-} == unix:* ]]
scratch=$(mktemp -d)
launcher= registry= wm= gtk=
cleanup() {
    for pid in "$gtk" "$wm" "$registry" "$launcher"; do
        if [[ -n $pid ]]; then
            kill "$pid" 2>/dev/null || :
            wait "$pid" 2>/dev/null || :
        fi
    done
    rm -rf -- "$scratch"
}
trap cleanup EXIT
export XDG_SESSION_TYPE=x11 GTK_A11Y=atspi GDK_BACKEND=x11
unset NO_AT_BRIDGE
/usr/libexec/at-spi-bus-launcher --launch-immediately --a11y=1 >"$scratch/accessibility.log" 2>&1 &
launcher=$!
gdbus wait --session --timeout 5 org.a11y.Bus
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled '<true>' >/dev/null
address=$(gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress)
export AT_SPI_BUS_ADDRESS=$(printf '%s' "$address" | cut -d"'" -f2)
/usr/libexec/at-spi2-registryd >"$scratch/registry.log" 2>&1 &
registry=$!
for _ in {1..100}; do
  if gdbus call --address "$AT_SPI_BUS_ADDRESS" --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.NameHasOwner org.a11y.atspi.Registry | grep -q true; then break; fi
  sleep .05
done
kill -0 "$registry"
"${AMPLEFILE_PILOT_OPENBOX:-openbox}" --sm-disable >"$scratch/wm.log" 2>&1 &
wm=$!
/usr/bin/python3 "$(dirname "$0")/fixture.py" >"$scratch/gtk.log" 2>&1 &
gtk=$!
if ! "$1" "$gtk"; then
    cat "$scratch/registry.log" "$scratch/gtk.log" "$scratch/wm.log" >&2
    gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress >&2
    gdbus call --address "$AT_SPI_BUS_ADDRESS" --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.NameHasOwner org.a11y.atspi.Registry >&2
    exit 1
fi
