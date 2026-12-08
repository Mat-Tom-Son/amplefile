#!/usr/bin/env bash
set -euo pipefail
here=$(dirname "$(realpath "$0")")
work=$(realpath "$1")
bins=$(realpath "$2")
action=$3
if [[ ${4:-} != private ]]; then
    mkdir -p "$work/session"/{home,config,data,cache,runtime}
    chmod 700 "$work/session/runtime"
    export HOME="$work/session/home" XDG_CONFIG_HOME="$work/session/config"
    export XDG_DATA_HOME="$work/session/data" XDG_CACHE_HOME="$work/session/cache"
    export XDG_RUNTIME_DIR="$work/session/runtime"
    export AMPLEFILE_DESKTOP_STATE_DIR="$work/session/profile"
    export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
    export PYTHONDONTWRITEBYTECODE=1
    unset WAYLAND_DISPLAY WAYLAND_SOCKET
    exec dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' \
        bash -c 'dbus-update-activation-environment DISPLAY XAUTHORITY && exec bash "$@"' bash \
        "$here/run-window.sh" "$work" "$bins" "$action" private
fi
ulimit -c 0
if [[ $action == role || $action == templates ]]; then
    # The disposable worktree profile can exceed the Unix socket path limit.
    a11y_runtime=$(mktemp -d /tmp/amplefile-domain-atspi.XXXXXX)
    XDG_RUNTIME_DIR="$a11y_runtime" /usr/libexec/at-spi-bus-launcher --launch-immediately --a11y=1 &
    launcher=$!
    registry=
    cleanup() {
        if [[ -n $registry ]]; then
            kill "$registry" 2>/dev/null || :
            wait "$registry" 2>/dev/null || :
        fi
        kill "$launcher" 2>/dev/null || :
        wait "$launcher" 2>/dev/null || :
        rmdir "$a11y_runtime"/at-spi "$a11y_runtime" 2>/dev/null || :
    }
    trap cleanup EXIT
    gdbus wait --session --timeout 5 org.a11y.Bus
    address=$(gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.a11y.Bus.GetAddress)
    export AT_SPI_BUS_ADDRESS
    AT_SPI_BUS_ADDRESS=$(/usr/bin/python3 -c 'import ast,sys; print(ast.literal_eval(sys.argv[1])[0])' "$address")
    /usr/libexec/at-spi2-registryd &
    registry=$!
    gdbus wait --address "$AT_SPI_BUS_ADDRESS" --timeout 5 org.a11y.atspi.Registry
fi
/usr/bin/python3 "$here/window.py" "$work" "$bins" "$action"
