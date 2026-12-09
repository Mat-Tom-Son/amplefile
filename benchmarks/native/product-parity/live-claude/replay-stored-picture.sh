#!/usr/bin/env bash
# Exercise the existing picture journey after each X11 window paints.
set -euo pipefail
umask 077

smoke=$(realpath -e "${1:?Pass the window-smoke executable}")
mkdir "${2:?Pass a fresh evidence directory}"
scratch=$(realpath -e "$2")
xdotool=$(command -v xdotool)
mkdir "$scratch"/{bin,home,config,data,cache,runtime,tmp,journey}

cat >"$scratch/bin/xdotool" <<'SH'
#!/bin/sh
set -eu
if [ "${1:-}" = windowactivate ] && [ "${2:-}" = --sync ]; then
    "$FIXTURE_XDOTOOL" "$@"
    window=$3
    geometry=$("$FIXTURE_XDOTOOL" getwindowgeometry --shell "$window")
    width=$(printf '%s\n' "$geometry" | sed -n 's/^WIDTH=//p')
    height=$(printf '%s\n' "$geometry" | sed -n 's/^HEIGHT=//p')
    width=$((width > 1096 ? 1120 : width + 24))
    height=$((height > 676 ? 700 : height + 24))
    # Activation can return before the software renderer presents a frame.
    for offset in 0 16 4 12 0; do
        "$FIXTURE_XDOTOOL" windowsize --sync "$window" "$((width - offset))" "$((height - offset))"
        "$FIXTURE_XDOTOOL" mousemove --window "$window" "$((100 + offset))" 100
        sleep 0.4
        colors=$(import -window "$window" -format '%k' info: 2>/dev/null) || colors=0
        if [ "$colors" -gt 1 ]; then
            break
        fi
    done
    exit 0
fi
exec "$FIXTURE_XDOTOOL" "$@"
SH
chmod +x "$scratch/bin/xdotool"

env -i PATH="$scratch/bin:$PATH" FIXTURE_XDOTOOL="$xdotool" \
    LD_LIBRARY_PATH="${LD_LIBRARY_PATH:-}" \
    AMPLEFILE_PILOT_OPENBOX="${AMPLEFILE_PILOT_OPENBOX:-openbox}" \
    HOME="$scratch/home" XDG_CONFIG_HOME="$scratch/config" \
    XDG_DATA_HOME="$scratch/data" XDG_CACHE_HOME="$scratch/cache" \
    XDG_RUNTIME_DIR="$scratch/runtime" TMPDIR="$scratch/tmp" \
    AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local \
    GSETTINGS_BACKEND=memory XDG_SESSION_TYPE=x11 LP_NUM_THREADS=2 \
    MESA_VK_WSI_PRESENT_MODE=immediate \
    VK_DRIVER_FILES="${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/lvp_icd.x86_64.json}" \
    setsid --wait bash -c '
        stop_fixture() {
            trap "" TERM
            kill -TERM -- "-$$" 2>/dev/null || :
        }
        # The AT-SPI launcher can leave its bus in the fixture process group.
        trap stop_fixture EXIT
        "$@"
    ' bash dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1280x800x24' \
    sh -c 'dbus-update-activation-environment DISPLAY XAUTHORITY && exec "$@"' sh \
    "$smoke" --pictures-display "$scratch/journey"
