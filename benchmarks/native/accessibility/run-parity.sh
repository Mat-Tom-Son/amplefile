#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)
cd "$root"
desktop=${1:-target/debug/amplefile-desktop}
mode=${2:-all}
[[ -x "$desktop" ]] || { echo "Build the desktop and Engine first." >&2; exit 2; }

walk() {
    dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24' \
        /usr/bin/python3 benchmarks/native/accessibility/parity.py "$1" "$desktop"
}

case "$mode" in
    all)
        for journey in window dialogs chooser chooser-keys; do
            walk "$journey"
        done
        ;;
    window|dialogs|chooser|chooser-keys|caret-idle) walk "$mode" ;;
    *) echo "Unknown accessibility journey: $mode" >&2; exit 2 ;;
esac
