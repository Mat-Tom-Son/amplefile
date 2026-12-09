#!/usr/bin/env bash
set -euo pipefail
binary=$(realpath -- "${1:?Specify a desktop binary}")
mode=${2:?Specify the window probe mode}
case "$mode" in
    baseline|release|native) probe=pdf-window.py ;;
    slide|reduced-slide|place-slide) probe=folder-slide.py ;;
    *) exit 2 ;;
esac
cd -- "$(dirname -- "$0")/../../../.."
if [[ "$mode" == release ]]; then
    socket_dir=$(mktemp -d /tmp/af-pdf.XXXXXX)
    trap 'rm -rf -- "$socket_dir"' EXIT
    export TMPDIR="$socket_dir"
fi
profile=$(mktemp -d "$PWD/target/probe-$mode.XXXXXX")
mkdir -p "$profile"/{home,config,data,cache,state,xdg-state,runtime}
chmod 700 "$profile/runtime"
export HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
export XDG_CACHE_HOME="$profile/cache" XDG_STATE_HOME="$profile/xdg-state" XDG_RUNTIME_DIR="$profile/runtime"
export AMPLEFILE_DESKTOP_STATE_DIR="$profile/state" AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1
export GSETTINGS_BACKEND=memory GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local XDG_SESSION_TYPE=x11
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json MESA_VK_WSI_PRESENT_MODE=immediate
export PYTHONDONTWRITEBYTECODE=1
unset DISPLAY WAYLAND_DISPLAY AT_SPI_BUS_ADDRESS DBUS_SESSION_BUS_ADDRESS
if [[ "$mode" == native ]]; then
    mkdir "$profile/bin"
    cat >"$profile/bin/pdftoppm" <<'MISSING'
#!/bin/sh
echo "Unexpected Poppler invocation" >&2
exit 127
MISSING
    chmod +x "$profile/bin/pdftoppm"
    export PATH="$profile/bin:$PATH"
fi
/usr/bin/python3 benchmarks/native/journey-process.py dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1280x800x24' /usr/bin/python3 benchmarks/native/product-parity/leftovers/"$probe" "$profile" "$binary" "$mode"
