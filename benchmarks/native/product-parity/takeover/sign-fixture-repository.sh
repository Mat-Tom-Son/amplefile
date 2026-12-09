#!/usr/bin/env bash
# Sign RPM copies and local repository metadata with a fresh qualification key.
set -euo pipefail
if (( $# < 2 )); then
    echo "Usage: $0 OUTPUT_DIRECTORY RPM [RPM ...]" >&2
    exit 2
fi
out=$1
shift
mkdir "$out"
scratch=$(mktemp -d "${TMPDIR:-/tmp}/amplefile-proof-key.XXXXXXXX")
export GNUPGHOME="$scratch/keyring"
mkdir -m 700 "$GNUPGHOME"
trap 'gpgconf --homedir "$GNUPGHOME" --kill all; rm -rf -- "$scratch"' EXIT
gpg --homedir "$GNUPGHOME" --batch --passphrase '' \
    --quick-gen-key 'AmpleFile local DNF qualification' rsa2048 sign 1d
signer=$(gpg --homedir "$GNUPGHOME" --batch --with-colons --list-secret-keys |
    awk -F: '$1 == "fpr" {print $10; exit}')
gpg --homedir "$GNUPGHOME" --batch --armor --export "$signer" > "$out/public.asc"
mkdir "$scratch/rpmdb"
rpmkeys --dbpath "$scratch/rpmdb" --import "$out/public.asc"

for source in "$@"; do
    edition=$(rpm -qp --qf '%{VERSION}-%{RELEASE}' "$source")
    repo="$out/$edition"
    mkdir "$repo"
    rpm="$repo/${source##*/}"
    cp --reflink=auto "$source" "$rpm"
    rpmsign --define "_gpg_path $GNUPGHOME" --define "_gpg_name $signer" \
        --define '_gpg_digest_algo sha512' --addsign "$rpm"
    rpm -K --dbpath "$scratch/rpmdb" "$rpm"
    createrepo_c --workers 1 --checksum sha256 --general-compress-type=gz --no-database "$repo"
    metadata="$repo/repodata/repomd.xml"
    gpg --homedir "$GNUPGHOME" --batch --local-user "$signer" --armor --detach-sign "$metadata"
    gpg --homedir "$GNUPGHOME" --batch --verify "$metadata.asc" "$metadata"
    sha256sum "$rpm" "$metadata" "$metadata.asc"
done
