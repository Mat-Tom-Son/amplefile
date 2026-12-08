#!/usr/bin/env bash
set -euo pipefail
work=$(mktemp -d "$PWD/target/noreplace-mount.XXXXXX")
cleanup() {
  if mountpoint -q "$work/mount"; then
    fusermount3 -u "$work/mount" || return
  fi
  rm -rf -- "$work"
}
trap cleanup EXIT
mkdir -p "$work"/{mount,home,config,data,cache,tmp}
truncate -s 48M "$work/ext4.img"
mkfs.ext4 -q -F "$work/ext4.img"
fuse2fs -o fakeroot "$work/ext4.img" "$work/mount"
mountpoint -q "$work/mount"
env HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
  XDG_CACHE_HOME="$work/cache" TMPDIR="$work/tmp" \
  RUSTUP_HOME="$(rustup show home)" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" \
  AMPLEFILE_TEST_NOREPLACE_MOUNT="$work/mount" \
  cargo test --locked --offline -j 2 -p amplefile-core --lib --test transfer filesystem_without_noreplace
