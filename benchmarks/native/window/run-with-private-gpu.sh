#!/usr/bin/env bash
# One headless Sway output and rootful Xwayland. The host exposes only its render
# node to the compositor. Application input is restricted to our own X server.
set -euo pipefail
umask 077
pilot="$(dirname "$0")/target/release/amplefile-window-pilot"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/amplefile-hardware-window-XXXXXX")
echo "Private display logs: $scratch" >&2
mkdir -m 700 "$scratch"/{home,run}
cat >"$scratch/sway.conf" <<'CONF'
xwayland disable
output HEADLESS-1 mode 1440x900@60Hz
default_border none
default_floating_border none
CONF
host_home=$HOME
host_runtime=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
sway_job=
server=
manager=
cleanup() {
    for pid in "$manager" "$server"; do
        if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
    done
    if [[ -s "$scratch/container.id" ]]; then
        HOME="$host_home" XDG_RUNTIME_DIR="$host_runtime" podman stop --time 2 "$(cat "$scratch/container.id")" >/dev/null 2>&1 || true
    fi
    [[ -z "$sway_job" ]] || wait "$sway_job" 2>/dev/null || true
    rm -f "$scratch/auth"
}
trap cleanup EXIT
podman run --rm --init --network none --cidfile "$scratch/container.id" \
    --device /dev/dri/renderD128 --security-opt label=disable --userns keep-id --user "$(id -u):$(id -g)" \
    --volume "$scratch:$scratch:rw" --env HOME="$scratch/home" --env XDG_RUNTIME_DIR="$scratch/run" \
    --env WLR_BACKENDS=headless --env WLR_RENDERER=gles2 --env WLR_RENDER_DRM_DEVICE=/dev/dri/renderD128 \
    --env WLR_HEADLESS_OUTPUTS=1 --env WLR_LIBINPUT_NO_DEVICES=1 \
    localhost/amplefile-wlroots-acceptance dbus-run-session -- sh -c \
    'cp /usr/bin/sway /tmp/amplefile-sway; exec /tmp/amplefile-sway -c "$1" -d' sh "$scratch/sway.conf" \
    >"$scratch/sway.log" 2>&1 &
sway_job=$!
for _ in {1..100}; do
    socket=$(find "$scratch/run" -maxdepth 1 -type s -name 'wayland-*' -print -quit)
    [[ -z "$socket" ]] || break
    kill -0 "$sway_job" 2>/dev/null || break
    sleep .1
done
if [[ -z "$socket" ]]; then tail -45 "$scratch/sway.log" >&2; exit 2; fi
unset WAYLAND_SOCKET SWAYSOCK DBUS_SESSION_BUS_ADDRESS
export XDG_RUNTIME_DIR="$scratch/run" WAYLAND_DISPLAY="$(basename "$socket")" HOME="$scratch/home"
export XAUTHORITY="$scratch/auth"
for _ in {1..16}; do
    display_num=$((11000+RANDOM%17000))
    [[ ! -e "/tmp/.X11-unix/X$display_num" && ! -e "/tmp/.X${display_num}-lock" ]] && break
done
export DISPLAY=":$display_num"
touch "$XAUTHORITY"
xauth -f "$XAUTHORITY" add "$DISPLAY" . "$(mcookie)"
Xwayland "$DISPLAY" -geometry 1440x900 -nolisten tcp -noreset -auth "$XAUTHORITY" -glamor gl >"$scratch/xwayland.log" 2>&1 &
server=$!
export AMPLEFILE_PILOT_XWAYLAND_PID="$server"
for _ in {1..100}; do
    xdotool getdisplaygeometry >/dev/null 2>&1 && break
    if ! kill -0 "$server" 2>/dev/null; then cat "$scratch/xwayland.log" >&2; exit 2; fi
    sleep .1
done
glxinfo -B >"$scratch/glx.txt"
if ! rg -qi 'Accelerated: yes' "$scratch/glx.txt"; then cat "$scratch/glx.txt" >&2; exit 2; fi
"$pilot" --private-gpu-info >"$scratch/extensions.json"
if [[ "${1:-}" == --probe ]]; then cat "$scratch/glx.txt"; exit 0; fi
"${AMPLEFILE_PILOT_OPENBOX:-openbox}" --sm-disable >"$scratch/openbox.log" 2>&1 &
manager=$!
for _ in {1..100}; do
    if xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null | rg -q 'window id'; then
        "$pilot" "$@"
        exit
    fi
    sleep .05
done
cat "$scratch/openbox.log" >&2
exit 2
