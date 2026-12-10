"""Drive isolated 0.4.1 and Rust windows and collect paired visual evidence."""
import argparse
import json
import os
from pathlib import Path
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time

from fixture import HERE, STANDARD, prepare, seed_file_manager, seed_release, write_json

ROOT = HERE.parents[2]
TARGET = ROOT / "target" / "visual"
SCREEN = "-noreset -screen 0 1440x900x24 -dpi 96"
COLD_STATES = {"first-launch", "connect-ai"}


def environment(profile, tmp, settings):
    env = {key: str(value) for key, value in settings.items()}
    env.update(HOME=str(profile / "home"), XDG_CONFIG_HOME=str(profile / "config"),
               XDG_DATA_HOME=str(profile / "data"), XDG_CACHE_HOME=str(profile / "cache"),
               XDG_RUNTIME_DIR=str(profile / "runtime"), TMPDIR=str(tmp),
               AMPLEFILE_DESKTOP_STATE_DIR=str(profile / "state"),
               AMPLEFILE_STATE_DIR=str(profile / "state"), AMPLEFILE_CLI_STATE_DIR=str(profile / "state"),
               AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1", XDG_SESSION_TYPE="x11",
               GSETTINGS_BACKEND="memory", GVFS_DISABLE_FUSE="1", GIO_USE_VFS="local",
               NO_AT_BRIDGE="0", ACCESSIBILITY_ENABLED="1", LC_ALL="C.UTF-8", TZ="UTC",
               PYTHONDONTWRITEBYTECODE="1",
               PATH=f"{profile / 'bin'}:/usr/bin:/bin",
               GPUI_X11_SCALE_FACTOR="1", LIBGL_ALWAYS_SOFTWARE="1", NO_PROXY="127.0.0.1,localhost")
    software_vulkan = Path("/usr/share/vulkan/icd.d/lvp_icd.x86_64.json")
    if software_vulkan.is_file():
        env.update(VK_DRIVER_FILES=str(software_vulkan), LP_NUM_THREADS="2")
    return env


def export_reference(destination):
    destination.mkdir()
    with tempfile.TemporaryFile() as archive:
        subprocess.run(["git", "archive", "linux-0.4.1", "src", "desktop/src", "package.json"],
                       cwd=ROOT, stdout=archive, check=True)
        archive.seek(0)
        subprocess.run(["tar", "-xf", "-", "-C", destination], stdin=archive, check=True)


def start_services(log):
    from atspi import wait

    subprocess.run(["dbus-update-activation-environment", "DISPLAY", "XAUTHORITY"], check=True)
    subprocess.Popen([os.environ["VISUAL_OPENBOX"], "--sm-disable", "--config-file",
                      HERE / "openbox.xml"], stdout=log, stderr=log)
    def window_manager_ready():
        check = subprocess.run(["xprop", "-root", "_NET_SUPPORTING_WM_CHECK"],
                               capture_output=True, text=True, timeout=2)
        return check.returncode == 0 and "window id" in check.stdout

    wait("Openbox", window_manager_ready)
    bus = subprocess.Popen(["dbus-daemon", "--session", "--address=unix:tmpdir=/tmp",
                            "--nofork", "--print-address=1"], stdout=subprocess.PIPE, text=True)
    with bus.stdout:
        os.environ["AT_SPI_BUS_ADDRESS"] = bus.stdout.readline().strip()
    if not os.environ["AT_SPI_BUS_ADDRESS"]:
        raise RuntimeError("The private AT-SPI bus did not provide an address")
    subprocess.Popen(["/usr/libexec/at-spi-bus-launcher", "--launch-immediately", "--a11y=1",
                      "--screen-reader=1"], env=dict(os.environ, ATSPI_DBUS_IMPLEMENTATION="dbus-daemon"),
                     stdout=log, stderr=log)
    subprocess.run(["gdbus", "wait", "--session", "--timeout", "5", "org.a11y.Bus"], check=True)
    subprocess.Popen(["/usr/libexec/at-spi2-registryd"], stdout=log, stderr=log)
    subprocess.run(["gdbus", "wait", "--address", os.environ["AT_SPI_BUS_ADDRESS"], "--timeout",
                    "5", "org.a11y.atspi.Registry"], check=True)


