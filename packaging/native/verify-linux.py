#!/usr/bin/env python3
"""Read-only verification of released native Linux packages from a known bundle."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import struct
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
IDENTITY = json.loads((ROOT / "src/shared/product-identity.json").read_bytes())
DEVELOPMENT_PACKAGE = json.loads(Path(__file__).with_name("product-identity.json").read_bytes())["packageName"]
NAME = IDENTITY["packageName"]
PRODUCT = IDENTITY["productName"]
APP_ID = IDENTITY["productionAppId"]
CLI = IDENTITY["cliCommand"]
REPO_ID = IDENTITY["linuxPackageRepositoryId"]
PREFIX = Path("opt") / PRODUCT
DESKTOP = Path("usr/share/applications") / f"{NAME}.desktop"
LAUNCHER = Path("usr/bin") / NAME
ALIAS = Path("usr/bin") / CLI
PICKER_BUS = f"org.freedesktop.impl.portal.desktop.{CLI}"
PICKER_SERVICE = Path("usr/share/dbus-1/services") / f"{PICKER_BUS}.service"
PICKER_PORTAL = Path("usr/share/xdg-desktop-portal/portals") / f"{CLI}.portal"
REPO = Path("etc/yum.repos.d") / f"{REPO_ID}.repo"
KEY = Path("etc/pki/rpm-gpg") / f"RPM-GPG-KEY-{REPO_ID}"
ICONS = Path("usr/share/icons/hicolor")
SIZES = (16, 24, 32, 48, 64, 128, 256, 512)
DEB_SCRIPTS = ("preinst", "postinst", "postrm")
EXECUTABLES = (
    "amplefile-desktop", "amplefile-engine", "amplefile",
    "amplefile-wayland", "amplefile-document-reader", "amplefile-index-worker",
)
COMMON_REQUIRES = {"mesa-vulkan-drivers", "xdg-desktop-portal", "xdg-utils"}
COMMON_RECOMMENDS = {"gnome-keyring", "udisks2"}
READER_MODELS = ROOT / "resources/reader-models"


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


def verify_cli_restore_script(script, label):
    paths = (ALIAS, PREFIX / CLI, PREFIX / "bin" / CLI)
    ensure(all(f"'/{path}'" in script for path in paths),
           f"The {label} does not restore the released CLI path.")
    subprocess.run(["sh", "-n"], input=script, text=True, check=True)


def verify_reader_models(binary, notices):
    manifest = (READER_MODELS / "manifest.json").read_bytes()
    notice_text = notices.read_bytes()
    ensure(manifest in notice_text, "The reader notices omit the pinned model manifest.")
    for name in ("NOTICE.md", "OCRS-LICENSE.txt", "PaddleOCR-LICENSE.txt", "avif-parse-LICENSE.txt"):
        ensure((READER_MODELS / name).read_bytes() in notice_text, f"The reader notices omit {name}.")
    executable = binary.read_bytes()
    for model in json.loads(manifest)["models"]:
        # The pinned header locates the unmodified ONNX bytes in stripped
        # binaries. The size and full digest verify the model itself.
        header = bytes.fromhex(model["headerHex"])
        offset = executable.find(header)
        ensure(offset >= 0, f"The document reader is missing {model['name']}.")
        content = executable[offset:offset + model["bytes"]]
        ensure(hashlib.sha256(content).hexdigest() == model["sha256"],
               f"The embedded reader model differs: {model['name']}.")


def unpack_rpm(artifact, root, version, rpm_release):
    subprocess.run(["rpm", "-K", "--nosignature", artifact], stdout=subprocess.DEVNULL, check=True)
    name, homepage, packager = capture("rpm", "-qp", "--qf", "%{NAME}\n%{URL}\n%{PACKAGER}", artifact).splitlines()
    ensure(name == NAME and homepage == "https://amplefile.com" and packager == "Mat-Tom-Son",
           "The RPM identifies a different application.")
    ensure(DEVELOPMENT_PACKAGE in names(capture("rpm", "-qp", "--obsoletes", artifact).splitlines()),
           "The RPM must obsolete the old development package.")
    ensure(DEVELOPMENT_PACKAGE in names(capture("rpm", "-qp", "--conflicts", artifact).splitlines()),
           "The RPM must prevent reinstalling the old development package alongside it.")
    ensure(f"{NAME} = {version}-{rpm_release}" in capture("rpm", "-qp", "--provides", artifact).splitlines(),
           "The RPM must provide the released package at its version and release.")
    actual_version, release = capture("rpm", "-qp", "--qf", "%{VERSION} %{RELEASE}", artifact).split()
    ensure(actual_version == version and release == str(rpm_release)
           and artifact.name == f"{PRODUCT}-{version}-{rpm_release}-linux-x86_64.rpm",
           "The RPM version, release or artifact name differs from the bundle.")
    entries = capture("rpm", "-qp", "--qf", "[%{FILENAMES} %{FILEFLAGS:fflags}\n]", artifact)
    flags = {path: value for path, _, value in (line.partition(" ") for line in entries.splitlines())}
    ensure("c" in flags[f"/{REPO}"] and "n" in flags[f"/{REPO}"] and "c" not in flags[f"/{KEY}"],
           "The dnf repository must be config(noreplace) and its key must be replaceable.")
    license_terms = set(capture("rpm", "-qp", "--qf", "%{LICENSE}", artifact).split(" AND "))
    requires(license_terms, {"Artistic-2.0", "MIT", "Apache-2.0", "ISC", "Unicode-3.0", "CC-BY-SA-4.0", "MPL-2.0"},
             "RPM license terms")
    dependencies = names(capture("rpm", "-qp", "--requires", artifact).splitlines())
    recommendations = names(capture("rpm", "-qp", "--recommends", artifact).splitlines())
    ensure("poppler-utils" not in dependencies | recommendations, "The RPM still declares Poppler.")
    # OCR is pure Rust (rten and the bundled models); nothing loads system Tesseract.
    ensure(not any("tesseract" in name for name in dependencies | recommendations),
           "The RPM still declares Tesseract.")
    requires(dependencies, COMMON_REQUIRES | {"vulkan-loader", "libsecret"}, "RPM dependencies")
    requires(recommendations, COMMON_RECOMMENDS,
             "RPM recommendations")
    ensure("xdg-mime" not in capture("rpm", "-qp", "--scripts", artifact),
           "The RPM changes desktop defaults.")
    verify_cli_restore_script(capture("rpm", "-qp", "--qf", "%{POSTUN}", artifact), "RPM postun")
    with subprocess.Popen(["rpm2cpio", artifact], stdout=subprocess.PIPE) as payload:
        subprocess.run(["cpio", "-idm", "--quiet", "--no-absolute-filenames"], stdin=payload.stdout,
                       cwd=root, check=True)
        ensure(payload.wait() == 0, "Could not read the RPM payload.")


def unpack_deb(artifact, root, version):
    field = lambda key: capture("dpkg-deb", "--field", artifact, key)
    ensure(field("Package") == NAME and field("Homepage") == "https://amplefile.com",
           "The DEB identifies a different application.")
    ensure(field("Replaces") == DEVELOPMENT_PACKAGE and field("Conflicts") == DEVELOPMENT_PACKAGE,
           "The DEB must replace the old development package.")
    ensure(field("Version") == version and artifact.name == f"{PRODUCT}-{version}-linux-amd64.deb",
           "The DEB version or artifact name differs.")
    ensure(field("Maintainer").startswith("Mat-Tom-Son "), "The DEB omits the maintainer.")
    dependencies = field("Depends")
    recommendations = field("Recommends")
    ensure("poppler-utils" not in dependencies and "poppler-utils" not in recommendations,
           "The DEB still declares Poppler.")
    requires(names(dependencies.split(",")),
             COMMON_REQUIRES | {"libvulkan1", "libsecret-1-0", "libfontconfig1",
                                "gstreamer1.0-pipewire", "gstreamer1.0-plugins-base", "libc6"},
             "DEB dependencies")
    requires(names(recommendations.split(",")),
             COMMON_RECOMMENDS, "DEB recommendations")
    subprocess.run(["dpkg-deb", "--raw-extract", artifact, root], check=True)
    ensure(set(os.listdir(root / "DEBIAN")) == {"control", *DEB_SCRIPTS},
           "The DEB maintainer scripts differ.")
    for name in DEB_SCRIPTS:
        script = root / "DEBIAN" / name
        ensure(script.stat().st_mode & stat.S_IXUSR, f"The DEB {name} is not executable.")
        ensure("xdg-mime" not in script.read_text(), "The DEB changes desktop defaults.")
    postinst = (root / "DEBIAN/postinst").read_text()
    subprocess.run(["sh", "-n"], input=postinst, text=True, check=True)
    ensure(all(part in postinst for part in (
        "= configure", f"! -e '/{LAUNCHER}'", f"! -L '/{LAUNCHER}'",
        f"ln -sT '/{PREFIX}/{NAME}' '/{LAUNCHER}'",
    )), "The DEB must restore a missing desktop launcher after the old alternative is removed.")
    verify_cli_restore_script((root / "DEBIAN/postrm").read_text(), "DEB postrm")


def unpack_appimage(artifact, root):
    with artifact.open("rb") as file:
        header = file.read(11)
    ensure(header.startswith(b"\x7fELF") and header[8:11] == b"AI\x02",
           "Expected a type 2 AppImage.")
    subprocess.run([artifact, "--appimage-extract"], cwd=root, stdout=subprocess.DEVNULL, check=True)
    appdir = root / "squashfs-root"
    for link, target in {
        "AppRun": f"{PREFIX}/amplefile-desktop",
        f"{NAME}.desktop": str(DESKTOP),
        f"{NAME}.png": str(ICONS / f"256x256/apps/{NAME}.png"),
        ".DirIcon": f"{NAME}.png",
    }.items():
        ensure((appdir / link).is_symlink() and os.readlink(appdir / link) == target,
               f"The AppImage entry {link} does not point inside its own mount.")
    return appdir


def verify(artifact, bundle, work):
    manifest = (bundle / "manifest.json").read_bytes()
    files = json.loads(manifest)
    ensure(files["version"] == 1 and files["target"] == "linux-x86_64",
           "Expected a Linux x86_64 native bundle.")
    version = files["productVersion"]
    rpm_release = files.get("rpmRelease")
    ensure(type(rpm_release) is int and 1 <= rpm_release <= 999999,
           "The bundle must record its RPM release number.")
    expected = files["files"]
    embedding = json.loads((ROOT / "src/shared/index-embedding-model.json").read_bytes())
    model = f"index-model/{embedding['file']}"
    required = set(EXECUTABLES) | {
        "THIRD-PARTY-LICENSES.txt", "DOCUMENT-READER-NOTICES.txt", "node-runtime/bin/node", "node-runtime/bin/npm",
        "node-runtime/LICENSE", "node-runtime/LICENSE-npm",
        "node-runtime/lib/node_modules/npm/bin/npm-cli.js",
        "installed-update.json", "resources/app.asar", "wayland-helper.json",
        model, "index-model/NOTICE.md", "index-model/LICENSE",
    }
    ensure(required <= expected.keys(), "The bundle lacks binaries, the runtime, or licenses.")
    ensure(expected[model] == {key: embedding[key] for key in ("bytes", "sha256")},
           "The embedding model differs from the pinned release model.")
    with tempfile.TemporaryDirectory(prefix="inspect-", dir=work) as scratch:
        root = Path(scratch)
        image = artifact.suffix.lower() == ".appimage"
        if artifact.suffix == ".rpm":
            unpack_rpm(artifact, root, version, rpm_release)
        elif artifact.suffix == ".deb":
            unpack_deb(artifact, root, version)
        elif image:
            ensure(artifact.name == f"{PRODUCT}-{version}-linux-x86_64.AppImage", "The AppImage name differs.")
            root = unpack_appimage(artifact, root)
        else:
            raise SystemExit("Expected an RPM, DEB or AppImage.")
        install = root / PREFIX
        rpm = artifact.suffix == ".rpm"
        prefix = install / f"releases/{version}-{rpm_release}" if rpm else install
        handoff_files = {"resources/app.asar", "installed-update.json"} if rpm else set()
        release_links = {"amplefile-desktop", "amplefile-engine", CLI} if rpm else set()
        ensure((prefix / "manifest.json").read_bytes() == manifest,
               "The installed manifest differs from the input bundle.")
        installed = {str(path.relative_to(prefix)) for path in prefix.rglob("*") if not path.is_dir()}
        ensure(installed == (expected.keys() - handoff_files) | {"manifest.json"} | (set() if rpm else {f"bin/{CLI}"}),
               "The installed bundle file set differs.")
        for filename, checks in expected.items():
            path = (install if filename in handoff_files else prefix) / filename
            ensure(path.is_file() and path.resolve() == path, f"Expected an ordinary file: {filename}")
            ensure(path.stat().st_size == checks["bytes"] and digest(path) == checks["sha256"],
                   f"Payload digest or size differs: {filename}")
        for name in EXECUTABLES:
            ensure((prefix / name).stat().st_mode & stat.S_IXUSR, f"{name} is not executable.")
        verify_reader_models(prefix / "amplefile-document-reader", prefix / "DOCUMENT-READER-NOTICES.txt")
        ensure(os.readlink(install / "bin" / CLI) == f"../{CLI}", "The old CLI target does not resolve.")
        for name in release_links:
            ensure(os.readlink(install / name) == str(prefix.relative_to(install) / name),
                   f"The stable entry point {name} must launch its own RPM release.")
        for path, target in [(ALIAS, CLI), (LAUNCHER, NAME)]:
            alias = f"../../{PREFIX}/{target}" if image else f"/{PREFIX}/{target}"
            ensure((root / path).is_symlink() and os.readlink(root / path) == alias,
                   f"The launcher {path} does not select its own executable.")
        asar = (install / "resources/app.asar").read_bytes()
        prefix_size, pickle_size, _, json_size = struct.unpack_from("<IIII", asar)
        members = json.loads(asar[16:16 + json_size])["files"]
        ensure(prefix_size == 4 and set(members) == {"package.json"},
               "The Electron handoff must be a metadata-only ASAR.")
        start = 8 + pickle_size + int(members["package.json"]["offset"])
        length = members["package.json"]["size"]
        ensure(json.loads(asar[start:start + length])["version"] == version,
               "The Electron watcher would see a different release version.")
        installed_update = json.loads((install / "installed-update.json").read_bytes())
        ensure(installed_update["appId"] == APP_ID and installed_update["packageName"] == NAME
               and installed_update["applicationVersion"] == version, "Wrong installed-update identity.")
        node_bin = prefix / "node-runtime/bin"
        for command in ("node", "npm"):
            ensure(os.access(node_bin / command, os.X_OK), f"The bundled {command} is not executable.")
        runtime_env = {"PATH": "", "HOME": str(work), "npm_config_userconfig": "/dev/null"}
        version = subprocess.check_output([node_bin / "node", "--version"], env=runtime_env, text=True)
        npm = subprocess.check_output([node_bin / "npm", "--version"], env=runtime_env, text=True)
        ensure(version.strip() == "v26.13.1" and npm.strip() == "11.20.0",
               "The bundled runtime differs from Linux 0.4.1.")
        desktop = root / DESKTOP
        subprocess.run(["desktop-file-validate", desktop], stdout=sys.stderr, check=True)
        entry = desktop.read_text().splitlines()
        command = "AppRun" if image else f"/{PREFIX}/{NAME}"
        ensure({f"Exec={command} %U", f"Name={PRODUCT}", f"Icon={NAME}", f"StartupWMClass={NAME}",
                "MimeType=inode/directory;", "Categories=Utility;FileTools;FileManager;"} <= set(entry),
               "The desktop entry does not preserve the released identity.")
        icons = [ICONS / f"{size}x{size}/apps/{NAME}.png" for size in SIZES]
        for size, relative in zip(SIZES, icons):
            icon = root / relative
            with icon.open("rb") as file:
                header = file.read(24)
            ensure(header[:8] == b"\x89PNG\r\n\x1a\n"
                   and int.from_bytes(header[16:20], "big") == size
                   and int.from_bytes(header[20:24], "big") == size, f"Incorrect hicolor icon: {size}px.")
        scalable = ICONS / f"scalable/apps/{NAME}.svg"
        license_path = Path("usr/share/licenses") / NAME / "LICENSE"
        ensure((root / scalable).is_file(), "Missing scalable icon.")
        ensure((root / license_path).is_file(), "Missing application license.")
        allowed = {ALIAS, LAUNCHER, DESKTOP, scalable, license_path, *icons}
        allowed.update(prefix.relative_to(root) / name for name in installed)
        if rpm:
            allowed.update(PREFIX / name for name in handoff_files | release_links | {f"bin/{CLI}"})
        if image:
            allowed.update(map(Path, ("AppRun", ".DirIcon", f"{NAME}.desktop", f"{NAME}.png")))
        if not image:
            allowed.update([PICKER_SERVICE, PICKER_PORTAL])
            ensure(f"Exec=/{PREFIX}/{NAME} --file-picker-portal" in (root / PICKER_SERVICE).read_text(),
                   "The picker service does not launch the Rust backend.")
        if artifact.suffix == ".rpm":
            allowed.update([REPO, KEY])
            repo = (root / REPO).read_text().splitlines()
            ensure({f"[{REPO_ID}]", f"baseurl={IDENTITY['linuxPackageRepositoryUrl']}", "gpgcheck=1",
                    "repo_gpgcheck=1", f"gpgkey=file:///{KEY}"} <= set(repo), "The released dnf feed differs.")
            ensure((root / KEY).read_bytes() == Path(__file__).with_name("RPM-GPG-KEY-amplefile").read_bytes(),
                   "The dnf key differs from the committed public key.")
        if artifact.suffix == ".deb":
            allowed.update(Path("DEBIAN") / file for file in ("control", *DEB_SCRIPTS))
        present = {path.relative_to(root) for path in root.rglob("*")
                   if path.is_symlink() or not path.is_dir()}
        ensure(allowed == present, "The package contains files outside the expected Linux footprint.")

    return {"artifact": artifact.name, "artifactSha256": digest(artifact),
            "manifestSha256": hashlib.sha256(manifest).hexdigest(), "payloadFiles": sorted(expected),
            "cliCommand": str(ALIAS), "iconSizes": SIZES, "verified": True}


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
