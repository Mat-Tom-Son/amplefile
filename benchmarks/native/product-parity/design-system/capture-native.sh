#!/usr/bin/env bash
set -euo pipefail
binary=$(realpath "${1:?Pass a native desktop or gallery executable}")
out=$(realpath -m "${2:?Pass the destination for captures}")
mode=${3:-desktop}
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
mkdir -p "$out" "$root/target"
for theme in light dark; do
    for size in standard large; do
        profile=$(mktemp -d "$root/target/design-native.XXXXXX")
        display=$((1400 + RANDOM))
        trap 'rm -rf -- "$profile"' EXIT
        mkdir -p "$profile"/{home,config,data,cache,state,runtime,xdg-state}
        chmod 700 "$profile/runtime"
        env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS -u AT_SPI_BUS_ADDRESS \
            HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" \
            XDG_CACHE_HOME="$profile/cache" XDG_RUNTIME_DIR="$profile/runtime" XDG_STATE_HOME="$profile/xdg-state" \
            AMPLEFILE_DESKTOP_STATE_DIR="$profile/state" AMPLEFILE_STATE_DIR="$profile/state" \
            AMPLEFILE_CLI_STATE_DIR="$profile/state" AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 \
            XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local \
            XDG_CURRENT_DESKTOP=KDE NO_AT_BRIDGE=0 TZ=UTC PYTHONDONTWRITEBYTECODE=1 \
            VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json LP_NUM_THREADS=2 \
            /usr/bin/python3 "$root/benchmarks/native/journey-process.py" \
            dbus-run-session -- xvfb-run -a -n "$display" -s '-noreset -screen 0 1280x800x24' \
            /usr/bin/python3 "$here/capture-native.py" "$binary" "$out" "$mode" "$theme" "$size"
        rm -rf -- "$profile"
        trap - EXIT
    done
done
