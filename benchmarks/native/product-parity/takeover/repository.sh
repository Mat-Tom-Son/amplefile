#!/usr/bin/env bash
# Exercise the release workflow with deliberately small RPMs and a local release server.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/amplefile-repository-XXXXXXXX")
export GNUPGHOME="$scratch/gnupg"
export GIT_AUTHOR_NAME="AmpleFile qualification" GIT_AUTHOR_EMAIL=qualification@invalid
export GIT_COMMITTER_NAME="$GIT_AUTHOR_NAME" GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"
cleanup() {
  if [[ -v server ]]; then kill "$server" 2>/dev/null || true; wait "$server" || true; fi
  gpgconf --homedir "$GNUPGHOME" --kill all
  rm -rf "$scratch"
}
trap cleanup EXIT
mkdir -m 700 "$GNUPGHOME"
gpg --batch --passphrase '' --quick-gen-key 'AmpleFile disposable qualification' rsa2048 sign 1d
fixture="$scratch/source"
mkdir -p "$fixture"/{scripts,src/shared,packaging/native}
cp "$root"/scripts/{linux-package-repository.cjs,publish-linux-package-repository.mjs} "$fixture/scripts/"
cp "$root/src/shared/product-identity.json" "$fixture/src/shared/"
cp "$root/packaging/native/amplefile.repo.in" "$fixture/packaging/native/"
gpg --batch --armor --export > "$fixture/packaging/native/RPM-GPG-KEY-amplefile"
git init -q "$fixture"
git -C "$fixture" add .
git -C "$fixture" commit -qm 'First qualification release'
git -C "$fixture" tag linux-0.4.2
git -C "$fixture" commit --allow-empty -qm 'Second qualification release'
git -C "$fixture" tag linux-0.4.3
node -e 'const r=require(process.argv[1]); console.log(r.repositoryEntry(require(process.argv[2])).trimEnd())' \
  "$fixture/scripts/linux-package-repository.cjs" "$fixture/src/shared/product-identity.json" > "$scratch/amplefile.repo"
mkdir -p "$scratch"/{spec,build,published,verify-rpmdb}
git init -q "$scratch/repository"
run=(node "$fixture/scripts/publish-linux-package-repository.mjs")
"${run[@]}" check --build-dir "$scratch/build"

