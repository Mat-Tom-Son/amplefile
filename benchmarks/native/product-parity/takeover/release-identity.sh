#!/usr/bin/env bash
# Run the real Cargo identity build script against a small disposable checkout.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/amplefile-identity.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
cd "$scratch"
mkdir -p crates/amplefile-core/src packaging/native src/shared
cp "$root"/packaging/native/{identity.rs,reader-models.rs,product-identity.json} packaging/native/
cp "$root/src/shared/product-identity.json" src/shared/
cat > crates/amplefile-core/Cargo.toml <<'TOML'
[package]
name = "amplefile-identity-proof"
version = "0.1.0"
edition = "2024"
build = "../../packaging/native/identity.rs"

[features]
document-reader = []

[build-dependencies]
serde_json = "1"
sha2 = "0.10"

[workspace]
TOML
cat > crates/amplefile-core/src/main.rs <<'RS'
include!(concat!(env!("OUT_DIR"), "/product_identity.rs"));

fn main() {
    println!("{VERSION} {:?}", LINUX_RPM_RELEASE);
}
RS
printf '/target/\n' > .gitignore
export CARGO_TARGET_DIR="$scratch/target"
cargo generate-lockfile --offline --manifest-path crates/amplefile-core/Cargo.toml
git init -q
git add .
git -c user.name=Qualification -c user.email=qualification@invalid commit --no-gpg-sign -qm 'First qualification commit'
git tag --no-sign linux-7.8.9
git -c user.name=Qualification -c user.email=qualification@invalid commit --no-gpg-sign --allow-empty -qm 'Second qualification commit'
git -c user.name=Qualification -c user.email=qualification@invalid tag --no-sign -a -m 'Qualification' linux-7.8.9-2
build=(cargo build --locked --offline -j 1 --manifest-path crates/amplefile-core/Cargo.toml)
refuse() {
    local reason=$1
    shift
    if "$@" > "$CARGO_TARGET_DIR/refusal.log" 2>&1 ||
        ! rg -F "$reason" "$CARGO_TARGET_DIR/refusal.log"; then
        cat "$CARGO_TARGET_DIR/refusal.log" >&2
        exit 1
    fi
}

mkdir -p "$CARGO_TARGET_DIR"
export AMPLEFILE_LINUX_RELEASE_TAG=linux-7.8.9-2
refuse 'with --release' "${build[@]}"
env -u AMPLEFILE_LINUX_RELEASE_TAG "${build[@]}"
test "$("$CARGO_TARGET_DIR/debug/amplefile-identity-proof")" = '0.1.0 None'
"${build[@]}" --release
test "$("$CARGO_TARGET_DIR/release/amplefile-identity-proof")" = '7.8.9 Some(2)'
touch untracked-proof
# The ordinary optimized artifact is already cached when we introduce dirt.
refuse 'clean source checkout' "${build[@]}" --release
rm untracked-proof
refuse 'must point at HEAD' env AMPLEFILE_LINUX_RELEASE_TAG=linux-7.8.9 "${build[@]}" --release
refuse 'does not resolve to a commit' env AMPLEFILE_LINUX_RELEASE_TAG=linux-7.8.10 "${build[@]}" --release
"${build[@]}" --release
test "$("$CARGO_TARGET_DIR/release/amplefile-identity-proof")" = '7.8.9 Some(2)'
