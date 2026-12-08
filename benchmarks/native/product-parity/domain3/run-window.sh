#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
work=$(realpath "$1")
mode=$2
bins=$(realpath "$3")
mkdir -p "$work"/{home,config,data,cache,runtime,profile}
chmod 700 "$work/runtime"
export HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data"
export XDG_CACHE_HOME="$work/cache" XDG_RUNTIME_DIR="$work/runtime"
export AMPLEFILE_DESKTOP_STATE_DIR="$work/profile"
export AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 PYTHONDONTWRITEBYTECODE=1
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
unset WAYLAND_DISPLAY WAYLAND_SOCKET
ulimit -c 0
exec dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' \
    /usr/bin/python3 "$here/window.py" "$work" "$mode" "$bins"
