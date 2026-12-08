#!/usr/bin/env bash
# Run from the repository root with a built desktop, Engine and CLI.
set -euo pipefail
ulimit -c 0
export PANEL_SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
case "${1:-}" in
    history) stage=history-stage; export PANEL_TEST_ATSPI=1 ;;
    history-toast) stage=history-toast-stage; export PANEL_TEST_ATSPI=1 ;;
    worker) stage=worker-stage; export PANEL_TEST_ATSPI=1 ;;
    customize) stage=customize-flow; export PANEL_TEST_ATSPI=1 PANEL_TEST_CHOOSER=1 ;;
    inspector) stage=inspector-stage; export PANEL_TEST_ATSPI=1 ;;
    announcements) stage=announce-stage; export PANEL_TEST_ATSPI=1 ;;
    pictures) stage=picture-stage; export PANEL_TEST_ATSPI=1 ;;
    search) stage=search-stage; export PANEL_TEST_ATSPI=1 ;;
    recovery) stage=recovery-stage; export PANEL_TEST_ATSPI=1 ;;
    chat-controls) stage=chat-controls-stage; export PANEL_TEST_ATSPI=1 ;;
    worker-receipt) stage=worker-receipt-stage; export PANEL_TEST_ATSPI=1 ;;
    related) stage=related-stage; export PANEL_TEST_ATSPI=1 ;;
    *) echo "Usage: bash $0 history|history-toast|customize|inspector|worker|worker-receipt|announcements|pictures|search|recovery|chat-controls|related" >&2; exit 2 ;;
esac

base=$(mktemp -d "$PWD/target/panel-window.XXXXXX")
export PANEL_TEST_RUN="$base"
export HOME="$base/home" XDG_CONFIG_HOME="$base/config" XDG_DATA_HOME="$base/data"
export XDG_CACHE_HOME="$base/cache" AMPLEFILE_DESKTOP_STATE_DIR="$base/state"
# The AT-SPI bus socket needs a short path.
export XDG_RUNTIME_DIR="$(mktemp -d "$PWD/target/panel-rt.XXXXXX")"
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$AMPLEFILE_DESKTOP_STATE_DIR"
printf 'Window evidence in %s\n' "$base"
env -u WAYLAND_DISPLAY -u NO_AT_BRIDGE -u AT_SPI_BUS_ADDRESS -u XAUTHORITY \
    -u GNOME_KEYRING_CONTROL -u SSH_AUTH_SOCK \
    dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1280x800x24' \
    bash "$PANEL_SCRIPT_DIR/window.sh" "$PANEL_SCRIPT_DIR/$stage.sh"
