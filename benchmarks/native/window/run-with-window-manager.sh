#!/usr/bin/env bash
# Run the pixel/input benchmark inside a new, isolated X11 session.
set -euo pipefail
if [[ ${1:-} != --inside-private-display ]]; then
    pilot=${AMPLEFILE_WINDOW_PILOT:-$(dirname "$0")/target/release/amplefile-window-pilot}
    [[ -x "$pilot" ]] || { echo "Build the release-mode window pilot first." >&2; exit 2; }
    profile=$(mktemp -d)
    cleanup_profile() {
        # The Documents portal can leave its private FUSE mount during shutdown.
        if mountpoint -q "$profile/runtime/doc"; then
            fusermount3 -uz "$profile/runtime/doc" || :
        fi
        rm -rf -- "$profile" || printf 'Private pilot profile retained at %s\n' "$profile" >&2
    }
    trap cleanup_profile EXIT
    mkdir -m 700 "$profile"/{home,config,data,cache,runtime}
    export HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
    export XDG_CACHE_HOME="$profile/cache" XDG_RUNTIME_DIR="$profile/runtime"
    export XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory GVFS_DISABLE_FUSE=1
    unset WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS AT_SPI_BUS_ADDRESS
    /usr/bin/python3 "$(dirname "$0")/../journey-process.py" \
        dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1440x900x24' \
        "$0" --inside-private-display "$pilot" "$@"
    exit
fi
shift
# Validate the inner entry point too. Never start a WM on the user's desktop.
display="${DISPLAY%%.*}"
[[ "$display" =~ ^:[0-9]+$ ]]
ps -C Xvfb -o args= | awk -v wanted="$display" '{for (i=2; i<=NF; i++) if ($i==wanted) found=1} END {exit !found}'
if xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | grep -q 'window id'; then
    echo "A window manager is already running on this display." >&2
    exit 2
fi
profile=$(mktemp -d)
trap 'rm -rf -- "$profile"' EXIT
# shellcheck source=benchmarks/native/window/fixture-manager.sh
source "$(dirname -- "$0")/fixture-manager.sh"
manager=$(select_fixture_manager "$(dirname -- "$0")" "$profile")
dbus-update-activation-environment DISPLAY XAUTHORITY
export AMPLEFILE_PILOT_PRIVATE_SESSION_BUS=1
HOME="$profile" XDG_CONFIG_HOME="$profile/.config" XDG_CACHE_HOME="$profile/.cache" "$manager" --sm-disable >"$profile/wm.log" 2>&1 &
wm_pid=$!
services=("$wm_pid")
trap 'kill "${services[@]}" 2>/dev/null || true; wait "${services[@]}" 2>/dev/null || true; rm -rf -- "$profile"' EXIT
case ${2:-} in
    --appearance|--file-undo|--file-undo-burst|--dialog-motion|--panel-motion|--pointer-feedback)
        for service in /usr/libexec/at-spi-bus-launcher /usr/libexec/at-spi2-registryd; do
            if [[ ! -x $service ]]; then
                echo "blocked: needs $service for the managed accessibility driver" >&2
                exit 77
            fi
        done
        # A short socket path avoids D-Bus's Unix socket path limit when the
        # integration worktree and both profile directories are nested.
        dbus-daemon --session --address=unix:tmpdir=/tmp --nofork --print-address=1 >"$profile/a11y-address" &
        services+=("$!")
        for _ in $(seq 1 100); do
            [[ ! -s $profile/a11y-address ]] || break
            sleep 0.05
        done
        if ! read -r AT_SPI_BUS_ADDRESS <"$profile/a11y-address"; then
            echo 'Could not start the private accessibility bus.' >&2
            exit 1
        fi
        export AT_SPI_BUS_ADDRESS
        ATSPI_DBUS_IMPLEMENTATION=dbus-daemon /usr/libexec/at-spi-bus-launcher \
            --launch-immediately --a11y=1 --screen-reader=1 &
        services+=("$!")
        gdbus wait --session --timeout 5 org.a11y.Bus
        /usr/libexec/at-spi2-registryd &
        services+=("$!")
        gdbus wait --address "$AT_SPI_BUS_ADDRESS" --timeout 5 org.a11y.atspi.Registry
        ;;
esac
for _ in $(seq 1 100); do
    if supporting_window=$(xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null |
        sed -n 's/.*window id # \(0x[0-9a-fA-F]*\)$/\1/p') &&
        [[ -n $supporting_window && $supporting_window != 0x0 ]] &&
        xprop -id "$supporting_window" _NET_WM_NAME 2>/dev/null | grep -q '= ".*"'; then
        "$@"
        exit
    fi
    if ! kill -0 "$wm_pid" 2>/dev/null; then break; fi
    sleep 0.05
done
cat "$profile/wm.log" >&2
echo "$manager did not become the manager of the private display." >&2
exit 1