def inner(theme, build, phase, profile, source, output, only, text_size):
    from atspi import on_screen, wait
    from journey import Journey

    output.mkdir(parents=True, exist_ok=True)
    with (output / f"{phase}-session.log").open("w") as log:
        start_services(log)
        executable = Path(os.environ[f"VISUAL_{build.upper()}"])
        args = [executable]
        if build == "release":
            args.extend(["--disable-gpu", "--force-renderer-accessibility", "--force-device-scale-factor=1",
                         "--remote-debugging-port=0"])
            (profile / "state/DevToolsActivePort").unlink(missing_ok=True)
        args.append(profile / ("home" if phase in ("cold", "child-chat") else STANDARD))
        with (output / f"{phase}-app.log").open("w") as app_log:
            app = subprocess.Popen(args, stdout=app_log, stderr=app_log)
            journey = Journey(app.pid, build, profile, output, only, text_size)
            try:
                startup_timeout = 35
                wait("the AmpleFile accessibility application", journey.rows, seconds=startup_timeout)
                if build == "release" and phase in ("cold", "prepare", "child-chat"):
                    subprocess.run([os.environ["VISUAL_NODE"], "--experimental-transform-types",
                                    HERE / "renderer.mjs", source, profile, theme,
                                    "seed" if phase == "prepare" else phase, text_size], check=True,
                                    timeout=60 if only == {"sidebar"} else 45)
                    time.sleep(1.2)
                journey.maximize()
                wait("a populated AmpleFile window", lambda: sum(
                    row.showing and on_screen(row.box) for row in journey.rows()) >= 3,
                    seconds=max(18, startup_timeout))
                if phase == "cold":
                    journey.run_cold()
                elif phase == "states":
                    journey.run()
                elif phase == "child-chat":
                    journey.released_child(theme)
            except RuntimeError as error:
                journey.failure("first-launch" if phase == "cold" else phase, error)
                raise
            finally:
                # Leave time for Chromium's localStorage to flush before copying it.
                if app.poll() is None:
                    subprocess.run([os.environ["VISUAL_XDOTOOL"], "key", "ctrl+q"], check=False,
                                   stdout=log, stderr=log, timeout=3)
                    try:
                        app.wait(timeout=4)
                    except subprocess.TimeoutExpired:
                        app.terminate()
                        try:
                            app.wait(timeout=3)
                        except subprocess.TimeoutExpired:
                            app.kill()
                            app.wait()


def session(profile, source, theme, build, phase, output, settings, only, text_size):
    with tempfile.TemporaryDirectory(prefix="afvis.", dir="/tmp") as tmp:
        env = environment(profile, tmp, settings)
        if only == {"sidebar"} and build == "rust":
            env.update(AMPLEFILE_VISUAL_SIDEBAR="1", LP_NUM_THREADS="2")
        display = str(5000 + secrets.randbelow(25000))
        command = ["/usr/bin/python3", HERE.parent / "journey-process.py", "dbus-run-session",
                   f"--config-file={HERE / 'session-bus.conf'}", "--", "xvfb-run", "-a", "-n", display, "-s", SCREEN,
                   "/usr/bin/python3", __file__, "--inner", theme, build, phase, profile, source, output,
                   ",".join(only), text_size]
        output.mkdir(parents=True, exist_ok=True)
        with (output / f"{phase}-driver.log").open("w") as log:
            child = subprocess.Popen(command, env=env, cwd=profile, stdout=log, stderr=log)
            try:
                status = child.wait()
            finally:
                if child.poll() is None:
                    child.terminate()
                    child.wait(timeout=12)
        if status:
            print(f"{theme}/{build}/{phase} exited {status}. See {output / (phase + '-driver.log')}",
                  file=sys.stderr)
        return status


def compare_run(work, themes, only, args, settings, failed):
    from compare import compile_report

    result = compile_report(work, themes, only, args.tolerances, args.publish, settings, failed, args.evidence_dir)
    if only != {"sidebar"} or failed:
        return result

    from check_sidebar import check, report

    scale = 1.2 if args.text_size == "large" else 1
    violations = sum(report(theme, check(work / "raw" / theme, scale)[0]) for theme in themes)
    return int(bool(violations))


def capture_states(profile, snapshot, source, theme, build, output, settings, only, states, text_size):
    wanted = (only or set(states)) - COLD_STATES
    pending = only - COLD_STATES
    for attempt in range(3):
        shutil.rmtree(profile)
        shutil.copytree(snapshot, profile, symlinks=True)
        (profile / "runtime").mkdir(mode=0o700)
        status = session(profile, source, theme, build, "states", output, settings, pending, text_size)
        pending = {state for state in wanted if not all(
            (output / f"{state}.{extension}").is_file() for extension in ("json", "png")
        )}
        if not pending or attempt == 2:
            return status
        print(f"Retrying {theme}/{build}: {', '.join(sorted(pending))}", file=sys.stderr)
        for log in output.glob("states-*.log"):
            log.rename(output / f"attempt-{attempt + 1}-{log.name}")


def prepare_seed(profile, source, theme, output, settings, only, text_size):
    for attempt in range(3):
        prepare(profile, theme, seeded=True, text_size=text_size,
                ranked_search=not only or bool(only & {"best-matches", "settings-search"}))
        if not only or "settings-file-manager" in only:
            seed_file_manager(profile)
        try:
            seed_release(profile, source, settings["VISUAL_NODE"],
                         environment(profile, "/tmp", settings), only)
        except subprocess.TimeoutExpired:
            if attempt == 2:
                raise
        else:
            status = session(profile, source, theme, "release", "prepare", output, settings, only, text_size)
            if not status or attempt == 2:
                return status
            for log in output.glob("prepare-*.log"):
                log.rename(output / f"attempt-{attempt + 1}-{log.name}")
        print(f"Retrying {theme}/release/prepare in a fresh profile", file=sys.stderr)
        shutil.rmtree(profile)


