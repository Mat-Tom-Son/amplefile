#!/usr/bin/python3
"""Compare frozen Rust release builds in paired, private X11 sessions."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[4]
NATIVE = ROOT / "benchmarks/native"
WHEEL = NATIVE / "window/selection-rectangle.py"
LOCAL_TOOLS = ROOT / "target/motion-tools"
LAVAPIPE = "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json"


def seed_profile(scratch):
    for key, name in (
        ("HOME", "home"), ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"),
        ("XDG_RUNTIME_DIR", "runtime"), ("XDG_STATE_HOME", "xdg-state"),
        ("AMPLEFILE_DESKTOP_STATE_DIR", "state"), ("AMPLEFILE_STATE_DIR", "state"),
    ):
        path = scratch / name
        path.mkdir(mode=0o700, exist_ok=True)
        os.environ[key] = str(path)
    os.environ.update(AMPLEFILE_DISABLE_LOGIN_SHELL_ENV="1", GSETTINGS_BACKEND="memory",
                      XDG_SESSION_TYPE="x11", XDG_CURRENT_DESKTOP="KDE", NO_AT_BRIDGE="0")


def worker(executable, seconds):
    wheel = runpy.run_path(str(WHEEL))
    at = wheel["at"]
    with tempfile.TemporaryDirectory(prefix="motion-worker-", dir=os.environ["TMPDIR"]) as tmp:
        scratch = Path(tmp)
        seed_profile(scratch)
        folder = scratch / "home" / "Motion Worker"
        state = scratch / "state"
        at.seed(folder, state)
        # Pause indexing in this fixture so the sample measures a waiting turn.
        (state / "smart-search.json").write_text(json.dumps({
            "version": 2, "folders": {"space-0000000000000001": {"mode": "paused"}},
        }))
        programs = scratch / "bin"
        programs.mkdir()
        (programs / "pi").symlink_to(NATIVE / "product-parity/worker-chat/pi-fixture.py")
        os.environ.update(PATH=f"{programs}:{os.environ['PATH']}",
                          PI_CODING_AGENT_DIR=str(scratch / "pi"))
        engine = state / "engine"
        engine.mkdir()
        (engine / "harness-choices.json").write_text(json.dumps({
            "version": 1, "default": {"id": "pi", "model": "fixture/chat-fixture"},
            "scopes": {}, "chats": {}, "reasoning": {},
        }))
        with wheel["private_system_bus"](), at.private_accessibility(at.portal_frontend()), \
                (scratch / "desktop.log").open("w") as log, \
                at.process(executable, folder, stderr=log) as desktop:
            try:
                at.focus_window("AmpleFile", (1280, 800))
                at.activate(at.named("Planning — Motion Worker", "button"))
                prompt = "Hold motion fixture waiting"
                composer = at.named("Message Worker", "entry")
                assert composer.queryEditableText().setTextContents(prompt)
                send = at.eventually("enabled Send Message", lambda: next(
                    (node for node in at.tree() if node.name == "Send Message"
                     and node.getRoleName() == "button"
                     and at.has_state(node, at.at.STATE_SENSITIVE)), None))
                at.activate(send)
                peer = scratch / "home" / "peer"
                calls = peer / "calls.jsonl"
                at.eventually("fixture got the actual Worker prompt",
                              lambda: calls.is_file() and prompt in calls.read_text())
                at.named("Working…", "label")
                # End GPUI's post-input presentation burst before measuring
                # a Worker that is holding steady between provider events.
                time.sleep(1.25)
                report = wheel["sample_idle"](desktop.pid, seconds)
                at.named("Working…", "label")
                (peer / "settle").touch()
                at.named("The first reply is finished.", "paragraph")
                return dict(report, workerActive=True, privateSystemBus=True,
                            load=os.getloadavg()[0])
            except at.InitialTreeUnavailable as error:
                print(error, file=sys.stderr)
                sys.exit(75)
            except Exception:
                print((scratch / "desktop.log").read_text(), file=sys.stderr)
                raise
            finally:
                subprocess.run([executable, "--quit"], timeout=8, check=False)


def dialog(executable, seconds):
    wheel = runpy.run_path(str(WHEEL))
    at = wheel["at"]
    with tempfile.TemporaryDirectory(prefix="motion-dialog-", dir=os.environ["TMPDIR"]) as tmp:
        scratch = Path(tmp)
        seed_profile(scratch)
        folder = scratch / "home" / "Motion Dialog"
        at.seed(folder, scratch / "state")
        with wheel["private_system_bus"](), at.private_accessibility(at.portal_frontend()), \
                (scratch / "desktop.log").open("w") as log, \
                at.process(executable, folder, stderr=log) as desktop:
            try:
                at.focus_window("AmpleFile", (1280, 800))
                at.activate(at.named("Go to Folder", "button", at.named(folder.name, "frame")))
                modal = at.named("Go to Folder", "dialog")
                entry = at.named("Folder or file path", "combo box", modal)
                assert entry.queryComponent().grabFocus()
                at.eventually("path field is focused", lambda: at.focused(entry))
                at.wait_for_caret("Go to Folder", entry, at.named(folder.name, "frame"))
                reading = wheel["sample_idle"](desktop.pid, seconds)
                assert at.focused(entry)
                at.wait_for_caret("Go to Folder", entry, at.named(folder.name, "frame"))
                return dict(reading, caretBlinking=True, privateSystemBus=True,
                            load=os.getloadavg()[0])
            except at.InitialTreeUnavailable as error:
                print(error, file=sys.stderr)
                sys.exit(75)
            except Exception:
                print((scratch / "desktop.log").read_text(), file=sys.stderr)
                raise
            finally:
                subprocess.run([executable, "--quit"], timeout=8, check=False)


def trial(binary, mode, output, seconds):
    if mode in ("worker", "dialog"):
        driver = [sys.executable, __file__, f"--{mode}", str(binary), "--seconds", str(seconds)]
    else:
        driver = [sys.executable, str(WHEEL), str(binary), mode, "--wheel-only"]
        if mode == "list" and seconds:
            driver += ["--idle-seconds", str(seconds)]
    # The subreaper also retires the fixture's portal and any orphaned processes.
    command = [sys.executable, str(NATIVE / "journey-process.py"), "dbus-run-session", "--",
               "xvfb-run", "-a", "-s", "-noreset -screen 0 1440x900x24", *driver]
    attempts = 5 if mode == "worker" else 3
    for attempt in range(1, attempts + 1):
        log = output.with_suffix(f".attempt-{attempt}.log")
        with log.open("w") as stderr:
            result = subprocess.run(command, text=True, stdout=subprocess.PIPE, stderr=stderr)
        if result.returncode == 0:
            records = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
            assert len(records) == (2 if mode == "list" and seconds else 1), result.stdout
            data = {"attempt": attempt}
            for row in records:
                data["cpu" if "idleSeconds" in row else "wheel"] = row
            output.write_text(json.dumps(data, indent=2) + "\n")
            return data
        if result.returncode != 75 or attempt == attempts:
            raise RuntimeError(f"{binary.name} {mode} exited {result.returncode}. See {log}")


def aggregate(pairs):
    metrics = {
        "listWheelMs": ("list", "wheel", lambda row: statistics.median(row["wheelMs"])),
        "iconsWheelMs": ("icons", "wheel", lambda row: statistics.median(row["wheelMs"])),
    }
    for scenario, prefix in (("list", "still"), ("worker", "worker"), ("dialog", "dialog")):
        for process in ("desktop", "engine"):
            metrics[f"{prefix}{process.title()}CpuPercent"] = (
                scenario, "cpu", lambda row, process=process:
                100 * row[f"{process}Ticks"] / row["clockTicksPerSecond"] / row["idleSeconds"],
            )
    summary = {}
    for key, (scenario, kind, value) in metrics.items():
        samples = [(value(pair["base"][scenario][kind]), value(pair["tip"][scenario][kind]))
                   for pair in pairs if all(scenario in pair[side] and kind in pair[side][scenario]
                                            for side in ("base", "tip"))]
        if samples:
            shifts = [tip - base for base, tip in samples]
            summary[key] = {"base": round(statistics.median(base for base, _ in samples), 3),
                            "tip": round(statistics.median(tip for _, tip in samples), 3),
                            "medianPairedChange": round(statistics.median(shifts), 3),
                            "pairedChanges": [round(delta, 3) for delta in shifts]}
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path, nargs="?")
    parser.add_argument("tip", type=Path, nargs="?")
    parser.add_argument("work", type=Path, nargs="?")
    parser.add_argument("--worker", type=Path)
    parser.add_argument("--dialog", type=Path)
    parser.add_argument("--seconds", type=int, default=30)
    parser.add_argument("--pairs", type=int, default=5)
    parser.add_argument("--mode", choices=["list", "icons", "worker", "dialog"], action="append")
    args = parser.parse_args()
    if args.worker:
        print(json.dumps(worker(args.worker.resolve(), args.seconds)))
        return
    if args.dialog:
        print(json.dumps(dialog(args.dialog.resolve(), args.seconds)))
        return
    if not all((args.base, args.tip, args.work)) or args.pairs < 1 or args.seconds < 0:
        parser.error("provide BASE TIP WORK and positive pairs")
    if args.seconds == 0 and (not args.mode or {"worker", "dialog"}.intersection(args.mode)):
        parser.error("Worker and dialog CPU samples require a positive duration")

    work = args.work.resolve()
    assert work.is_relative_to(ROOT / "target")
    work.mkdir(parents=True)
    modes = args.mode or ("list", "icons", "worker")
    if {"list", "icons"}.intersection(modes):
        fixture = work / "files"
        fixture.mkdir()
        for index in range(1, 100_001):
            (fixture / f"Item-{index:06d}.txt").touch()
        os.environ["AMPLEFILE_WINDOW_FIXTURE"] = str(fixture)
    scratch = work / "scratch"
    scratch.mkdir(mode=0o700)
    os.environ.update(TMPDIR=str(scratch),
                      PYTHONDONTWRITEBYTECODE="1", GVFS_DISABLE_FUSE="1", GIO_USE_VFS="local")
    os.environ.setdefault("LP_NUM_THREADS", "4")
    os.environ.setdefault("VK_DRIVER_FILES", LAVAPIPE)
    os.environ["PATH"] = f"{LOCAL_TOOLS}:{os.environ['PATH']}"
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "XAUTHORITY",
                "DBUS_SESSION_BUS_ADDRESS", "DBUS_SYSTEM_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS",
                "DBUS_STARTER_ADDRESS", "DBUS_STARTER_BUS_TYPE", "GNOME_KEYRING_CONTROL",
                "SSH_AUTH_SOCK"):
        os.environ.pop(key, None)
    binaries = {key: path.resolve() for key, path in (("base", args.base), ("tip", args.tip))}
    evidence = {"binaries": {
        key: {name: hashlib.file_digest((path.parent / name).open("rb"), "sha256").hexdigest()
              for name in ("amplefile-desktop", "amplefile-engine")}
        for key, path in binaries.items()
    }, "vulkanDriver": Path(os.environ["VK_DRIVER_FILES"]).name,
        "lavapipeThreads": os.environ["LP_NUM_THREADS"], "pairs": []}
    for index in range(args.pairs):
        order = ["base", "tip"] if index % 2 == 0 else ["tip", "base"]
        pair = {"order": order, "base": {}, "tip": {}}
        for mode in modes:
            for side in order:
                print(f"Pair {index + 1}, {mode}, {side}", flush=True)
                pair[side][mode] = trial(binaries[side], mode,
                                         work / f"{index + 1}-{mode}-{side}.json", args.seconds)
        evidence["pairs"].append(pair)
        evidence["summary"] = aggregate(evidence["pairs"])
        (work / "report.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print(json.dumps(evidence["summary"], indent=2))


if __name__ == "__main__":
    main()
