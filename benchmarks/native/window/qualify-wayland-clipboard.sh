#!/usr/bin/env bash
# Exchange a file and directory with Nautilus on an isolated Wayland seat.
set -euo pipefail
if [[ ${1:-} != --private-session ]]; then
    bundle=$(realpath "${1:?Pass the directory containing the packaged desktop and Engine}")
    proof=$(realpath -m "${2:?Pass a new evidence directory}")
    mkdir -m 700 "$proof"
    mkdir -p "$proof/home" "$proof/home/.config" "$proof/home/.local/share"
    runtime=$(mktemp -d)
    trap 'rm -rf "$runtime"' EXIT
    unset WAYLAND_DISPLAY WAYLAND_SOCKET NIRI_SOCKET DBUS_SESSION_BUS_ADDRESS AT_SPI_BUS_ADDRESS
    export HOME="$proof/home" XDG_RUNTIME_DIR="$runtime" XDG_CONFIG_HOME="$proof/home/.config"
    export XDG_CACHE_HOME="$HOME/.cache" XDG_STATE_HOME="$HOME/.local/state" XDG_DATA_HOME="$HOME/.local/share"
    export GVFS_REMOTE_VOLUME_MONITOR_IGNORE=1 GSETTINGS_BACKEND=memory
    xvfb-run -a -s '-noreset -screen 0 1440x900x24' dbus-run-session -- \
        "$(realpath "$0")" --private-session "$bundle" "$proof" >"$proof/run.log" 2>&1
    cat "$proof/wayland.json"
    exit
fi
bundle=$2
proof=$3
[[ "$HOME" == "$proof/home" && -n "$XDG_RUNTIME_DIR" && -n "$DBUS_SESSION_BUS_ADDRESS" ]]
[[ "$DISPLAY" =~ ^:[0-9]+$ ]]
ps -C Xvfb -o args= | awk -v disp="$DISPLAY" '{for(i=2;i<=NF;i++)if($i==disp)found=1}END{exit !found}'
for tool in niri nautilus wtype wl-paste xdotool jq; do command -v "$tool" >/dev/null; done
await() {
    local until=$((SECONDS+18))
    until "$@"; do
        if ((SECONDS>=until)); then echo "Timed out waiting for $*" >&2; return 1; fi
        sleep .1
    done
}
cat >"$proof/niri.kdl" <<'KDL'
animations { off; }
layout { gaps 0; default-column-width { proportion 1.0; }; focus-ring { off; }; border { off; }; }
window-rule { open-maximized true; }
KDL
parent_display=$DISPLAY
niri -c "$proof/niri.kdl" >"$proof/niri.log" 2>&1 &
compositor=$!
cleanup() {
    "$bundle/amplefile-desktop" --quit >/dev/null 2>&1 || true
    nautilus --quit >/dev/null 2>&1 || true
    kill "$compositor" 2>/dev/null || true
    wait "$compositor" 2>/dev/null || true
}
find_socket() {
    for NIRI_SOCKET in "$XDG_RUNTIME_DIR"/niri.*.sock; do [[ ! -S "$NIRI_SOCKET" ]] || break; done
    for wayland in "$XDG_RUNTIME_DIR"/wayland-*; do [[ ! -S "$wayland" ]] || break; done
    [[ -S "$NIRI_SOCKET" && -S "$wayland" ]]
}
await find_socket
export NIRI_SOCKET WAYLAND_DISPLAY="${wayland##*/}" GDK_BACKEND=wayland XDG_CURRENT_DESKTOP=niri XDG_SESSION_TYPE=wayland
export AMPLEFILE_DESKTOP_STATE_DIR="$HOME/state" AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1
unset DISPLAY
trap cleanup EXIT
dbus-update-activation-environment WAYLAND_DISPLAY GDK_BACKEND XDG_CURRENT_DESKTOP XDG_SESSION_TYPE
mouse() { DISPLAY="$parent_display" xdotool "$@"; }
find_outer() { outer=$(mouse search --onlyvisible --pid "$compositor" --name '.*' | head -1) && [[ -n "$outer" ]]; }
await find_outer
mouse windowfocus "$outer"
mkdir -p "$AMPLEFILE_DESKTOP_STATE_DIR/native-window"
echo true >"$AMPLEFILE_DESKTOP_STATE_DIR/native-window/tour-done.json"
for side in native nautilus; do
    mkdir -p "$HOME/from-$side/Folder with spaces" "$HOME/copy-to-$side" "$HOME/cut-to-$side"
    printf 'Source %s\n' "$side" >"$HOME/from-$side/résumé #100%.txt"
    printf '\0\377\003%s' "$side" >"$HOME/from-$side/Folder with spaces/item.bin"
    cp -a "$HOME/from-$side" "$proof/expected-$side"
