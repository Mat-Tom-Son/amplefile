#!/usr/bin/env bash
# Source this helper before starting an isolated X11 window manager.
select_fixture_manager() {
    local source_dir=$1 build_dir=$2
    if [[ -n ${AMPLEFILE_PILOT_OPENBOX:-} ]]; then
        command -v "$AMPLEFILE_PILOT_OPENBOX" || {
            printf 'blocked: needs the configured X11 window manager %s\n' "$AMPLEFILE_PILOT_OPENBOX" >&2
            return 77
        }
    elif command -v openbox >/dev/null; then
        command -v openbox
    else
        if ! command -v cc >/dev/null; then
            echo 'blocked: needs Openbox or a C compiler for the local X11 window manager' >&2
            return 77
        fi
        mkdir -p "$build_dir" || return
        if [[ ! -x "$build_dir/fixture-wm" || "$source_dir/fixture-wm.c" -nt "$build_dir/fixture-wm" ]]; then
            if ! cc -Wall -Wextra "$source_dir/fixture-wm.c" -o "$build_dir/fixture-wm" -lX11; then
                echo 'blocked: needs Openbox or libX11 headers and libraries for the local X11 window manager' >&2
                return 77
            fi
        fi
        printf '%s\n' "$build_dir/fixture-wm"
    fi
}
