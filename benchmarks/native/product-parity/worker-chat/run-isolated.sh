#!/usr/bin/env bash
set -euo pipefail
if [[ $# -lt 2 ]]; then
  echo "Usage: $0 release|native OUTPUT [--build BUILD_DIRECTORY]" >&2
  exit 2
fi
mkdir -p target
session=$(mktemp -d "$PWD/target/wc.XXXXXX")
mkdir -m 700 "$session/home" "$session/config" "$session/data" "$session/cache" "$session/state" "$session/runtime"
export HOME="$session/home" XDG_CONFIG_HOME="$session/config" XDG_DATA_HOME="$session/data"
export XDG_CACHE_HOME="$session/cache" XDG_RUNTIME_DIR="$session/runtime"
export AMPLEFILE_DESKTOP_STATE_DIR="$session/state" AMPLEFILE_STATE_DIR="$session/state"
export PYTHONDONTWRITEBYTECODE=1
export VK_DRIVER_FILES=${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/lvp_icd.x86_64.json}
env -u WAYLAND_DISPLAY dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' \
  bash -c 'dbus-update-activation-environment DISPLAY XAUTHORITY && exec python3 "$@"' bash \
  "$(dirname "$0")/run.py" "$@"
