"""Observe package replacement in a private install prefix without accepting Restart."""
import argparse
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[3]
VISUAL = REPO / "benchmarks/native/visual"
sys.path.insert(0, str(VISUAL))
from fixture import prepare, write_json
from run import SCREEN, environment, export_reference, start_services

INSTALL = Path("/opt/AmpleFile")
REPLACEMENT = "0.4.2"
STATE = "update-restart"


def run_window(profile, source, output, kind, theme, text_size):
    from atspi import wait
    from journey import Journey

    if not (INSTALL / ".visual-update-fixture").is_file():
        raise RuntimeError("The private install prefix is missing")
    output.mkdir(parents=True, exist_ok=True)
    with (output / "window.log").open("w") as log:
        start_services(log)
        executable = INSTALL / "amplefile-desktop"
        options = ["--disable-gpu", "--force-renderer-accessibility", "--remote-debugging-port=0"]
        args = [executable, *(options if kind == "release" else []), profile / "home"]
        app = subprocess.Popen(args, stdout=log, stderr=log)
        journey = Journey(app.pid, kind, profile, output, {STATE}, text_size)
        try:
            wait("the package's accessibility tree", journey.rows, seconds=25)
            if kind == "release":
                subprocess.run(
                    [os.environ["VISUAL_NODE"], "--experimental-transform-types",
                     VISUAL / "renderer.mjs", source, profile, theme, text_size, "seed"],
                    check=True, timeout=60,
                )
                time.sleep(1.2)
            journey.maximize()
            if kind == "rust":
                journey.click("Skip", "button")
            journey.click("Settings", "button|list item", (0, 228))
            journey.click("About", "page tab")

            if kind == "release":
                archive = INSTALL / "resources/app.asar"
                updated = archive.with_suffix(".new")
                shutil.copyfile(archive, updated)
                updated.replace(archive)
            else:
                for name in ("amplefile-engine", "amplefile-desktop", "amplefile"):
                    target = INSTALL / name
                    pending = target.with_suffix(".new")
                    pending.symlink_to(Path("releases") / f"{REPLACEMENT}-2" / name)
                    pending.replace(target)
                manifest = INSTALL / "installed-update.json"
                pending = manifest.with_suffix(".new")
                shutil.copyfile(manifest, pending)
                pending.replace(manifest)

            journey.find("Restart to Update", "button", seconds=145)
            journey.click("Restart to Update", "button")
            journey.capture(STATE, r"Restart AmpleFile to Update\?", "Cancel", "Restart")
            journey.key("Escape")
        finally:
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(timeout=6)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait()


def populate_install(package, binaries):
    starting = package / "releases" / f"{REPLACEMENT}-1"
    next_version = starting.with_name(f"{REPLACEMENT}-2")
    for destination in (starting, next_version):
        destination.mkdir(parents=True, exist_ok=True)
        for name in ("amplefile-desktop", "amplefile-engine", "amplefile"):
            # Distinct inodes let the normal watcher detect the replacement.
            shutil.copy2(binaries / name, destination / name)
    for path in starting.iterdir():
        (package / path.name).symlink_to(path.relative_to(package))
    write_json(package / "installed-update.json", {
        "version": 1, "packageName": "amplefile-desktop", "appId": "com.amplefile.desktop",
        "applicationVersion": REPLACEMENT,
        "files": {path.name: {"bytes": path.stat().st_size} for path in next_version.iterdir()},
    })


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path, help="Extracted 0.4.1 opt/AmpleFile directory")
    parser.add_argument("binaries", type=Path, help="Rust Linux 0.4.2-1 candidate binaries")
    parser.add_argument("output", type=Path, help="Disposable output directory under target")
    parser.add_argument("--theme", choices=("dark", "light"), action="append")
    parser.add_argument("--text-size", choices=("standard", "large"), default="standard")
    parser.add_argument("--build", choices=("release", "rust"), action="append")
    args = parser.parse_args()
    args.output = args.output.resolve()
    if not args.output.is_relative_to(REPO / "target"):
        parser.error("Use an output directory under this checkout's target")
    args.output.mkdir(parents=True, exist_ok=False)
    source = args.output / "release-source"
    export_reference(source)
    dnf = args.output / "amplefile.repo"
    dnf.write_text("[amplefile]\nenabled=1\n")
    settings = {key: os.environ[key] for key in ("VISUAL_NODE", "VISUAL_OPENBOX", "VISUAL_XDOTOOL")}
    themes = args.theme or ("dark", "light")
    builds = args.build or ("release", "rust")
    # Keep the Engine's Unix socket paths independent of the evidence directory name.
    with tempfile.TemporaryDirectory(prefix="up.", dir=REPO / "target") as scratch:
        for theme in themes:
            for kind in builds:
                fixture = Path(scratch) / theme / kind
                profile = fixture / "p"
                prepare(profile, theme, seeded=False, text_size=args.text_size)
                package = fixture / "installed"
                if kind == "release":
                    shutil.copytree(args.reference, package, symlinks=True)
                else:
                    populate_install(package, args.binaries)
                    write_json(profile / "state/native-window/tour-done.json", False)
                (package / ".visual-update-fixture").touch()
                raw = args.output / "raw" / theme / kind
                with tempfile.TemporaryDirectory(prefix="afupd.", dir="/tmp") as tmp:
                    env = environment(profile, tmp, settings)
                    result = subprocess.run([
                        "/usr/bin/python3", REPO / "benchmarks/native/journey-process.py",
                        "bwrap", "--die-with-parent", "--ro-bind", "/", "/", "--dev-bind", "/dev", "/dev",
                        "--proc", "/proc", "--bind", args.output, args.output, "--bind", "/tmp", "/tmp",
                        "--bind", scratch, scratch,
                        "--tmpfs", "/opt", "--bind", package, INSTALL,
                        "--tmpfs", "/etc/yum.repos.d", "--ro-bind", dnf, "/etc/yum.repos.d/amplefile.repo",
                        "--", "dbus-run-session", f"--config-file={VISUAL / 'session-bus.conf'}",
                        "--", "xvfb-run", "-a", "-n", str(1000 + secrets.randbelow(30000)),
                        "-s", SCREEN, "/usr/bin/python3",
                        __file__, "--inner", profile, source, raw, kind, theme, args.text_size,
                    ], env=env, cwd=profile, check=False)
                    if result.returncode:
                        print(f"{theme}/{kind} exited {result.returncode}", file=sys.stderr)
    return int(any(not (args.output / "raw" / theme / kind / f"{STATE}.png").is_file()
                   for theme in themes for kind in builds))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--inner"]:
        profile, source, output, kind, theme, text_size = sys.argv[2:]
        run_window(Path(profile), Path(source), Path(output), kind, theme, text_size)
    else:
        sys.exit(main())
