#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
work=$(realpath "$1")
bins=$(realpath "$2")
action=$3
if [[ ${4:-} != private ]]; then
    mkdir -p "$work/session"/{home,config,data,cache,runtime}
    chmod 700 "$work/session/runtime"
    export HOME="$work/session/home" XDG_CONFIG_HOME="$work/session/config"
    export XDG_DATA_HOME="$work/session/data" XDG_CACHE_HOME="$work/session/cache"
    export XDG_RUNTIME_DIR="$work/session/runtime"
    export AMPLEFILE_DESKTOP_STATE_DIR="$work/session/profile"
    export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
    export PYTHONDONTWRITEBYTECODE=1
    unset WAYLAND_DISPLAY WAYLAND_SOCKET
    exec dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' \
        bash -c 'dbus-update-activation-environment DISPLAY XAUTHORITY && exec bash "$@"' bash \
        "$here/run-window.sh" "$work" "$bins" "$action" private
fi
ulimit -c 0
/usr/bin/python3 "$here/window.py" "$work" "$bins" "$action"
