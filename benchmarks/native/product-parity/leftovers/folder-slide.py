"""Compare the arriving filename's position with its final position."""
import json
from math import sqrt
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

from PIL import ImageGrab

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "settings"))
from x11 import click, front, keys, wait_window


def column_ink(image):
    background = image.getpixel((200, 22))
    return [
        sum(max(0, image.getpixel((x, y)) - background) for y in range(7, 31))
        for x in range(30, 180)
    ]


def axis_offset(reference, actual, radius, start, end):
    def score(shift):
        pixels = [(reference[x], actual[x + shift]) for x in range(start, end)]
        power = sum(a * a for a, _ in pixels) * sum(b * b for _, b in pixels)
        return sum(a * b for a, b in pixels) / sqrt(power) if power else 0.

    shift = max(range(-radius, radius + 1), key=score)
    return shift if score(shift) > 0.86 else None


def row_ink(image):
    background = image.getpixel((200, 22))
    return [
        sum(max(0, image.getpixel((x, y)) - background) for x in range(30, 180))
        for y in range(40)
    ]


work, binary, mode = sys.argv[1:]
work = Path(work)
state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
assert state == work / "state", "Run through the isolated window launcher"
reduced = mode == "reduced-slide"
place_change = mode == "place-slide"
preferences = state / "native-window"
preferences.mkdir()
(preferences / "tour-done.json").write_text("true")
(preferences / "appearance.json").write_text(json.dumps({
    "version": 1, "mode": "dark", "motion": "reduce" if reduced else "system",
}))
root = Path.home() if place_change else work / "Motion Fixture"
target = root / ("Documents" if place_change else "Oak")
target.mkdir(parents=True)
(target / "Navigation marker.txt").write_text("fixture")

with (work / "desktop.log").open("wb") as log:
    app = subprocess.Popen([binary, root], start_new_session=True, stdout=log, stderr=log)
    try:
        win = wait_window(pid=app.pid)
        front(win, resize=True)
        time.sleep(1)
        click(330, 140)

        def row():
            return ImageGrab.grab(bbox=(254, 120, 635, 160)).convert("L")

        before = row()
        frames = []
        start = time.monotonic()
        keys("Control_L+Down", delay=0)
        while time.monotonic() - start < 1.5:
            frames.append((round(1000 * (time.monotonic() - start)), row()))
            time.sleep(0.008)
        final = frames[-1][1]
        assert before.tobytes() != final.tobytes(), "The destination folder did not appear"
        reference = column_ink(final)
        offsets = [
            (elapsed, shift) for elapsed, image in frames
            if (shift := axis_offset(reference, column_ink(image), 15, 15, 135)) is not None
        ]
        assert offsets and offsets[-1][1] == 0, offsets
        vertical = []
        if reduced or place_change:
            assert all(shift == 0 for _, shift in offsets), offsets
        else:
            assert any(shift > 0 for _, shift in offsets), offsets
        if place_change:
            baseline = row_ink(final)
            vertical = [
                (elapsed, shift) for elapsed, image in frames
                if (shift := axis_offset(baseline, row_ink(image), 4, 4, 36)) is not None
            ]
            assert vertical and vertical[-1][1] == 0, vertical
            assert any(shift > 0 for _, shift in vertical), vertical
        print(json.dumps({"mode": mode, "offsetsMsAndPx": offsets, "verticalMsAndPx": vertical}))
        keys("Control_L+q")
    finally:
        try:
            os.killpg(app.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            app.wait(5)
        except subprocess.TimeoutExpired:
            os.killpg(app.pid, signal.SIGKILL)
            app.wait()
