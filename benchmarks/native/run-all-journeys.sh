#!/usr/bin/env bash
# Serial Linux integration inventory. Pass --list to print the commands, or
# filter by name or a quoted shell pattern. See docs/native-rust.md for build prerequisites.
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.."
root=$PWD
native="$root/benchmarks/native"
parity="$native/product-parity"
build=${AMPLEFILE_JOURNEY_BUILD:-"$root/target/debug"}
smoke="$build/examples/window-smoke"
release=${AMPLEFILE_JOURNEY_RELEASE:-/opt/AmpleFile/amplefile-desktop}
release_cli=${AMPLEFILE_JOURNEY_RELEASE_CLI:-/opt/AmpleFile/bin/amplefile}
filter=${1:-'*'}
child_entry=${AMPLEFILE_JOURNEY_CHILD:-0}
if [[ $child_entry != 1 ]] && (( $# > 1 )); then
    echo "Usage: $0 [--list|journey-filter]" >&2
    exit 2
fi

# Cargo needs the cached toolchain even when HOME belongs to a fixture.
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
export RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
export CARGO_TARGET_DIR="$root/target"
export VK_DRIVER_FILES=${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/lvp_icd.x86_64.json}
export PYTHONDONTWRITEBYTECODE=1
export GVFS_DISABLE_FUSE=1
ulimit -c 0

output=
names=()
results=()
failures=0
blocked=0

# shellcheck source=benchmarks/native/window/fixture-manager.sh
source "$native/window/fixture-manager.sh"

session() {
    local size=$1
    shift
    dbus-run-session -- xvfb-run -a -s "-noreset -screen 0 ${size}x24" \
        "$BASH" -c 'dbus-update-activation-environment DISPLAY XAUTHORITY && exec "$@"' bash "$@"
}

fixture() (
    local dir=$1
    shift
    umask 077
    mkdir -p "$dir"/{home,config,data,cache,runtime,state,xdg-state}
    export HOME="$dir/home" XDG_CONFIG_HOME="$dir/config" XDG_DATA_HOME="$dir/data"
    export XDG_CACHE_HOME="$dir/cache" XDG_RUNTIME_DIR="$dir/runtime"
    export XDG_STATE_HOME="$dir/xdg-state"
    export AMPLEFILE_DESKTOP_STATE_DIR="$dir/state" AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1
    unset AMPLEFILE_CLI_STATE_DIR AMPLEFILE_STATE_DIR
    export GSETTINGS_BACKEND=memory XDG_SESSION_TYPE=x11 LC_ALL=C.UTF-8
    unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET XAUTHORITY AT_SPI_BUS_ADDRESS NO_AT_BRIDGE
    unset DBUS_SESSION_BUS_ADDRESS DBUS_STARTER_ADDRESS DBUS_STARTER_BUS_TYPE
    unset GNOME_KEYRING_CONTROL SSH_AUTH_SOCK XDG_CURRENT_DESKTOP DESKTOP_SESSION
    "$@"
)

unmount_fixture_portals() {
    local fixture=$1 scratch=$2 encoded path status=0
    while IFS= read -r encoded; do
        printf -v path '%b' "$encoded"
        case $path in
            "$fixture"/*|"$scratch"/*)
                fusermount3 -uz "$path" || status=1
                ;;
        esac
    done < <(findmnt -rn -t fuse.portal,fuse.gvfsd-fuse -o TARGET)
    return "$status"
}

journey() {
    local name=$1 isolation=$2 status dir reason manager tool scratch
    shift 2
    if [[ $filter == --list ]]; then
        printf '%-31s %-9s' "$name" "$isolation"
        printf ' %q' "$@"
        printf '\n'
        return
    fi
    # The filter is a shell pattern, so a full journey name selects just that row.
    # shellcheck disable=SC2053
    [[ $name == $filter ]] || return 0
    if [[ -z $output ]]; then
        mkdir -p "$root/target"
        output=$(mktemp -d "$root/target/j.XXXXXX")
        printf 'Evidence in %s\n' "$output"
    fi
    names+=("$name")
    printf -v dir '%s/%02d' "$output" "${#names[@]}"
    printf 'Running %s (%s)\n' "$name" "$dir"
    case $name in
        window-file-window)
            manager=$(command -v "${AMPLEFILE_PILOT_OPENBOX:-openbox}") || {
                printf 'blocked: needs Openbox or another window manager with X11 Full Screen support\n' >"$output/$name.log"
                status=77
            }
            ;;
        window-child-chats|window-chat-focus|window-rich-links|window-trash|window-tour|window-setup|window-pictures|window-questions*|window-recorder*|window-dialog-motion|window-panel-motion|window-pointer-feedback|window-file-undo*|window-appearance|clipboard-x11)
            manager=$(select_fixture_manager "$native/window" "$output/tools" 2>"$output/$name.log") || status=$?
            ;;
        clipboard-wayland)
            for tool in niri nautilus wtype wl-paste xdotool jq; do
                if ! command -v "$tool" >/dev/null; then
                    printf 'blocked: needs %s for the Wayland clipboard journey\n' "$tool" >>"$output/$name.log"
                    status=77
                fi
            done
            ;;
        window-eject-loop|window-eject-loop-reference)
            for tool in sfdisk mkfs.fat mkfs.ext4 udisksctl losetup import; do
                if ! command -v "$tool" >/dev/null; then
                    printf 'blocked: needs %s for the loop eject journey\n' "$tool" >>"$output/$name.log"
                    status=77
                fi
            done
            ;;
        accessibility-drives)
            if ! command -v bwrap >/dev/null; then
                echo 'blocked: needs bubblewrap for the private drive fixture' >"$output/$name.log"
                status=77
            elif ! bwrap --unshare-user --die-with-parent --ro-bind / / -- /usr/bin/true >"$output/$name.log" 2>&1; then
                echo 'blocked: needs an unprivileged mount namespace for the private drive fixture' >>"$output/$name.log"
                status=77
            fi
            ;;
        appimage-activation)
            if [[ ! -x ${AMPLEFILE_JOURNEY_APPIMAGE:-} ]]; then
                echo 'blocked: needs a built AppImage (set AMPLEFILE_JOURNEY_APPIMAGE)' >"$output/$name.log"
                status=77
            fi
            ;;
    esac
    if [[ -z ${status:-} ]]; then
        scratch=$(mktemp -d "$root/target/t.XXXXXX")
        TMPDIR="$scratch" AMPLEFILE_PILOT_OPENBOX="${manager:-${AMPLEFILE_PILOT_OPENBOX:-}}" \
            AMPLEFILE_JOURNEY_CHILD=1 /usr/bin/python3 "$native/journey-process.py" \
            "$BASH" "$0" "$dir" "$isolation" "$@" >"$output/$name.log" 2>&1 || status=$?
        unmount_fixture_portals "$dir" "$scratch" >>"$output/$name.log" 2>&1 || status=1
    fi
    if [[ -z ${status:-} ]]; then
        results+=("PASS")
    else
        if [[ $status == 77 ]]; then
            reason=$(sed -n 's/^blocked: //p' "$output/$name.log" | paste -sd ';')
            results+=("BLOCKED (${reason:-dependency unavailable})")
            blocked=$((blocked + 1))
        else
            results+=("FAIL ($status)")
            failures=$((failures + 1))
        fi
        tail -n 12 "$output/$name.log"
    fi
}

drive_smoke() {
    mkdir "$evidence"
    "$smoke" "$@" "$evidence"
}

window_pilot() {
    export AMPLEFILE_WINDOW_PILOT="$build/amplefile-window-pilot"
    "$native/window/run-with-window-manager.sh" "$@"
}

drive_reference() {
    mkdir "$evidence"
    "$smoke" "$1" "$evidence" "$evidence/reference.png"
}

folder_actions() (
    export AMPLEFILE_CONTENT_DIR
    AMPLEFILE_CONTENT_DIR=$(mktemp -d /dev/shm/amplefile-journey.XXXXXX)
    trap 'rm -rf -- "$AMPLEFILE_CONTENT_DIR"' EXIT
    mkdir "$evidence"
    "$smoke" "$1" "$evidence"
)

request_work() {
    /usr/bin/python3 "$parity/request-work/journey.py" "$evidence" "$@"
}

controls() (
    local driver=$1 launcher
    mkdir "$evidence"
    ATSPI_DBUS_IMPLEMENTATION=dbus-daemon /usr/libexec/at-spi-bus-launcher --launch-immediately --a11y=1 --screen-reader=1 &
    launcher=$!
    trap 'kill "$launcher" 2>/dev/null || :; wait "$launcher" 2>/dev/null || :' EXIT
    gdbus wait --session --timeout 5 org.a11y.Bus
    /usr/bin/python3 "$native/$driver/private.py" "$build" "$evidence" "$smoke" "$(command -v xdotool)"
)

linux_drag() {
    local attempt status
    for attempt in 1 2 3; do
        fixture "$evidence-$attempt" session 1440x900 /usr/bin/python3 \
            "$native/window/linux-drag/journey.py" "$build/amplefile-desktop" "$evidence-$attempt" "$1" \
            && return 0
        status=$?
        if [[ $status -ne 75 || $attempt -eq 3 ]]; then return "$status"; fi
    done
}

harness_fixture() {
    # Ask Cargo for the artifact path so old test executables cannot be selected.
    cargo test --locked --offline -j 3 -p amplefile-engine --test harness_protocols --no-run \
        --message-format=json | /usr/bin/python3 -c '
import json, sys
paths = [m["executable"] for line in sys.stdin
         if (m := json.loads(line)).get("reason") == "compiler-artifact"
         and m.get("executable") and m["target"]["name"] == "harness_protocols"]
if len(paths) != 1:
    sys.exit("Expected one harness_protocols test executable.")
print(paths[0])'
}

request_compaction() {
    local peer
    peer=$(harness_fixture)
    session 1280x800 /usr/bin/python3 "$parity/request-work/journey.py" "$evidence" --acp-peer "$peer"
}

accessibility_walk() {
    export AMPLEFILE_WINDOW_CPU_SAMPLER="${AMPLEFILE_WINDOW_CPU_SAMPLER:-$build/profile_journey}"
    "$native/accessibility/run-parity.sh" "$build/amplefile-desktop" "$1"
}

agent() {
    /usr/bin/python3 "$parity/agent/run.py" "$1" "$evidence" --ocr "$(command -v tesseract)"
}

launch_paths() {
    /usr/bin/python3 "$parity/launch-paths.py" "$1" "$(dirname "$evidence")" "$2"
}

terminal_window() {
    local attempt profile status
    for attempt in 1 2 3; do
        profile="$evidence-$attempt"
        if fixture "$profile" session 1280x900 /usr/bin/python3 \
            "$parity/terminal-window.py" "$build/amplefile-desktop" "$profile"; then
            return 0
        else
            status=$?
        fi
        if [[ $status -ne 75 || $attempt -eq 3 ]]; then
            return "$status"
        fi
        echo 'Retrying the terminal fixture in a fresh session after the initial AT-SPI tree failed to arrive.' >&2
    done
}

worker_chat() {
    bash "$parity/worker-chat/run-isolated.sh" "$1" "$evidence" --build "$build"
}

contract_side() {
    local side=$1 workload=$2 desktop=$3 cli=$4
    local profile="$evidence/$side"
    mkdir -p "$profile"
    if [[ $workload != cli-flags ]]; then
        cp -- "$evidence/seed/fixture.json" "$profile/fixture.json"
        mkdir "$profile/Linux test folder"
    fi
    fixture "$profile" session 1440x900 "$build/profile_journey" "$side-$workload" \
        "$desktop" "$cli" "$profile" "$evidence/$side.json"
}

seed_release() {
    local profile=$1 phase=${2:-seed}
    local scripts=${AMPLEFILE_JOURNEY_RELEASE_SCRIPTS:-}
    [[ -f "$scripts/linux-installed-smoke.mjs" ]] || {
        echo "Set AMPLEFILE_JOURNEY_RELEASE_SCRIPTS to the linux-0.4.1 scripts directory." >&2
        return 2
    }
    mkdir -p "$profile"
    fixture "$profile.session" session 1440x900 env npm_config_offline=true \
        npm_config_cache="${AMPLEFILE_JOURNEY_NPM_CACHE:-$profile.session/cache/npm}" \
        node "$scripts/linux-installed-smoke.mjs" --phase "$phase" --profile-root "$profile" \
        "$release" "$release_cli"
}

cli_contract() {
    local workload=$1
    mkdir "$evidence"
    if [[ $workload != cli-flags ]]; then
        seed_release "$evidence/seed"
    fi
    if [[ $workload == contract ]]; then
        # Both sides read the same genuine released profile, in serial sessions.
        fixture "$evidence/seed" session 1440x900 "$build/profile_journey" release-contract \
            "$release" "$release_cli" "$evidence/seed" "$evidence/release.json" || return
        fixture "$evidence/seed" session 1440x900 "$build/profile_journey" native-contract \
            "$build/amplefile-desktop" "$build/amplefile" "$evidence/seed" "$evidence/native.json" || return
    else
        ln -s "$build/amplefile" "$evidence/amplefile-native"
        contract_side release "$workload" "$release" "$release_cli" || return
        contract_side native "$workload" "$build/amplefile-desktop" "$evidence/amplefile-native" || return
    fi
    "$build/compare_contracts" "$evidence/release.json" "$evidence/native.json" "$evidence/comparison.json"
}

profile_upgrade() {
    local profile="$evidence/profile"
    mkdir "$evidence"
    seed_release "$profile"
    fixture "$profile" session 1440x900 "$build/profile_journey" native \
        "$build/amplefile-desktop" "$build/amplefile" "$profile" "$evidence/upgrade.json"
    fixture "$profile" session 1440x900 "$build/profile_journey" release \
        "$release" "$release_cli" "$profile" "$evidence/rollback.json"
    seed_release "$profile" verify
    fixture "$profile" session 1440x900 "$build/profile_journey" native-turn \
        "$build/amplefile-desktop" "$build/amplefile" "$profile" "$evidence/native-turn.json"
    fixture "$profile" session 1440x900 "$build/profile_journey" release-turn \
        "$release" "$release_cli" "$profile" "$evidence/release-turn.json"
}

pi_journey() {
    local driver=$1 pi=${AMPLEFILE_JOURNEY_PI:-}
    if [[ -z $pi ]]; then pi=$(command -v pi || :); fi
    [[ -x $pi ]] || {
        echo "Set AMPLEFILE_JOURNEY_PI to an independently provisioned Pi executable." >&2
        return 2
    }
    if [[ $driver == native-smoke ]]; then
        AMPLEFILE_TEST_X11_FOCUS=$(command -v xdotool) \
            "$build/examples/native_smoke" "$build" "$pi" "$evidence.json"
    else
        /usr/bin/python3 "$native/engine/pi-native-tools/run.py" "$build" "$pi" "$evidence.json"
    fi
}

# Run commands from this inventory only. A size means the command needs a
# display. "self" means the documented wrapper owns its Xvfb and session bus.
if [[ $child_entry == 1 ]]; then
    dir=$1
    isolation=$2
    shift 2
    mkdir -m 700 "$dir"
    evidence="$dir/evidence"
    # Resolve evidence arguments only after creating the per-journey root.
    args=()
    for arg; do
        args+=("${arg//\{evidence\}/$evidence}")
    done
    if [[ $isolation == self ]]; then
        fixture "$dir" "${args[@]}"
    else
        # Export the invoked shell function to the private-display shell.
        if declare -F "${args[0]}" >/dev/null; then export -f "${args[0]}"; fi
        export smoke evidence native parity build root
        fixture "$dir" session "$isolation" "$BASH" -c '"$@"' bash "${args[@]}"
    fi
    exit
fi

# window/README.md and the per-feature READMEs in product-parity.
journey window-smoke 1280x800 drive_smoke --isolated-display
journey window-folder-actions 1280x800 folder_actions --folder-actions-display
for mode in file-navigation file-window transfer-jobs background-menu open-with engine-crash trash child-chats chat-focus \
    still-running tray archives watch rich-links long-chat tour setup pictures attach; do
    journey "window-$mode" 1280x800 drive_smoke "--$mode-display"
done
journey window-questions 1440x900 drive_smoke --questions-display
journey window-questions-accessible 1440x900 drive_smoke --questions-accessible-display
journey window-reference 1920x1200 drive_reference --reference-display
journey window-eject-loop 1280x800 /usr/bin/python3 "$parity/eject-loop/journey.py" native '{evidence}'
journey window-eject-loop-reference 1280x800 /usr/bin/python3 "$parity/eject-loop/journey.py" release '{evidence}'
journey engine-lifetime 1280x800 "$smoke" --engine-lifetime "$build/amplefile-engine" '{evidence}'
journey window-recorder self "$build/record_journeys" "$build" '{evidence}'

for mode in setup questions accessible-question pictures; do
    journey "window-recorder-$mode" self "$build/record_journeys" "$build" '{evidence}' "--$mode-only"
done
for mode in dialog-motion panel-motion pointer-feedback; do
    journey "window-$mode" self window_pilot "--$mode" "$build/amplefile-desktop"
done
for mode in file-undo file-undo-burst appearance; do
    journey "window-$mode" self window_pilot "--$mode" "$release" "$build/amplefile-desktop" '{evidence}' 1
done

# The Rust probe runs its own D-Bus around its child. The Python walks own both
# the display and the bus, including their existing AT-SPI startup retry.
journey accessibility-smoke 1440x900 "$build/examples/accessibility_smoke" "$build/amplefile-desktop" '{evidence}.json'
for options in window dialogs chooser chooser-keys drives settings-controls request-work domain-controls caret-idle caret-idle-chooser; do
    journey "accessibility-$options" self accessibility_walk "$options"
done

for mode in history customize inspector worker search announcements pictures; do
    journey "panel-$mode" self bash "$parity/panel/verify.sh" "$mode"
done
journey request-work 1280x800 request_work
for mode in no-ai question-card single-choice panel-history folder-size tour first-tour customize-model \
    transcript-navigation steps interrupted-reply landing; do
    journey "request-work-$mode" 1280x800 request_work "--$mode"
done
journey request-work-compaction self request_compaction
journey settings-controls 1440x900 controls settings-controls
journey automation-settings 1440x900 controls automation-settings

for side in native release; do
    journey "agent-$side" 1280x900 agent "$side"
    journey "worker-chat-$side" self worker_chat "$side"
    journey "settings-$side" self bash "$parity/settings/run.sh" "$side"
done
for mode in index connect device; do
    journey "settings-native-$mode" self bash "$parity/settings/run.sh" "native-$mode"
done
for mode in rename move answer identity disconnect role recovery templates; do
    journey "domain2-$mode" self bash "$parity/domain2/run-window.sh" '{evidence}' "$build" "$mode"
done
for side in release preview; do
    journey "domain3-$side" self bash "$parity/domain3/run-window.sh" '{evidence}' "$side" "$build"
done
journey launch-paths-native 1280x900 launch_paths "$build/amplefile-desktop" native
journey launch-paths-release 1280x900 launch_paths "$release" released
journey terminal-window self terminal_window
journey appimage-activation self /usr/bin/python3 "$parity/appimage-activation.py" "${AMPLEFILE_JOURNEY_APPIMAGE:-}"
journey window-drag-outbound self linux_drag outbound
journey window-drag-links self linux_drag links
journey window-drag-chrome self linux_drag chrome
journey window-drag-nautilus self linux_drag nautilus
journey window-content-zoom self linux_drag zoom
journey window-agent-popover self linux_drag popover
for compositor in mutter niri; do
    journey "window-wayland-$compositor" 1440x900 /usr/bin/python3 \
        "$native/window/linux-drag/wayland-journey.py" "$build/amplefile-desktop" '{evidence}' "$compositor"
done
journey window-drag-terminal 1440x900 /usr/bin/python3 \
    "$native/window/linux-drag/wayland-journey.py" "$build/amplefile-desktop" '{evidence}' niri --terminal
journey clipboard-x11 self /usr/bin/python3 "$native/window/clipboard/nautilus-x11.py" "$build/amplefile-desktop" '{evidence}'
journey clipboard-wayland self bash "$native/window/qualify-wayland-clipboard.sh" "$build" '{evidence}'

for workload in contract mutate chats cli-flags; do
    journey "cli-$workload" self cli_contract "$workload"
done
journey profile-upgrade self profile_upgrade
journey native-installed-smoke 1280x800 pi_journey native-smoke
journey pi-native-tools 1280x800 pi_journey native-tools
journey computer-control-x11 self bash "$native/computer-control/private-display.sh" "$build/examples/private_display"
journey worker-permissions 1280x800 /usr/bin/python3 -B "$native/engine/worker-permissions/run.py" "$build/amplefile-engine" '{evidence}'
journey engine4-tool-contract 1280x800 /usr/bin/python3 "$native/engine/engine4-tool-contract.py" "$build" '{evidence}'
journey linux-wayland 1280x800 cargo test --manifest-path native/linux-wayland/Cargo.toml --target-dir target --locked --offline -j 3
journey harness_protocols 1280x800 cargo test --locked --offline -j 3 -p amplefile-engine --test harness_protocols
journey native-vendor-gpui self python3 "$root/scripts/check-gpui-vendor.py"
journey native-vendor-accesskit self python3 "$root/scripts/check-accesskit-vendor.py"

if [[ $filter == --list ]]; then exit 0; fi
if (( ${#names[@]} == 0 )); then
    printf 'No journeys matched %q. Use --list for the inventory.\n' "$filter" >&2
    exit 2
fi
printf '\n%-32s %s\n' Journey Result
for index in "${!names[@]}"; do
    printf '%-32s %s\n' "${names[index]}" "${results[index]}"
done
printf '\n%d passed, %d failed, %d blocked. Evidence in %s\n' \
    "$((${#names[@]} - failures - blocked))" "$failures" "$blocked" "$output"
if (( failures > 0 )); then exit 1; fi
if (( blocked > 0 )); then exit 77; fi
