#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
work=$(realpath "$1")
bins=$(realpath "$2")
mkdir -p "$work"/{home,config,data,cache,runtime,profile,tmp}
chmod 700 "$work/runtime"
export HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data"
export XDG_CACHE_HOME="$work/cache" XDG_RUNTIME_DIR="$work/runtime" TMPDIR="$work/tmp"
export AMPLEFILE_DESKTOP_STATE_DIR="$work/profile" PYTHONDONTWRITEBYTECODE=1
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
unset WAYLAND_DISPLAY WAYLAND_SOCKET AT_SPI_BUS_ADDRESS NO_AT_BRIDGE
ulimit -c 0
if [[ ${3:-} == --restore-interruption ]]; then
    fault=$(realpath "${4:?Pass the amplefile-core library test executable}")
    exec dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' \
        /usr/bin/python3 "$here/restore-interruption-window.py" "$work" "$bins" "$fault"
fi
exec dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' \
    /usr/bin/python3 "$here/history-window.py" "$work" "$bins"