done
find_window() {
    window=$(niri msg -j windows | jq -r --arg title "$1" --arg app "$2" \
        '.[]|select(.title==$title and ((.app_id // "")|ascii_downcase|contains($app)))|.id' | head -1)
    [[ -n "$window" ]]
}
focus() {
    await find_window "$1" "$2"
    niri msg action focus-window --id "$window"
    await focused
}
focused() { niri msg -j windows | jq -e --argjson id "$window" 'any(.[]; .id==$id and .is_focused)' >/dev/null; }
open_folder() {
    if [[ "$1" == native ]]; then
        "$bundle/amplefile-desktop" "$HOME/$2" >>"$proof/desktop.log" 2>&1 &
        focus "$2 — AmpleFile" amplefile
    else
        nautilus --new-window "$HOME/$2" >>"$proof/nautilus.log" 2>&1 &
        focus "$2" nautilus
    fi
}
key() { wtype -M ctrl -k "$1" -m ctrl; sleep .15; }
offers() { wl-paste --list-types 2>/dev/null | sort -u; }
select_and_copy() {
    local side=$1 action=$2 input=c target token
    [[ $action != cut ]] || input=x
    if [[ $side == native ]]; then mouse mousemove --window "$outer" 380 128 click 1
    else mouse mousemove --window "$outer" 305 121 click 1
    fi
    key a; key "$input"
    target=$(offers) || return 1
    [[ "$target" == *text/uri-list* ]] || return 1
    token=application/x-amplefile-file-selection
    if [[ $side == native ]]; then [[ "$target" == *"$token"* ]] || return 1
    else [[ "$target" != *"$token"* ]] || return 1
    fi
    wl-paste --type x-special/gnome-copied-files >"$proof/$side-$action.selection" || return 1
    [[ $(head -1 "$proof/$side-$action.selection") == "$action" ]] || return 1
    grep -F "from-$side/" "$proof/$side-$action.selection" >/dev/null || return 1
    echo "$target" >"$proof/$side-$action.types"
}
for action in copy cut; do
    for from in native nautilus; do
        to=native; [[ $from != native ]] || to=nautilus
        open_folder "$from" "from-$from"
        await select_and_copy "$from" "$action"
        open_folder "$to" "$action-to-$to"
        key v
        await diff -qr "$proof/expected-$from" "$HOME/$action-to-$to"
        if [[ $action == cut ]]; then
            [[ -z $(ls -A "$HOME/from-$from") ]]
        else
            diff -qr "$proof/expected-$from" "$HOME/from-$from"
        fi
    done
done
conflict="$HOME/cut-conflict"
mkdir "$conflict"
printf 'existing contents\n' >"$conflict/Name.txt"
printf 'incoming contents\n' >"$HOME/from-nautilus/Name.txt"
open_folder nautilus from-nautilus
await select_and_copy nautilus cut
open_folder native cut-conflict
key v
capture_state() {
    niri msg -j windows >"$proof/conflict-windows.json"
    DISPLAY="$parent_display" import -window "$outer" "$proof/conflict.png"
}
trap 'capture_state; cleanup' EXIT
focus "Resolve File Conflicts — AmpleFile" ""
# The private compositor maximizes every window. Continue is the last button
# in the conflict window's bottom row. Leave the default Keep Both selected.
read -r width height < <(niri msg -j windows | jq -r --argjson id "$window" '.[]|select(.id==$id)|.layout.window_size|@tsv')
mouse mousemove --window "$outer" "$((width-61))" "$((height-30))" click 1
kept_both() {
    [[ ! -e "$HOME/from-nautilus/Name.txt" && $(<"$conflict/Name.txt") == "existing contents" ]] &&
        [[ $(find "$conflict" -type f | wc -l) == 2 ]] &&
        grep -Fxq 'incoming contents' "$conflict"/*
}
await kept_both
trap cleanup EXIT
jq -n --arg desktop "$(sha256sum "$bundle/amplefile-desktop" | cut -d' ' -f1)" \
    --arg peer "$(nautilus --version)" '{desktopSha256:$desktop,peer:$peer,session:"Wayland",copyToNautilus:true,copyFromNautilus:true,cutToNautilus:true,cutFromNautilus:true,entireFixtureVerified:true,externalCutKeptBothOnConflict:true}' >"$proof/wayland.json"
