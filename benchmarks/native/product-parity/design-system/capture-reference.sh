#!/usr/bin/env bash
set -euo pipefail
release=$(realpath "${1:?Pass the extracted Linux 0.4.1 amplefile-desktop executable}")
out=$(realpath -m "${2:?Pass the destination for measurements and captures}")
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
mkdir -p "$out" "$root/target"
profile=$(mktemp -d "$root/target/design-reference.XXXXXX")
short_tmp=$(mktemp -d /tmp/afds.XXXXXX)
trap 'rm -rf -- "$profile" "$short_tmp"' EXIT
mkdir -p "$profile"/{home,config,data,cache,state,runtime,xdg-state}
chmod 700 "$profile/runtime"
env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS -u AT_SPI_BUS_ADDRESS \
    -u AMPLEFILE_CLI_STATE_DIR -u AMPLEFILE_STATE_DIR \
    HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" \
    XDG_CACHE_HOME="$profile/cache" XDG_RUNTIME_DIR="$profile/runtime" XDG_STATE_HOME="$profile/xdg-state" TMPDIR="$short_tmp" \
    AMPLEFILE_DESKTOP_STATE_DIR="$profile/state" XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory \
    GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local \
    /usr/bin/python3 "$here/../../journey-process.py" \
    dbus-run-session --config-file="$here/../../visual/session-bus.conf" -- xvfb-run -a -s '-noreset -screen 0 1440x900x24' \
    node "$here/capture-reference.mjs" "$release" "$out"
