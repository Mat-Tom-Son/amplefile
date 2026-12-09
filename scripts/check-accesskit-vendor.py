#!/usr/bin/env python3
"""Verify the retained AccessKit sources against the patched crates.io archive."""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
VENDOR = ROOT / "vendor" / "accesskit_atspi_common"
RELEASE = "accesskit_atspi_common-0.21.2"
CHECKSUM = "49d8189d4f4ea662799d2ecfc5274643d6c00ae0537f3b117e59cb71674ebb0a"
PATCHES = ("patches/01-atspi-states.patch", "patches/02-active-descendant-events.patch")
# These are separate from the archive and come from its recorded Git commit.
LICENSES = {
    "LICENSE-APACHE": "62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a",
    "LICENSE-MIT": "23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3",
    "LICENSE.chromium": "845022e0c1db1abb41a6ba4cd3c4b674ec290f3359d9d3c78ae558d4c0ed9308",
}


def cached_archive():
    cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for candidate in sorted(cargo_home.glob(f"registry/cache/*/{RELEASE}.crate")):
        if digest(candidate) == CHECKSUM:
            return candidate
    raise SystemExit(f"Pass the original {RELEASE}.crate when it is absent from the Cargo cache.")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", nargs="?", type=Path)
    archive = parser.parse_args().archive or cached_archive()
    if digest(archive) != CHECKSUM:
        raise SystemExit(f"{archive} does not match the pinned crates.io checksum.")

    with tempfile.TemporaryDirectory(prefix="check-accesskit-") as temp:
        expected = Path(temp)
        with tarfile.open(archive, "r:gz") as source:
            for member in source.getmembers():
                path = Path(member.name).relative_to(RELEASE)
                if member.isfile() and (
                    path.as_posix() in {"Cargo.toml", "README.md"} or path.is_relative_to("src")
                ):
                    target = expected / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(source.extractfile(member).read())
        subprocess.run(
            ["git", "apply", "--no-index", *(VENDOR / path for path in PATCHES)],
            cwd=expected,
            check=True,
        )
        expected_files = {
            path.relative_to(expected).as_posix(): digest(path)
            for path in expected.rglob("*")
            if path.is_file()
        } | LICENSES

    actual = {
        path.relative_to(VENDOR).as_posix()
        for path in VENDOR.rglob("*")
        if path.is_file() or path.is_symlink()
    }
    expected_paths = expected_files.keys() | {"PATCHES.md", *PATCHES}
    missing = expected_paths - actual
    extra = actual - expected_paths
    changed = {
        path for path, checksum in expected_files.items()
        if path in actual and ((VENDOR / path).is_symlink() or digest(VENDOR / path) != checksum)
    }
    if missing or extra or changed:
        for label, paths in (("Missing", missing), ("Unexpected", extra), ("Changed", changed)):
            for path in sorted(paths):
                print(f"{label}: {path}")
        raise SystemExit("Vendored AccessKit differs from upstream plus the recorded patches.")
    print(f"{RELEASE} matches its archive, patches, and upstream license files.")


if __name__ == "__main__":
    main()
