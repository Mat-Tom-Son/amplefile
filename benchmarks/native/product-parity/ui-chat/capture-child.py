#!/usr/bin/python3
"""Pair the released Child Chat fixture with the Rust Engine journey."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from PIL import Image

NATIVE = Path(__file__).resolve().parents[2]
VISUAL = NATIVE / "visual"
sys.path.insert(0, str(VISUAL))

from fixture import prepare
from run import SCREEN, environment, export_reference, session


def capture_rust(profile, path, settings, output):
    window_smoke = Path(settings["VISUAL_RUST"]).with_name("examples") / "window-smoke"
    updated = {
        **settings,
        "AMPLEFILE_CHILD_CHAT_APPEARANCE": str(profile / "state/native-window/appearance.json"),
        "AMPLEFILE_PILOT_OPENBOX": settings["VISUAL_OPENBOX"],
    }
    output.mkdir()
    with tempfile.TemporaryDirectory(prefix="afchild.", dir="/tmp") as temporary:
        env = environment(profile, temporary, updated)
        env["PATH"] = f'{Path(settings["VISUAL_XDOTOOL"]).parent}:{env["PATH"]}'
        command = [sys.executable, NATIVE / "journey-process.py", "dbus-run-session",
                   f"--config-file={VISUAL / 'session-bus.conf'}", "--",
                   "xvfb-run", "-a", "-s", SCREEN, window_smoke, "--child-chats-display", output]
        with path.open("w") as log:
            subprocess.run(command, env=env, stdout=log, stderr=log, check=True, timeout=180)


def crop_pair(left, right, output):
    with Image.open(left) as reference, Image.open(right) as rust:
        width = 320
        height = min(reference.height, rust.height)
        pair = Image.new("RGB", (width * 2, height))
        for index, screenshot in enumerate((reference, rust)):
            pair.paste(screenshot.crop((screenshot.width - width, 0, screenshot.width, height)),
                       (index * width, 0))
        pair.quantize(colors=192, dither=Image.Dither.NONE).save(output, optimize=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--text-size", choices=("standard", "large"), action="append")
    args = parser.parse_args()
    root = NATIVE.parents[1]
    work = args.output.resolve()
    if not work.is_relative_to(root / "target"):
        raise ValueError("Child Chat captures require a scratch directory under target/")
    work.mkdir(parents=True)
    settings = {f"VISUAL_{name}": os.environ[f"VISUAL_{name}"]
                for name in ("RELEASE", "RUST", "OPENBOX", "XDOTOOL")}
    settings["VISUAL_NODE"] = os.environ.get("VISUAL_NODE") or shutil.which("node")
    settings["VISUAL_MEASURE_CHAT"] = "1"
    for size in args.text_size or ("standard", "large"):
        for theme in ("dark", "light"):
            run = work / size / theme
            run.mkdir(parents=True)
            with tempfile.TemporaryDirectory(dir=run) as temporary:
                scratch = Path(temporary)
                profile = scratch / "profile"
                prepare(profile, theme, seeded=False, text_size=size)
                source = scratch / "source"
                export_reference(source)
                release = run / "release"
                failed = session(profile, source, theme, build="release", phase="child-chat",
                                 output=release, settings=settings, only={"child-chat-question"},
                                 text_size=size)
                if failed:
                    raise RuntimeError(f"Released Child Chat capture failed. See {release}")
                rust = run / "rust"
                capture_rust(profile, run / "rust.log", settings, rust)
                crop_pair(release / "child-chat-question.png", rust / "child-chat.png",
                          run / "child-chat-pair.png")
                crop_pair(release / "child-chat-question.png", rust / "child-question.png",
                          run / "child-chat-question-pair.png")
                print(f"Captured {size} {theme} Child Chat pair", flush=True)


if __name__ == "__main__":
    main()
