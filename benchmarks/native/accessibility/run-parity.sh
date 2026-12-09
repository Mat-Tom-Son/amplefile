#!/usr/bin/env bash
set -euo pipefail
export GVFS_DISABLE_FUSE=1

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)
cd "$root"
desktop=${1:-target/debug/amplefile-desktop}
mode=${2:-all}
[[ -x "$desktop" ]] || { echo "Build the desktop and Engine first." >&2; exit 2; }

private_session() (
    local size=1440x900
    if [[ "$1" == request-work || "$1" == domain-controls || "$1" == settings-controls || "$1" == tour-failures || "$1" == app-updates ]]; then size=1280x800; fi
    local profile
    mkdir -p target
    profile=$(mktemp -d "$root/target/atspi-session.XXXXXX")
    trap 'rm -rf -- "$profile"' EXIT
    mkdir -m 700 "$profile"/{home,config,data,cache,runtime,xdg-state}
    export HOME="$profile/home" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data"
    export XDG_CACHE_HOME="$profile/cache" XDG_RUNTIME_DIR="$profile/runtime"
    export XDG_STATE_HOME="$profile/xdg-state"
    unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET XAUTHORITY AT_SPI_BUS_ADDRESS DBUS_SESSION_BUS_ADDRESS
    unset DBUS_STARTER_ADDRESS DBUS_STARTER_BUS_TYPE
    local display=$((1000 + RANDOM))
    /usr/bin/python3 benchmarks/native/journey-process.py \
        dbus-run-session -- xvfb-run -a -n "$display" -s "-screen 0 ${size}x24" \
        /usr/bin/python3 benchmarks/native/accessibility/parity.py "$1" "$desktop"
)

walk() {
    local attempt status attempts=${AMPLEFILE_ATSPI_STARTUP_ATTEMPTS:-1}
    if [[ ! $attempts =~ ^[1-9]$ ]]; then
        echo "AMPLEFILE_ATSPI_STARTUP_ATTEMPTS must be between 1 and 9." >&2
        return 2
    fi
    for ((attempt = 1; attempt <= attempts; attempt++)); do
        if private_session "$1"; then
            return
        else
            status=$?
        fi
        if [[ $status -ne 75 || $attempt -eq $attempts ]]; then
            return "$status"
        fi
        echo "Retrying $1 in a fresh session after the initial AT-SPI tree failed to arrive." >&2
    done
}

case "$mode" in
    all)
        result=0
        caret=()
        if [[ -n "${AMPLEFILE_WINDOW_CPU_SAMPLER:-}" ]]; then
            caret=(caret-idle caret-idle-chooser)
        fi
        for journey in drives window dialogs chooser chooser-keys settings-controls tour-failures chats-filter app-updates \
            nested-folders folder-activity chat-status-order search-worker notice-cards ordinary-notice notice-timeout trash-show trash-coverage drive-menu folder-tabs tab-limit listing-details new-window-position \
            request-work domain-controls "${caret[@]}"; do
            echo "AT-SPI journey: $journey"
            if walk "$journey"; then
                echo "Passed: $journey"
            else
                echo "Failed: $journey" >&2
                result=1
            fi
        done
        exit "$result"
        ;;
    drives|window|dialogs|chooser|chooser-keys|settings-controls|tour-failures|chats-filter|app-updates|request-work|domain-controls|caret-idle|caret-idle-chooser|nested-folders|folder-activity|chat-status-order|search-worker|notice-cards|ordinary-notice|notice-timeout|trash-show|trash-coverage|drive-menu|folder-tabs|tab-limit|listing-details|new-window-position) walk "$mode" ;;
    *) echo "Unknown accessibility journey: $mode" >&2; exit 2 ;;
esac
