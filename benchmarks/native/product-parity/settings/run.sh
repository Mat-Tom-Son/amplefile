#!/usr/bin/env bash
set -euo pipefail
repo=$(git rev-parse --show-toplevel)
mode=${1:?Use release, native, native-index, native-device, native-connect, or native-failures}
if [[ "$mode" == native-failures ]]; then
    cd "$repo"
    exec bash benchmarks/native/accessibility/run-parity.sh target/debug/amplefile-desktop settings-controls
fi
case "$mode" in release|native|native-index|native-device|native-connect) ;; *) exit 2 ;; esac
profile=$(mktemp -d "$repo/target/settings-${mode}.XXXXXX")
mkdir -p "$profile"/{home,config,data,cache,state,runtime}
chmod 700 "$profile/runtime"
printf '%s\n' "$profile"
python3 "$repo/scripts/generate-settings-palette-contract.py" --check "$repo"
display=$((1000 + RANDOM))
env -u WAYLAND_DISPLAY -u AT_SPI_BUS_ADDRESS -u DBUS_SESSION_BUS_ADDRESS \
  HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" \
  XDG_CACHE_HOME="$profile/cache" XDG_RUNTIME_DIR="$profile/runtime" \
  AMPLEFILE_DESKTOP_STATE_DIR="$profile/state" AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 \
  XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory PYTHONDONTWRITEBYTECODE=1 \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  dbus-run-session -- xvfb-run -a -n "$display" -s '-noreset -screen 0 1280x800x24' \
  python3 "$repo/benchmarks/native/product-parity/settings/window.py" "$profile" "$mode" "$repo"