def main():
    if sys.argv[1:2] == ["--inner"]:
        theme, build, phase, profile, source, output, only, text_size = sys.argv[2:]
        return inner(theme, build, phase, Path(profile), Path(source), Path(output),
                     set(filter(None, only.split(","))), text_size)

    from compare import provenance
    from journey import STATES

    parser = argparse.ArgumentParser(description=__doc__)
    size = parser.add_mutually_exclusive_group()
    size.add_argument("--text-scale", choices=("1.0", "1.2"))
    size.add_argument("--text-size", choices=("standard", "large"))
    parser.add_argument("--theme", choices=("dark", "light"), action="append")
    parser.add_argument("--state", choices=STATES, action="append")
    parser.add_argument("--measure-chat", action="store_true",
                        help="Save computed styles from the released Chat renderer")
    parser.add_argument("--tolerances", type=Path, default=HERE / "tolerances.json")
    parser.add_argument("--replay", type=Path, help="Regenerate comparisons from an existing target/visual run")
    publishing = parser.add_mutually_exclusive_group()
    publishing.add_argument("--publish", action="store_true", help="Write the full Standard comparison to the source tree")
    publishing.add_argument("--evidence-dir", type=Path, help="Write masked compressed evidence for the selected states")
    args = parser.parse_args()
    args.text_size = args.text_size or ("large" if args.text_scale == "1.2" else "standard")
    if args.publish and (args.theme or args.state or args.text_size != "standard"):
        parser.error("--publish requires the full matrix at Standard Text Size")
    text_size = args.text_size
    themes, only = args.theme or ["dark", "light"], set(args.state or [])
    settings = {f"VISUAL_{key}": Path(os.environ[f"VISUAL_{key}"]).resolve()
                for key in ("RELEASE", "RUST", "NODE", "XDOTOOL", "OPENBOX")}
    for key, value in settings.items():
        if not os.access(value, os.X_OK):
            parser.error(f"Set {key} to an executable. {value} is unavailable.")
    settings["VISUAL_TEXT_SIZE"] = args.text_size
    if args.measure_chat:
        settings["VISUAL_MEASURE_CHAT"] = "1"
    if args.replay:
        work = args.replay.resolve()
        if not work.is_relative_to(TARGET) or not (work / "raw").is_dir():
            parser.error("--replay requires a capture directory under target/visual")
        return compare_run(work, themes, only, args, settings, False)
    TARGET.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="run-", dir=TARGET))
    print(f"Visual evidence: {work} (Text Size {args.text_size})", flush=True)
    provenance(work, settings)
    write_json(work / "text-scale.json", {"text_scale": 1.2 if text_size == "large" else 1.0})
    source, profile = work / "release-source", work / "profile"
    export_reference(source)
    failures = []
    signal.signal(signal.SIGTERM, lambda sig, frame: sys.exit(128 + sig))
    try:
        for theme in themes:
            capture_root = work / "raw" / theme
            if not only or only & COLD_STATES:
                for build in ("release", "rust"):
                    prepare(profile, theme, seeded=False, text_size=text_size)
                    failures.append(session(profile, source, theme, build, "cold",
                                            capture_root / build, settings, only, text_size))
                    shutil.rmtree(profile)
            if only and only <= COLD_STATES:
                continue
            failures.append(prepare_seed(profile, source, theme, capture_root / "release",
                                         settings, only, text_size))
            snapshot = work / "seed"
            shutil.copytree(profile, snapshot, symlinks=True, ignore=shutil.ignore_patterns(
                "Singleton*", "DevToolsActivePort", "runtime", "Cache", "GPUCache", "Dawn*",
                "Cookies*", "lock", "*.sock", "active.json", "act-token.json"))
            for build in ("release", "rust"):
                failures.append(capture_states(profile, snapshot, source, theme, build,
                                                capture_root / build, settings, only, STATES, text_size))
            shutil.rmtree(profile)
            shutil.rmtree(snapshot)
    finally:
        shutil.rmtree(profile, ignore_errors=True)
        shutil.rmtree(work / "seed", ignore_errors=True)
        shutil.rmtree(source, ignore_errors=True)

    # The two capture trees are immutable inputs from this point on.
    return compare_run(work, themes, only, args, settings, any(failures))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--inner"]:
        sys.exit(main())
    try:
        sys.exit(main())
    except (KeyError, OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"Visual harness: {error}", file=sys.stderr)
        sys.exit(2)
