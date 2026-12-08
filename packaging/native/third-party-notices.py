#!/usr/bin/env python3
"""Collect the distributed notices of the locked Linux preview dependencies."""

import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
TARGET = "x86_64-unknown-linux-gnu"


def packages(manifest):
    command = [
        "cargo", "metadata", "--locked", "--offline", "--format-version", "1",
        "--all-features", "--filter-platform", TARGET, "--manifest-path", manifest,
    ]
    metadata = json.loads(subprocess.check_output(command))
    return [package for package in metadata["packages"] if package["source"]]


def notices(package):
    root = Path(package["manifest_path"]).parent
    prefix = ("license", "licence", "copying", "copyright", "notice", "unlicense")
    files = {path for path in root.iterdir() if path.is_file()
             and path.name.lower().startswith(prefix)}
    if package["license_file"]:
        files.add(root / package["license_file"])
    return sorted(files)


def main():
    man = ("Cargo.toml", "native/linux-wayland/Cargo.toml")
    all_packages = {p["id"]: p for m in man for p in packages(ROOT / m)}
    print("Third-party notices for the AmpleFile Rust preview on Linux")
    print("Includes optional build features and build-time dependencies.")
    print("Node, npm and the embedding model carry their own licenses in the bundle.")
    for package in sorted(all_packages.values(), key=lambda p: (p["name"], p["version"], p["id"])):
        print(f'\n## {package["name"]} {package["version"]}')
        print(f'Source: {package["repository"] or package["source"]}')
        print(f'License: {package["license"] or package["license_file"]}')
        if not (package["license"] or package["license_file"]):
            raise SystemExit(f'Unknown license for {package["id"]}')
        for path in notices(package):
            print(f"\n{path.name}\n")
            print(path.read_text(errors="replace"))


if __name__ == "__main__":
    if len(sys.argv) != 1:
        raise SystemExit("Usage: third-party-notices.py > THIRD-PARTY-LICENSES.txt")
    main()