make_rpm() {
  local version=$1 name="AmpleFile-$1-1-linux-x86_64.rpm"
  cat > "$scratch/spec/repo.spec" <<SPEC
Name: amplefile-desktop
Version: $version
Release: 1
Summary: Disposable package repository fixture
License: MIT
BuildArch: x86_64
%description
Disposable package repository fixture.
%install
install -D -m 0644 "$scratch/amplefile.repo" "%{buildroot}/etc/yum.repos.d/amplefile.repo"
install -D -m 0644 "$fixture/packaging/native/RPM-GPG-KEY-amplefile" "%{buildroot}/etc/pki/rpm-gpg/RPM-GPG-KEY-amplefile"
%files
%config(noreplace) /etc/yum.repos.d/amplefile.repo
/etc/pki/rpm-gpg/RPM-GPG-KEY-amplefile
SPEC
  rpmbuild -bb --define "_topdir $scratch/spec" --define '_smp_build_ncpus 1' "$scratch/spec/repo.spec" > "$scratch/rpmbuild.log" 2>&1
  mv "$scratch/spec/RPMS/x86_64/amplefile-desktop-$version-1.x86_64.rpm" "$scratch/build/$name"
}
refuse() {
  local reason=$1
  shift
  if "$@" > "$scratch/refusal" 2>&1 || ! grep -F "$reason" "$scratch/refusal"; then
    cat "$scratch/refusal" >&2
    echo "Expected a refusal containing $reason" >&2
    exit 1
  fi
}
record_build() {
  local version=$1 source_tag=$2 dirty=$3
  local commit
  commit=$(git -C "$fixture" rev-parse "$source_tag^{commit}")
  python3 - "$scratch/build" "$version" "$commit" "$dirty" <<'PY'
from pathlib import Path
import hashlib
import json
import sys

out, version, commit, dirty = sys.argv[1:]
out = Path(out)

def record(path):
    return {"name": path.name, "bytes": path.stat().st_size,
            "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}

build = out / "linux-build.json"
build.write_text(json.dumps({"distribution": "rust-linux", "version": version, "rpmRelease": 1,
                             "sourceCommit": commit, "sourceDirty": dirty == "true",
                             "artifacts": [record(out / f"AmpleFile-{version}-1-linux-x86_64.rpm")]}))
(out / "release-source.json").write_text(json.dumps({"sourceCommit": commit, "build": record(build)}))
PY
}
make_rpm 0.4.2
make_rpm 0.4.3
a=AmpleFile-0.4.2-1-linux-x86_64.rpm
b=AmpleFile-0.4.3-1-linux-x86_64.rpm

python3 -u - "$scratch/published" > "$scratch/server.log" 2>&1 <<'PY' &
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import sys

with ThreadingHTTPServer(("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory=sys.argv[1])) as server:
    print(server.server_port, flush=True)
    server.serve_forever()
PY
server=$!
for ((try=0; try<50; try++)); do
  if [[ -s "$scratch/server.log" ]]; then break; fi
  sleep 0.1
done
read -r port < "$scratch/server.log"
[[ "$port" =~ ^[0-9]+$ ]]
prepare=( "${run[@]}" prepare --build-dir "$scratch/build" --no-fetch
          --download-base "http://127.0.0.1:$port/" --git-dir "$scratch/repository" )
sign=( "${run[@]}" sign --build-dir "$scratch/build" )
refuse "is not signed with the committed key" "${prepare[@]}" --tag linux-0.4.2
refuse "Record the Linux build" "${sign[@]}" --tag linux-0.4.2
record_build 0.4.2 linux-0.4.3 false
refuse "must match the clean release source" "${sign[@]}" --tag linux-0.4.2
record_build 0.4.2 linux-0.4.2 true
refuse "must match the clean release source" "${sign[@]}" --tag linux-0.4.2
record_build 0.4.2 linux-0.4.2 false
"${sign[@]}" --tag linux-0.4.2
"${sign[@]}" --tag linux-0.4.2
(cd "$scratch/build" && sha256sum --check SHA256SUMS)
rpmkeys --dbpath "$scratch/verify-rpmdb" --import "$fixture/packaging/native/RPM-GPG-KEY-amplefile"
rpm -K --dbpath "$scratch/verify-rpmdb" "$scratch/build/$a"
refuse "answered 404" "${prepare[@]}" --tag linux-0.4.2
cp "$scratch/build/$a" "$scratch/published/$a"
cp "$scratch/build/SHA256SUMS" "$scratch/published/"
"${prepare[@]}" --tag linux-0.4.2
refuse "is not newer" "${prepare[@]}" --tag linux-0.4.2
gpg --batch --passphrase '' --quick-gen-key 'Unrelated qualification signer' rsa2048 sign 1d
foreign=$(gpg --batch --with-colons --list-secret-keys 'Unrelated qualification signer' |
  awk -F: '$1 == "fpr" { print $10; exit }')
rpmsign --define "_gpg_path $GNUPGHOME" --define "_gpg_name $foreign" --addsign "$scratch/build/$b"
refuse "carries a signature the committed key does not verify" "${sign[@]}" --tag linux-0.4.3
rpmsign --delsign "$scratch/build/$b"
record_build 0.4.3 linux-0.4.3 false
"${sign[@]}" --tag linux-0.4.3
cp "$scratch/build/$a" "$scratch/published/$b"
refuse "is not the local signed RPM" "${prepare[@]}" --tag linux-0.4.3
cp "$scratch/build/$b" "$scratch/published/$b"
refuse "SHA256SUMS lists" "${prepare[@]}" --tag linux-0.4.3
cp "$scratch/build/SHA256SUMS" "$scratch/published/"
"${prepare[@]}" --tag linux-0.4.3
refuse "is not newer" "${prepare[@]}" --tag linux-0.4.2
test "$(git -C "$scratch/repository" rev-list --count refs/heads/linux-package-repository)" = 2
refuse "one push away" node "$root/scripts/publish-linux-package-repository.mjs" prepare \
  --tag linux-0.4.3 --git-dir "$root" --build-dir "$scratch/build" --no-fetch \
  --download-base "http://127.0.0.1:$port/"
refuse "has no secret key" node "$root/scripts/publish-linux-package-repository.mjs" check --build-dir "$scratch/build"
