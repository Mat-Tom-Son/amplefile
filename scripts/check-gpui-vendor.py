#!/usr/bin/env python3
"""Verify the vendored GPUI and GPUI Component sources and their recorded patches."""

import argparse
import hashlib
import io
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[1]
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
    "patches/mac-41-text-ranges.patch",
    "patches/mac-42-complete-file-drops.patch",
    "patches/mac-43-drop-feedback.patch",
    "patches/mac-44-dock-reopen.patch",
    "patches/mac-45-file-drop-operations.patch",
)


class Crate(NamedTuple):
    vendor: Path
    release: str
    archive_sha256: str
    tree_sha256: str
    patches: tuple[str, ...]


# The tree digest covers relative UTF-8 paths and file contents from the
# checksum-verified crate. Cargo skips downloads for local dependencies.
CRATES = (
    Crate(
        ROOT / "vendor/gpui",
        "gpui-0.2.2",
        "979b45cfa6ec723b6f42330915a1b3769b930d02b2d505f9697f8ca602bee707",
        "4d81c4aecc17dc9a7299638c268459cb325f890714456971593b366c9a02fb7f",
        PATCHES,
    ),
    Crate(
        ROOT / "vendor/gpui-component",
        "gpui-component-0.5.1",
        "d021d46b4088d3d93a57ccdf443da85695a77272108caca2f6fe5369f584966a",
        "aff585a47d7f2d4290418edd70b72fc5b51e5b125d7cff4bdba9fa0070bc21e1",
        ("patches/01-input.patch",),
    ),
)


def cached_archive(crate):
    cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    for candidate in sorted(cargo_home.glob(f"registry/cache/*/{crate.release}.crate")):
        archive = candidate.read_bytes()
        if hashlib.sha256(archive).hexdigest() == crate.archive_sha256:
            return archive
    raise SystemExit(f"Pass the original {crate.release}.crate when it is absent from the Cargo cache.")


def files(tree):
    if tree.is_symlink() or not tree.is_dir():
        raise SystemExit(f"Expected a source directory at {tree}.")
    names = set()
    for path in tree.rglob("*"):
        if path.is_symlink() or not (path.is_file() or path.is_dir()):
            raise SystemExit(f"Unexpected link or special file at {path}.")
        if path.is_file():
            names.add(path.relative_to(tree).as_posix())
    return names


def apply_patches(crate, tree, *, reverse=False):
    for patch in (reversed(crate.patches) if reverse else crate.patches):
        args = ["git", "apply", "--no-index"]
        if reverse:
            args.append("--reverse")
        subprocess.run(
            [*args, crate.vendor / patch],
            cwd=tree,
            env={**os.environ, "GIT_CEILING_DIRECTORIES": str(tree.parent)},
            check=True,
        )


def check_upstream(crate, tree):
    result = hashlib.sha256()
    for name in sorted(files(tree)):
        result.update(name.encode() + b"\0" + hashlib.sha256((tree / name).read_bytes()).digest())
    if result.hexdigest() != crate.tree_sha256:
        raise SystemExit(
            f"Upstream files differ from the pinned {crate.release} tree. "
            "Run this check with the original archive to see which files differ."
        )


def unpack(crate, archive, tree):
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as source:
        for member in source:
            parts = Path(member.name).parts
            if not member.isfile() or len(parts) < 2 or parts[0] != crate.release or ".." in parts:
                raise SystemExit(f"Unexpected archive member {member.name!r} in {crate.release}.")
            target = tree.joinpath(*parts[1:])
            target.parent.mkdir(parents=True, exist_ok=True)
            with source.extractfile(member) as data, target.open("xb") as output:
                shutil.copyfileobj(data, output)


def verify(crate, archive):
    actual = files(crate.vendor)
    records = {"PATCHES.md", *crate.patches}
    if missing := records - actual:
        raise SystemExit(f"Missing files in {crate.release} patch set. {', '.join(sorted(missing))}")
    with tempfile.TemporaryDirectory(prefix="check-gpui-") as temp:
        expected = Path(temp)
        if archive is None:
            for name in actual - records:
                target = expected / name
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(crate.vendor / name, target)
            apply_patches(crate, expected, reverse=True)
        else:
            unpack(crate, archive, expected)
        check_upstream(crate, expected)
        apply_patches(crate, expected)
        sources = files(expected)
        missing = sources - actual
        extra = actual - sources - records
        changed = {
            path for path in sources & actual
            if (expected / path).read_bytes() != (crate.vendor / path).read_bytes()
        }

    if missing or extra or changed:
        for label, paths in (("Missing", missing), ("Unexpected", extra), ("Changed", changed)):
            for path in sorted(paths):
                print(f"{label} {path}")
        raise SystemExit(f"Vendored {crate.release} differs from upstream plus the recorded patches.")
    print(f"{crate.release} matches the pinned upstream files and recorded patches.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", nargs="*", type=Path, help="Check the supplied crates or both cached archives.")
    parser.add_argument(
        "--from-tree", action="store_true", help="Reconstruct both upstream trees without a Cargo cache."
    )
    args = parser.parse_args()
    if args.from_tree and args.archives:
        parser.error("--from-tree cannot be combined with archives.")
    if args.archives:
        # Match the bytes, so a renamed original still selects the right package.
        supplied = {}
        for path in args.archives:
            if not path.is_file():
                parser.error(f"Expected a crate file at {path}.")
            archive = path.read_bytes()
            digest = hashlib.sha256(archive).hexdigest()
            crate = next((item for item in CRATES if item.archive_sha256 == digest), None)
            if crate is None:
                parser.error(f"{path} does not match either pinned crates.io checksum.")
            if crate in supplied:
                parser.error(f"Duplicate archive for {crate.release}.")
            supplied[crate] = archive
        for crate, archive in supplied.items():
            verify(crate, archive)
    else:
        for crate in CRATES:
            verify(crate, None if args.from_tree else cached_archive(crate))


if __name__ == "__main__":
    main()
