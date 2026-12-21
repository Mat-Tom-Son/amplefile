#!/usr/bin/env python3
"""Collect the distributed notices of locked native dependencies."""

import json
import re
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
MAC = sys.argv[1:] == ["--mac"]
TARGET = "aarch64-apple-darwin" if MAC else "x86_64-unknown-linux-gnu"
MIT_PERMISSION = (ROOT / "LICENSE").read_text().split("Permission is hereby granted", 1)[1]
# Upstream MIT notices for packages published without a root license or authors.
MIT_COPYRIGHTS = json.loads(Path(__file__).with_name("mit-copyrights.json").read_bytes())


def packages(manifest):
    command = [
        "cargo", "metadata", "--locked", "--offline", "--format-version", "1",
        "--all-features", "--filter-platform", TARGET, "--manifest-path", manifest,
    ]
    metadata = json.loads(subprocess.check_output(command))
    return [
        package for package in metadata["packages"]
        if package["source"] or Path(package["manifest_path"]).is_relative_to(ROOT / "vendor")
    ]


def notices(package):
    root = Path(package["manifest_path"]).parent
    prefix = ("license", "licence", "copying", "copyright", "notice", "unlicense")
    files = {path for path in root.iterdir() if path.is_file()
             and path.name.lower().startswith(prefix)}
    if package["license_file"]:
        files.add(root / package["license_file"])
    return sorted(files)


def missing_mit_notice(package):
    if "MIT" not in re.findall(r"[A-Za-z0-9.-]+", package["license"] or ""):
        return None
    version = f'{package["name"]}@{package["version"]}'
    pinned = MIT_COPYRIGHTS.get(version)
    if pinned:
        copyright = pinned["copyright"]
    else:
        authors = [author.split(" <", 1)[0] for author in package["authors"]]
        if not authors:
            raise SystemExit(f"Missing MIT copyright attribution for {version}")
        copyright = "Copyright (c) " + ", ".join(authors)
    return f"{copyright}\n\nPermission is hereby granted{MIT_PERMISSION}"


def main():
    man = ("Cargo.toml",) if MAC else ("Cargo.toml", "native/linux-wayland/Cargo.toml")
    all_packages = {p["id"]: p for m in man for p in packages(ROOT / m)}
    supplements = {}
    print("Third-party notices for AmpleFile on macOS" if MAC else "Third-party notices for the AmpleFile Rust preview on Linux")
    print("Includes optional build features and build-time dependencies.")
    if MAC:
        print("The document reader and embedding model carry their own licenses in the bundle.")
        print("\n## Electron patches to Squirrel.Mac")
        print((ROOT / "node_modules/electron/dist/LICENSE").read_text())
        # Some Cargo archives omit the license that lives at their repository root.
        # Pin the precise versions covered by each upstream notice.
        folder = Path(__file__).with_name("macos-licenses")
        crates = json.loads((folder / "crates.json").read_bytes())
        supplements = {key: name for name, versions in crates.items() for key in versions}
        for name in ["Squirrel.Mac", "Mantle", "ReactiveObjC", *crates]:
            print(f"\n## {name}")
            print((folder / (name + ".txt")).read_text())
    else:
        print("Node, npm and the embedding model carry their own licenses in the bundle.")
    for package in sorted(all_packages.values(), key=lambda p: (p["name"], p["version"], p["id"])):
        print(f'\n## {package["name"]} {package["version"]}')
        print(f'Source: {package["repository"] or package["source"]}')
        print(f'License: {package["license"] or package["license_file"]}')
        if not (package["license"] or package["license_file"]):
            raise SystemExit(f'Unknown license for {package["id"]}')
        files = notices(package)
        version = f'{package["name"]}@{package["version"]}'
        if version in supplements:
            print(f"See {supplements[version]} above.")
        elif not files and (notice := missing_mit_notice(package)):
            print(f"\nMIT License\n\n{notice}")
        elif MAC and not files:
            raise SystemExit(f"Missing license text for {version}")
        # llama-cpp-sys distributes the upstream C/C++ library as well as Rust bindings.
        if package["name"] == "llama-cpp-sys-2":
            files.append(Path(package["manifest_path"]).parent / "llama.cpp/LICENSE")
        for path in files:
            print(f"\n{path.relative_to(Path(package['manifest_path']).parent)}\n")
            print(path.read_text(errors="replace"))


if __name__ == "__main__":
    if len(sys.argv) != 1 and not MAC:
        raise SystemExit("Usage: third-party-notices.py [--mac] > THIRD-PARTY-LICENSES.txt")
    main()
