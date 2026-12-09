#!/bin/sh
# Run inside the reused disposable Fedora container after installing 0.4.1.
set -eu
test -e /run/.containerenv
scratch=$(mktemp -d /tmp/amplefile-rollback.XXXXXXXX)
trap 'rm -rf -- "$scratch"' EXIT
chown nobody "$scratch"
cli=/usr/bin/amplefile
check_cli() {
    stage=$1 version=$2 target=$3
    test "$(rpm -q --qf '%{VERSION}-%{RELEASE}' amplefile-desktop)" = "$version-1"
    test "$(command -v amplefile)" = "$cli"
    test "$(readlink "$cli")" = "$target"
    test -x "$cli"
    home="$scratch/$stage"
    runuser -u nobody -- mkdir -m 700 -p "$home"/home "$home"/config "$home"/data "$home"/cache "$home"/run
    result=$(runuser -u nobody -- env -i PATH=/usr/bin:/bin HOME="$home/home" \
        XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data" XDG_CACHE_HOME="$home/cache" \
        XDG_RUNTIME_DIR="$home/run" XDG_SESSION_TYPE=x11 GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local \
        AMPLEFILE_CLI_TIMEOUT_MS=15000 AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 \
        timeout -k 4 25 dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1440x900x24' \
        amplefile version --json)
    printf '%s\n' "$result" | python3 -c 'import json, sys
data = json.load(sys.stdin)
assert data["ok"] and data["data"]["version"] == sys.argv[1], data
print(json.dumps(data, sort_keys=True))' "$version"
    printf '%s %s %s -> %s\n' "$stage" "$version-1" "$cli" "$target"
}
repo=/etc/yum.repos.d/takeover-rollback.repo
cat > "$repo" <<'REPO'
[takeover-rollback]
name=Takeover rollback proof
baseurl=file:///proof/rollback/repo
gpgkey=file:///proof/rollback/public.asc
gpgcheck=1
repo_gpgcheck=1
enabled=0
REPO
legacy=/opt/AmpleFile/bin/amplefile
native=/opt/AmpleFile/amplefile
original=/proof/downloads/AmpleFile-0.4.1-1-linux-x86_64.rpm
candidate=0.4.4
rpm -q dnf5 rpm
rpm -K "$original"
check_cli baseline 0.4.1 "$legacy"
dnf -y --refresh --repo=takeover-rollback upgrade amplefile-desktop
check_cli upgrade "$candidate" "$native"
dnf -y --disablerepo='*' --setopt=localpkg_gpgcheck=1 downgrade "$original"
check_cli downgrade 0.4.1 "$legacy"
dnf -y --refresh --repo=takeover-rollback upgrade amplefile-desktop
check_cli reupgrade "$candidate" "$native"
