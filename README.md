# AmpleFile Linux package repository

This branch is generated. It is not AmpleFile's source code, and
nothing on it is edited by hand.

It is the Fedora package repository for the AmpleFile Linux
preview RPM: the signed dnf metadata under `rpm/x86_64/`, which
dnf reads from

    https://raw.githubusercontent.com/Mat-Tom-Son/amplefile/linux-package-repository/rpm/$basearch

Installing the amplefile-desktop RPM enrols a computer: it adds
`/etc/yum.repos.d/amplefile.repo` and the public key
`/etc/pki/rpm-gpg/RPM-GPG-KEY-amplefile`, and dnf then checks this repository with
the rest of the system's updates. dnf checks both the package signature and
the signature on `repodata/repomd.xml` (`repomd.xml.asc`).

The RPM itself is not on this branch. It is an asset of the GitHub prerelease
for its tag, and the metadata points there.

The repository lists only the newest build:

- amplefile-desktop 0.3.5-1 (x86_64), from [linux-0.3.5](https://github.com/Mat-Tom-Son/amplefile/releases/tag/linux-0.3.5)
- `AmpleFile-0.3.5-1-linux-x86_64.rpm`, sha256 `da07c1d4788e3d7f9eed3e5582ade9aa92c6028e2344e745d0a34e6514de4b45`
- signed with the key 315D9CFCD9A8B3E2338D06996457F0AAD7F8AAB1

`npm run desktop:linux:repository -- prepare` in the source repository
rewrites this whole branch for each build. See docs/linux-build.md there.
