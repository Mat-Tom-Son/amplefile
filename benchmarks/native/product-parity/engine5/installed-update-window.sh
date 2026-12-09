#!/usr/bin/env bash
set -euo pipefail
repo=$(git rev-parse --show-toplevel)
work=$(mktemp -d "$repo/target/update-engine5.XXXX")
mkdir -p "$work"/{home,config,data,cache,runtime,state,bin,package,tmp}
chmod 700 "$work/runtime"
ln -s "$repo/benchmarks/native/product-parity/worker-chat/pi-fixture.py" "$work/bin/pi"
printf '%s\n' "$work"
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u AT_SPI_BUS_ADDRESS -u DBUS_SESSION_BUS_ADDRESS \
    HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
    XDG_CACHE_HOME="$work/cache" XDG_RUNTIME_DIR="$work/runtime" TMPDIR="$work/tmp" \
    AMPLEFILE_DESKTOP_STATE_DIR="$work/state" AMPLEFILE_CLI_STATE_DIR="$work/state" \
    AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory \
    GIO_USE_VFS=local GVFS_DISABLE_FUSE=1 PYTHONDONTWRITEBYTECODE=1 \
    VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json PATH="$work/bin:/usr/bin:/bin" \
    bwrap --die-with-parent --ro-bind / / --dev-bind /dev /dev --proc /proc \
    --bind "$work" "$work" --bind /tmp /tmp --tmpfs /opt \
    --bind "$work/package" /opt/amplefile-native-local -- \
    dbus-run-session -- xvfb-run -d -s '-noreset -screen 0 1280x800x24' bash -eu -c '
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
        /usr/bin/python3 "$@"
    ' bash "$repo/benchmarks/native/product-parity/engine5/installed-update-window.py" "$work" "$repo"
