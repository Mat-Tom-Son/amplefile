#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
cd "$root"
binary=$(realpath "$1")
shift
driver=capture.py
driver_python=python3
display=(-a)
screen=1280x800
manager=()
if [[ ${1:-} == --file-window ]]; then
  driver=file-window.py
  driver_python=/usr/bin/python3
  shift
  if [[ ${1:-} == brand ]]; then
    # Observe initial presentation through a window manager, as on a desktop.
    screen=1440x900
    manager=(bash benchmarks/native/window/run-with-window-manager.sh --inside-private-display)
  fi
elif [[ ${1:-} == --chat ]]; then
  driver=chat_capture.py
  # Keep simultaneous lane probes away from the default display range.
  display=(-n "$((2000 + BASHPID % 20000))" -a)
  shift
fi
profile=$(mktemp -d "$root/target/motion-frames.XXXXXX")
mkdir -p "$profile"/{home,config,data,cache,state,xdg-state,runtime}
chmod 700 "$profile/runtime"
export HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
export XDG_CACHE_HOME="$profile/cache" XDG_STATE_HOME="$profile/xdg-state" XDG_RUNTIME_DIR="$profile/runtime"
export AMPLEFILE_DESKTOP_STATE_DIR="$profile/state" AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1
if (( ${#manager[@]} )); then export TMPDIR="$profile"; fi
export GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local GSETTINGS_BACKEND=memory XDG_SESSION_TYPE=x11
export PYTHONDONTWRITEBYTECODE=1
export VK_DRIVER_FILES=${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/lvp_icd.x86_64.json}
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET XAUTHORITY AT_SPI_BUS_ADDRESS NO_AT_BRIDGE
unset DBUS_SESSION_BUS_ADDRESS DBUS_SYSTEM_BUS_ADDRESS DBUS_STARTER_ADDRESS DBUS_STARTER_BUS_TYPE GNOME_KEYRING_CONTROL SSH_AUTH_SOCK
trap 'printf "Frames in %s\n" "$profile"' EXIT
python3 benchmarks/native/journey-process.py dbus-run-session -- \
  bash -c 'export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"; exec dbus-run-session -- "$@"' bash \
  xvfb-run "${display[@]}" -s "-noreset -screen 0 ${screen}x24" \
  bash -c 'dbus-update-activation-environment DISPLAY XAUTHORITY DBUS_SYSTEM_BUS_ADDRESS && exec "$@"' bash \
  "${manager[@]}" "$driver_python" "benchmarks/native/product-parity/motion/$driver" "$binary" "$profile" "$@"
