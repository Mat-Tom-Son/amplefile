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
if [[ "$mode" == release ]]; then
    # Chromium appends a second directory and a socket name to TMPDIR.
    socket_dir=$(mktemp -d /tmp/af-settings.XXXXXX)
    trap 'rm -rf -- "$socket_dir"' EXIT
    export TMPDIR="$socket_dir"
fi
printf '%s\n' "$profile"
python3 "$repo/scripts/generate-settings-palette-contract.py" --check "$repo"
display=$((1000 + RANDOM))
env -u WAYLAND_DISPLAY -u AT_SPI_BUS_ADDRESS -u DBUS_SESSION_BUS_ADDRESS \
  HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" \
  XDG_CACHE_HOME="$profile/cache" XDG_RUNTIME_DIR="$profile/runtime" \
  AMPLEFILE_DESKTOP_STATE_DIR="$profile/state" AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 \
  XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory PYTHONDONTWRITEBYTECODE=1 GVFS_DISABLE_FUSE=1 \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  /usr/bin/python3 "$repo/benchmarks/native/journey-process.py" \
  dbus-run-session -- xvfb-run -a -n "$display" -s '-noreset -screen 0 1280x800x24' \
  bash -eu -c '
    dbus-update-activation-environment DISPLAY XAUTHORITY
    if [[ $3 != native && $3 != native-index && $3 != native-connect ]]; then
        exec python3 "$@"
    fi
    # Run the registry directly on a private bus so the headless session
    # does not depend on the user-service broker returning an address.
    coproc A11Y { exec dbus-daemon --session --nofork --print-address=1; }
    bus=$A11Y_PID
    registry=
    launcher=
    cleanup() {
        for pid in "$launcher" "$registry" "$bus"; do
            if [[ -n $pid ]]; then
                kill "$pid" 2>/dev/null || :
                wait "$pid" 2>/dev/null || :
            fi
        done
    }
    trap cleanup EXIT
    IFS= read -r -t 5 -u "${A11Y[0]}" AT_SPI_BUS_ADDRESS
    export AT_SPI_BUS_ADDRESS
    /usr/libexec/at-spi2-registryd &
    registry=$!
    /usr/libexec/at-spi-bus-launcher --a11y=1 &
    launcher=$!
    gdbus wait --session --timeout 5 org.a11y.Bus
    gdbus wait --address "$AT_SPI_BUS_ADDRESS" --timeout 5 org.a11y.atspi.Registry
    python3 "$@"
  ' bash \
  "$repo/benchmarks/native/product-parity/settings/window.py" "$profile" "$mode" "$repo"
