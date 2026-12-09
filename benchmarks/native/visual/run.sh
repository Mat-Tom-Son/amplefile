#!/usr/bin/env bash
set -euo pipefail
export PYTHONDONTWRITEBYTECODE=1

here=$(cd -- "$(dirname -- "$0")" && pwd)
repo=$(cd -- "$here/../../.." && pwd)
lanes=$(dirname -- "$repo")
reference="$lanes/journey-flakes/target/journey-merge/reference-0.4.1/extracted/opt/AmpleFile/amplefile-desktop"
tools="$lanes/motion-window/target/motion-tools"

if [[ ${1:-} == --help ]]; then
    exec /usr/bin/python3 "$here/run.py" "$@"
fi

export VISUAL_RELEASE=${VISUAL_RELEASE:-$reference}
export VISUAL_RUST=${VISUAL_RUST:-$repo/target/debug/amplefile-desktop}
export VISUAL_NODE=${VISUAL_NODE:-$(command -v node)}
export VISUAL_XDOTOOL=${VISUAL_XDOTOOL:-$(command -v xdotool || printf '%s' "$tools/xdotool")}
export VISUAL_OPENBOX=${VISUAL_OPENBOX:-$(command -v openbox || printf '%s' "$tools/openbox")}

exec /usr/bin/python3 "$here/run.py" "$@"
