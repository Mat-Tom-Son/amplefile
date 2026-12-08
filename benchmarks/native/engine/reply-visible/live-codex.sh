#!/usr/bin/env bash
# Only the disposable desktop and a vendor process in a separate filesystem see the login.
set -euo pipefail
runner=$(realpath "$1"); kind=$2; bin=$(realpath "$3"); profile=$(realpath "$4"); evidence=$(realpath "$5"); name=$6; action=${7:-}
[[ $kind = release || $kind = native ]]
[[ -f $profile/fixture.json && -f $profile/pi/models.json && ! -e $evidence/$name.json ]]
[[ -z $action || $action = silver || $action = copper ]]
auth=${CODEX_HOME:-$HOME/.codex}/auth.json
[[ -f $auth && ! -L $auth ]]
vendor=$(realpath "$(command -v codex)")
ram=$(mktemp -d /dev/shm/amplefile-codex-visible.XXXXXXXX)
cleanup() { rm -rf -- "$ram"; }
trap cleanup EXIT
mkdir -m 700 "$ram/user" "$ram/engine" "$profile/live-tools"
umask 077
cp "$auth" "$ram/user/auth.json"
ln -s "$ram/user/auth.json" "$ram/engine/auth.json"
[[ ! -e $profile/home/.codex && ! -L $profile/home/.codex ]]
ln -s "$ram/user" "$profile/home/.codex"
python3 - "$profile" "$ram" "$vendor" <<'PY'
import os,shlex,sys
from pathlib import Path
profile,ram,vendor=map(Path,sys.argv[1:])
args=["bwrap","--unshare-user","--unshare-pid","--unshare-ipc","--unshare-uts","--die-with-parent","--clearenv","--ro-bind","/usr","/usr","--symlink","usr/bin","/bin","--symlink","usr/lib","/lib","--symlink","usr/lib64","/lib64","--ro-bind","/etc","/etc","--proc","/proc","--dev","/dev","--tmpfs","/tmp","--tmpfs","/run","--bind",str(profile),str(profile),"--bind",str(ram),str(ram),"--bind",str(ram/"engine"),str(profile/"state/engine/codex-home"),"--setenv","HOME",str(profile/"home"),"--setenv","CODEX_HOME",str(profile/"state/engine/codex-home"),"--setenv","PATH","/usr/local/bin:/usr/bin:/bin","--setenv","LANG","C.UTF-8","--ro-bind",str(vendor),"/vendor/codex"]
for d in ["/run/systemd/resolve","/run/NetworkManager"]:
    if Path(d).is_dir():args+=["--ro-bind",d,d]
tool=profile/"live-tools/codex"
tool.write_text("#!/bin/sh\nexec "+shlex.join(args)+' --chdir "$PWD" /vendor/codex "$@"\n')
tool.chmod(0o700)
PY
if [[ $kind = native ]]; then desktop="$bin/amplefile-desktop"; cli="$bin/amplefile"; else desktop=/opt/AmpleFile/amplefile-desktop; cli=/opt/AmpleFile/bin/amplefile; fi
env -u WAYLAND_DISPLAY AMPLEFILE_BENCH_LIVE_CODEX=ram-only AMPLEFILE_BENCH_LIVE_TURN="$action" AMPLEFILE_BENCH_CODEX_PROGRAM="$vendor" XDG_SESSION_TYPE=x11 VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json xvfb-run -a -s '-noreset -screen 0 1440x900x24' dbus-run-session -- "$runner" "$kind"-live-codex "$desktop" "$cli" "$profile" "$evidence/$name.json"
