#!/usr/bin/env bash
# Exercise the real RPM monitor with an unpublished, disposable release identity.
set -euo pipefail

repo=$(git rev-parse --show-toplevel)
cd "$repo"
if [[ -n $(git status --porcelain --untracked-files=all) ]]; then
    echo 'Commit the candidate source before building the update fixture.' >&2
    exit 2
fi

commit=$(git rev-parse HEAD)
objects=$(git rev-parse --path-format=absolute --git-path objects)
fixture=$(mktemp -d "$repo/target/ui-update-source.XXXXXX")
git init -q --bare "$fixture/git"
printf '%s\n' "$objects" > "$fixture/git/objects/info/alternates"
export GIT_DIR="$fixture/git" GIT_WORK_TREE="$repo"
git symbolic-ref HEAD refs/heads/candidate
git update-ref HEAD "$commit"
git update-ref refs/tags/linux-0.4.2 "$commit"
git read-tree HEAD

export AMPLEFILE_LINUX_RELEASE_TAG=linux-0.4.2
export CARGO_PROFILE_RELEASE_OPT_LEVEL=0 CARGO_PROFILE_RELEASE_LTO=off
cargo build --release --locked --offline -j 4 --bins     -p amplefile-desktop -p amplefile-host -p amplefile-cli
