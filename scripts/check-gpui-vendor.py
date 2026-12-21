#!/usr/bin/env python3
"""Verify the retained GPUI sources against the patched crates.io archive."""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
VENDOR = ROOT / "vendor" / "gpui"
RELEASE = "gpui-0.2.2"
CHECKSUM = "979b45cfa6ec723b6f42330915a1b3769b930d02b2d505f9697f8ca602bee707"
PATCHES = (
    "patches/01-file-drag-api.patch",
    "patches/01-wayland-file-drag.patch",
    "patches/01-x11-file-drag.patch",
    "patches/02-text-drop-api.patch",
    "patches/02-wayland-text-drops.patch",
    "patches/02-x11-text-drops.patch",
    "patches/03-content-scale.patch",
    "patches/04-anchored-popups.patch",
    "patches/05-wayland-dialogs.patch",
    "patches/06-popup-initial-commit.patch",
    "patches/07-x11-drag-review.patch",
    "patches/08-wayland-drag-and-popup-review.patch",
    "patches/09-external-drop-and-popup-hooks.patch",
    "patches/10-wayland-fixed-window-geometry.patch",
    "patches/11-wayland-clipboard-data-device.patch",
    "patches/12-wayland-external-drag-target.patch",
    "patches/13-paint-transform.patch",
    "patches/14-paint-capture.patch",
    "patches/15-style-transitions.patch",
    "patches/16-backdrop-blur.patch",
    "patches/17-lazy-paint-capture.patch",
    "patches/18-local-backdrop-blur.patch",
    "patches/19-style-transition-cost.patch",
    "patches/20-active-release.patch",
    "patches/21-dialog-control-paint.patch",
    "patches/22-sharp-control-shadows.patch",
    "patches/23-retained-glyph-ramp.patch",
    "patches/24-glyph-patch-transfer.patch",
    "patches/25-x11-glyph-damage.patch",
    "patches/26-glyph-ramp-pipeline.patch",
    "patches/window-27-inset-outline.patch",
    "patches/vendor-hygiene-28-taffy-f32.patch",
    "patches/filelist-28-uniform-item-size.patch",
    "patches/filelist-29-clipped-quad-raster.patch",
    "patches/chat-31-x11-popover-placement.patch",
    "patches/chat-32-trailing-space-wrap.patch",
    "patches/chat-33-typographic-word-wrap.patch",
    "patches/mac-34-key-window-reentry.patch",
    "patches/mac-35-file-drag.patch",
    "patches/36-tooltip-scroll.patch",
    "patches/mac-37-popup-animation.patch",
    "patches/mac-38-idle-display-link.patch",
    "patches/mac-39-application-menus.patch",
    "patches/mac-40-quit-request.patch",
)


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

    with tempfile.TemporaryDirectory(prefix="check-gpui-") as temp:
        expected = Path(temp)
        with tarfile.open(archive, "r:gz") as source:
            for member in source.getmembers():
                path = Path(member.name).relative_to(RELEASE)
                if member.isfile():
                    target = expected / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(source.extractfile(member).read())
        for patch in PATCHES:
            subprocess.run(
                ["git", "apply", "--no-index", VENDOR / patch],
                cwd=expected,
                env={**os.environ, "GIT_CEILING_DIRECTORIES": str(expected.parent)},
                check=True,
            )
        expected_files = {
            path.relative_to(expected).as_posix(): digest(path)
            for path in expected.rglob("*")
            if path.is_file()
        }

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
        raise SystemExit("Vendored GPUI differs from upstream plus the recorded patches.")
    print(f"{RELEASE} matches its archive and recorded patches.")


if __name__ == "__main__":
    main()
