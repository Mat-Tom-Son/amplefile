#!/usr/bin/env python3
"""Read-only verification of native preview packages from a known bundle."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile

IDENTITY = json.loads(Path(__file__).with_name("product-identity.json").read_bytes())
NAME = IDENTITY["packageName"]
APP_ID = IDENTITY["appId"]
PREFIX = Path("opt") / NAME
DESKTOP = Path("usr/share/applications") / f"{APP_ID}.desktop"
ALIAS = Path("usr/bin") / IDENTITY["cliCommand"]
ICONS = Path("usr/share/icons/hicolor")
SIZES = (16, 24, 32, 48, 64, 128, 256, 512)
EXECUTABLES = (
    "amplefile-desktop", "amplefile-engine", "amplefile",
    "amplefile-wayland", "amplefile-document-reader", "amplefile-index-worker",
)
COMMON_REQUIRES = {"mesa-vulkan-drivers", "xdg-desktop-portal", "xdg-utils"}
COMMON_RECOMMENDS = {"gnome-keyring", "poppler-utils", "udisks2"}


def ensure(condition, message):
    if not condition:
        raise SystemExit(message)


def capture(*args):
    return subprocess.check_output(args, text=True).strip()


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def names(lines):
    return {line.split()[0] for line in lines if line.strip()}


def requires(actual, expected, label):
    ensure(not expected - actual, f"Missing {label}: {', '.join(sorted(expected - actual))}")


def unpack_rpm(artifact, root):
    subprocess.run(["rpm", "-K", "--nosignature", artifact], stdout=subprocess.DEVNULL, check=True)
    name, homepage, packager = capture("rpm", "-qp", "--qf", "%{NAME}\n%{URL}\n%{PACKAGER}", artifact).splitlines()
    ensure(name == NAME and homepage == "https://amplefile.com" and packager == "Mat-Tom-Son",
           "The RPM identifies a different application.")
    license_terms = set(capture("rpm", "-qp", "--qf", "%{LICENSE}", artifact).split(" AND "))
    requires(license_terms, {"Artistic-2.0", "MIT", "Apache-2.0", "ISC", "Unicode-3.0"},
             "RPM license terms")
    requires(
        names(capture("rpm", "-qp", "--requires", artifact).splitlines()),
        COMMON_REQUIRES | {"vulkan-loader", "libsecret"}, "RPM dependencies",
    )
    requires(
        names(capture("rpm", "-qp", "--recommends", artifact).splitlines()),
        COMMON_RECOMMENDS | {"tesseract-libs", "tesseract-langpack-eng"}, "RPM recommendations",
    )
    ensure(not capture("rpm", "-qp", "--scripts", artifact), "The RPM has unexpected install scriptlets.")
    with subprocess.Popen(["rpm2cpio", artifact], stdout=subprocess.PIPE) as payload:
        subprocess.run(["cpio", "-idm", "--quiet", "--no-absolute-filenames"], stdin=payload.stdout,
                       cwd=root, check=True)
        ensure(payload.wait() == 0, "Could not read the RPM payload.")


def unpack_deb(artifact, root):
    field = lambda key: capture("dpkg-deb", "--field", artifact, key)
    ensure(field("Package") == NAME and field("Homepage") == "https://amplefile.com",
           "The DEB identifies a different application.")
    ensure(field("Maintainer").startswith("Mat-Tom-Son "), "The DEB omits the maintainer.")
    requires(names(field("Depends").split(",")),
             COMMON_REQUIRES | {"libvulkan1", "libsecret-1-0"}, "DEB dependencies")
    requires(names(field("Recommends").split(",")),
             COMMON_RECOMMENDS | {"libtesseract5", "tesseract-ocr-eng"}, "DEB recommendations")
    subprocess.run(["dpkg-deb", "--raw-extract", artifact, root], check=True)
    ensure(set(os.listdir(root / "DEBIAN")) == {"control"}, "The DEB has unexpected maintainer scripts.")


def unpack_appimage(artifact, root):
    with artifact.open("rb") as file:
        header = file.read(11)
    ensure(header.startswith(b"\x7fELF") and header[8:11] == b"AI\x02",
           "Expected a type 2 AppImage.")
    subprocess.run([artifact, "--appimage-extract"], cwd=root, stdout=subprocess.DEVNULL, check=True)
    appdir = root / "squashfs-root"
    for link, target in {
        "AppRun": f"{PREFIX}/amplefile-desktop",
        f"{APP_ID}.desktop": str(DESKTOP),
        f"{APP_ID}.png": str(ICONS / f"256x256/apps/{APP_ID}.png"),
        ".DirIcon": f"{APP_ID}.png",
    }.items():
        ensure((appdir / link).is_symlink() and os.readlink(appdir / link) == target,
               f"The AppImage entry {link} does not point inside its own mount.")
    return appdir


def verify(artifact, bundle, work):
    manifest = (bundle / "manifest.json").read_bytes()
    files = json.loads(manifest)
    ensure(files["version"] == 1 and files["target"] == "linux-x86_64",
           "Expected a Linux x86_64 native bundle.")
    expected = files["files"]
    required = set(EXECUTABLES) | {
        "THIRD-PARTY-LICENSES.txt", "node-runtime/bin/node", "node-runtime/bin/npm",
        "node-runtime/LICENSE", "node-runtime/LICENSE-npm",
        "node-runtime/lib/node_modules/npm/bin/npm-cli.js",
    }
    ensure(required <= expected.keys(), "The bundle lacks binaries, the runtime, or licenses.")
    with tempfile.TemporaryDirectory(prefix="inspect-", dir=work) as scratch:
        root = Path(scratch)
        image = artifact.suffix.lower() == ".appimage"
        if artifact.suffix == ".rpm":
            unpack_rpm(artifact, root)
        elif artifact.suffix == ".deb":
            unpack_deb(artifact, root)
        elif image:
            root = unpack_appimage(artifact, root)
        else:
            raise SystemExit("Expected an RPM, DEB or AppImage.")
        prefix = root / PREFIX
        ensure((prefix / "manifest.json").read_bytes() == manifest,
               "The installed manifest differs from the input bundle.")
        installed = {str(path.relative_to(prefix)) for path in prefix.rglob("*") if not path.is_dir()}
        ensure(installed == expected.keys() | {"manifest.json"}, "The installed bundle file set differs.")
        for filename, checks in expected.items():
            path = prefix / filename
            ensure(path.is_file() and path.resolve() == path, f"Expected an ordinary file: {filename}")
            ensure(path.stat().st_size == checks["bytes"] and digest(path) == checks["sha256"],
                   f"Payload digest or size differs: {filename}")
        for name in EXECUTABLES:
            ensure((prefix / name).stat().st_mode & stat.S_IXUSR, f"{name} is not executable.")
        command_path = root / ALIAS
        if artifact.suffix == ".deb":
            script = f'#!/bin/sh\nexec /{PREFIX}/amplefile "$@"\n'.encode()
            ensure(not command_path.is_symlink() and command_path.read_bytes() == script
                   and os.access(command_path, os.X_OK), "The DEB preview command script differs.")
        else:
            alias = f"../../{PREFIX}/amplefile" if image else f"/{PREFIX}/amplefile"
            ensure(command_path.is_symlink() and os.readlink(command_path) == alias,
                   "The preview alias does not select its own CLI.")
        node_bin = prefix / "node-runtime/bin"
        for command in ("node", "npm"):
            ensure(os.access(node_bin / command, os.X_OK), f"The bundled {command} is not executable.")
        runtime_env = {"PATH": "", "HOME": str(work), "npm_config_userconfig": "/dev/null"}
        version = subprocess.check_output([node_bin / "node", "--version"], env=runtime_env, text=True)
        npm = subprocess.check_output([node_bin / "npm", "--version"], env=runtime_env, text=True)
        ensure(version.strip() == "v26.13.1" and npm.strip() == "11.20.0",
               "The bundled runtime differs from Linux 0.4.1.")
        ensure(not os.path.lexists(root / "usr/bin/amplefile"), "The package claims the release command.")
        desktop = root / DESKTOP
        subprocess.run(["desktop-file-validate", desktop], stdout=sys.stderr, check=True)
        entry = desktop.read_text().splitlines()
        command = "AppRun" if image else f"/{PREFIX}/amplefile-desktop"
        ensure(f"Exec={command} %U" in entry and f"Icon={APP_ID}" in entry,
               "The desktop entry does not point to the preview.")
        icons = [ICONS / f"{size}x{size}/apps/{APP_ID}.png" for size in SIZES]
        for size, relative in zip(SIZES, icons):
            icon = root / relative
            with icon.open("rb") as file:
                header = file.read(24)
            ensure(header[:8] == b"\x89PNG\r\n\x1a\n"
                   and int.from_bytes(header[16:20], "big") == size
                   and int.from_bytes(header[20:24], "big") == size, f"Incorrect hicolor icon: {size}px.")
        scalable = ICONS / f"scalable/apps/{APP_ID}.svg"
        license_path = Path("usr/share/licenses") / NAME / "LICENSE"
        ensure((root / scalable).is_file(), "Missing scalable icon.")
        ensure((root / license_path).is_file(), "Missing application license.")
        allowed = {ALIAS, DESKTOP, scalable, license_path, *icons}
        allowed.update(PREFIX / name for name in installed)
        if image:
            allowed.update(map(Path, ("AppRun", ".DirIcon", f"{APP_ID}.desktop", f"{APP_ID}.png")))
        if artifact.suffix == ".deb":
            allowed.add(Path("DEBIAN/control"))
        present = {path.relative_to(root) for path in root.rglob("*")
                   if path.is_symlink() or not path.is_dir()}
        ensure(allowed == present, "The package contains files outside the expected preview footprint.")

    return {"artifact": artifact.name, "artifactSha256": digest(artifact),
            "manifestSha256": hashlib.sha256(manifest).hexdigest(), "payloadFiles": sorted(expected),
            "previewCommand": str(ALIAS), "iconSizes": SIZES, "verified": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("artifact", nargs="+", type=Path)
    parser.add_argument("--scratch", required=True, type=Path, help="Directory for private extraction")
    args = parser.parse_args()
    args.scratch.mkdir(parents=True, exist_ok=True)
    reports = [verify(path.resolve(strict=True), args.bundle, args.scratch.resolve())
               for path in args.artifact]
    print(json.dumps(reports[0] if len(reports) == 1 else reports, indent=2))


if __name__ == "__main__":
    main()
