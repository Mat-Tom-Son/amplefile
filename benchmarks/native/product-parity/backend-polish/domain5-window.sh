#!/usr/bin/env bash
set -euo pipefail
mode=${1:?Use native, native-fuse, or release}
case "$mode" in native|native-fuse|release) ;; *) exit 2 ;; esac
work=$(mktemp -d "$PWD/target/domain5-$mode.XXXXXX")
mkdir -p "$work"/{home,config,data,cache,runtime,profile,tmp}
chmod 700 "$work/runtime"
# Chromium uses TMPDIR in an AF_UNIX name. Keep that spelling short.
socket_path=$(mktemp -d /tmp/af5.XXXXXX)
ln -s "$work/tmp" "$socket_path/tmp"
cleanup() {
  local result=0
  if [[ "$mode" == native-fuse ]] && mountpoint -q "$work/Physical"; then
    fusermount3 -u "$work/Physical" || result=$?
  fi
  rm -f -- "$socket_path/tmp"
  rmdir -- "$socket_path"
  return "$result"
}
trap cleanup EXIT
if [[ "$mode" == native-fuse ]]; then
  mkdir "$work/Physical"
  truncate -s 48M "$work/ext4.img"
  mkfs.ext4 -q -F "$work/ext4.img"
  fuse2fs -o fakeroot "$work/ext4.img" "$work/Physical"
  mountpoint -q "$work/Physical"
fi
printf '%s\n' "$work"
env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u AT_SPI_BUS_ADDRESS -u DBUS_SESSION_BUS_ADDRESS \
  HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
  XDG_CACHE_HOME="$work/cache" XDG_RUNTIME_DIR="$work/runtime" TMPDIR="$socket_path/tmp" \
  AMPLEFILE_DESKTOP_STATE_DIR="$work/profile" AMPLEFILE_CLI_STATE_DIR="$work/profile" \
  AMPLEFILE_STATE_DIR="$work/profile" AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 \
  XDG_SESSION_TYPE=x11 GSETTINGS_BACKEND=memory PYTHONDONTWRITEBYTECODE=1 \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1280x800x24' \
  /usr/bin/python3 benchmarks/native/product-parity/backend-polish/domain5-window.py "$mode" "$work"
