#!/usr/bin/env bash
set -euo pipefail
backend="${1:?Pass gnome-libsecret or kwallet6.}"
[[ "$backend" == gnome-libsecret || "$backend" == kwallet6 ]]
test_binary=$(realpath "${2:?Pass the released-identity Engine unit test executable.}")
node=$(command -v node)
driver=$(realpath "$(dirname "$0")/release-desktop.mjs")
# The socket and profile must use short paths for sun_path and Chromium.
base=${TMPDIR:-/tmp}
if (( ${#base} > 50 )); then base=/tmp; fi
work=$(mktemp -d "$base/amplefile-image-keyring-XXXXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -m 700 "$work"/{home,run,config,data,cache,profile,tmp}
cat > "$work/session.conf" <<BUS
<busconfig><type>session</type><listen>unix:path=$work/session</listen><auth>EXTERNAL</auth><policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
BUS
env -i HOME="$work/home" XDG_RUNTIME_DIR="$work/run" XDG_CONFIG_HOME="$work/config" \
  XDG_DATA_HOME="$work/data" XDG_CACHE_HOME="$work/cache" TMPDIR="$work/tmp" \
  AMPLEFILE_DESKTOP_STATE_DIR="$work/profile" AMPLEFILE_KEYRING_TEST_DIR="$work" \
  AMPLEFILE_PRIVATE_KEYRING_TEST=disposable-test AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 \
  XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local \
  LANG=C.UTF-8 PATH=/usr/bin:/bin \
  dbus-run-session --config-file="$work/session.conf" -- xvfb-run -a -s '-noreset -screen 0 1280x800x24' \
  bash -eu -s -- "$backend" "$work" "$node" "$driver" "$test_binary" <<'PROBE'
backend=$1 work=$2 node=$3 driver=$4 test_binary=$5
stop() {
  local pid=$1 try
  kill -TERM "$pid" 2>/dev/null || true
  for ((try=0; try<20; try++)); do
    if ! kill -0 "$pid" 2>/dev/null; then
      wait "$pid" 2>/dev/null || true
      return
    fi
    sleep 0.05
  done
  kill -KILL "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
}
cleanup() {
  if [[ -v app ]]; then
    kill -TERM -- "-$app" 2>/dev/null || true
    wait "$app" 2>/dev/null || true
    kill -KILL -- "-$app" 2>/dev/null || true
  fi
  if [[ -v wallet ]]; then stop "$wallet"; fi
  if [[ -v keyring ]]; then stop "$keyring"; fi
}
trap cleanup EXIT
printf %s disposable-unlock > "$work/password"
gnome-keyring-daemon --foreground --unlock --components=secrets < "$work/password" > "$work/keyring.log" 2>&1 &
keyring=$!
ready=false
for ((try=0; try<100; try++)); do
  if gdbus call --session --dest org.freedesktop.secrets --object-path /org/freedesktop/secrets --method org.freedesktop.DBus.Peer.Ping >/dev/null 2>&1; then
    ready=true
    break
  fi
  sleep 0.05
done
[[ "$ready" == true ]]
if [[ "$backend" == kwallet6 ]]; then
  export KDE_SESSION_VERSION=6 XDG_CURRENT_DESKTOP=KDE
  printf '[KSecretD]\nEnabled=false\n' > "$XDG_CONFIG_HOME/kwalletrc"
  kwalletd6 > "$work/wallet.log" 2>&1 &
  wallet=$!
  ready=false
  for ((try=0; try<100; try++)); do
    if gdbus call --session --dest org.kde.kwalletd6 --object-path /modules/kwalletd6 --method org.kde.KWallet.isEnabled 2>/dev/null | grep -q true; then
      ready=true
      break
    fi
    sleep 0.05
  done
  if [[ "$ready" != true ]]; then
    cat "$work/wallet.log" >&2
    exit 1
  fi
else
  export XDG_CURRENT_DESKTOP=GNOME
fi
setsid /opt/AmpleFile/amplefile-desktop --password-store="$backend" --remote-debugging-port=0 \
  --disable-gpu --ozone-platform=x11 > "$work/electron.log" 2>&1 &
app=$!
if ! timeout 60 "$node" "$driver" "$AMPLEFILE_DESKTOP_STATE_DIR/DevToolsActivePort"; then
  tail -25 "$work/electron.log" >&2
  exit 1
fi
kill -TERM -- "-$app"
for ((try=0; try<100; try++)); do
  if ! kill -0 "$app" 2>/dev/null; then break; fi
  sleep 0.05
done
kill -KILL -- "-$app" 2>/dev/null || true
wait "$app" || true
unset app
AMPLEFILE_RELEASED_KEY_BACKEND="$backend" timeout 40 "$test_binary" --ignored --exact \
  image_provider::tests::picture_with_key_saved_by_release
PROBE
