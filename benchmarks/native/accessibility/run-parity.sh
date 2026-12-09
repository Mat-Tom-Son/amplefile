#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)
cd "$root"
desktop=${1:-target/debug/amplefile-desktop}
mode=${2:-all}
[[ -x "$desktop" ]] || { echo "Build the desktop and Engine first." >&2; exit 2; }

private_session() {
    local size=1440x900
    if [[ "$1" == request-work || "$1" == domain-controls || "$1" == settings-controls || "$1" == app-updates ]]; then size=1280x800; fi
    dbus-run-session -- xvfb-run -a -s "-screen 0 ${size}x24" \
        /usr/bin/python3 benchmarks/native/accessibility/parity.py "$1" "$desktop"
}

walk() {
    local attempt status
    for attempt in 1 2 3; do
        if private_session "$1"; then
            return
        else
            status=$?
        fi
        if [[ $status -ne 75 || $attempt -eq 3 ]]; then
            return "$status"
        fi
        echo "Retrying $1 in a fresh session after the initial AT-SPI tree failed to arrive." >&2
    done
}

case "$mode" in
    all)
        for journey in drives window dialogs chooser chooser-keys settings-controls chats-filter app-updates \
            nested-folders folder-activity chat-status-order search-worker notice-cards ordinary-notice notice-timeout trash-show trash-coverage drive-menu folder-tabs tab-limit listing-details new-window-position; do
            walk "$journey"
        done
        ;;
    drives|window|dialogs|chooser|chooser-keys|settings-controls|chats-filter|app-updates|request-work|domain-controls|caret-idle|caret-idle-chooser|nested-folders|folder-activity|chat-status-order|search-worker|notice-cards|ordinary-notice|notice-timeout|trash-show|trash-coverage|drive-menu|folder-tabs|tab-limit|listing-details|new-window-position) walk "$mode" ;;
    *) echo "Unknown accessibility journey: $mode" >&2; exit 2 ;;
esac
