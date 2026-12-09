"""Measure Quick Look in an isolated 1280x800 X11 session."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

from PIL import ImageGrab

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "settings"))
from x11 import button, click, display, front, keys, move, sync, wait_window

work = Path(sys.argv[1])
binary = Path(sys.argv[2]).resolve()
mode = sys.argv[3]
colors = ((236, 32, 201), (23, 190, 159))


def fixture(path, count=256):
    offsets = [0]
    with path.open("wb") as f:
        f.write(b"%PDF-1.4\n")

        def obj(value):
            start = len(offsets)
            offsets.append(f.tell())
            f.write(f"{start} 0 obj\n".encode() + value + b"\nendobj\n")

        obj(b"<< /Type /Catalog /Pages 2 0 R >>")
        kids = " ".join(f"{3 + i * 2} 0 R" for i in range(count))
        obj(f"<< /Type /Pages /Count {count} /Kids [{kids}] >>".encode())
        for i in range(count):
            obj(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 360] /Contents {4+2*i} 0 R >>".encode())
            ink = " ".join(str(n / 255) for n in colors[i % 2])
            block = f"{ink} rg 0 0 595 360 re f\n".encode()
            # Keep an ordinary PDF drawing workload on each page.
            for y in range(0, 360, 3):
                block += f"0.2 g 30 {y} {130 + y} 1 re f\n".encode()
            block += (b"% Synthetic page contents for repeatable input size\n" * 1600)
            obj(f"<< /Length {len(block)} >>\nstream\n".encode() + block + b"endstream")
        start = f.tell()
        f.write(f"xref\n0 {len(offsets)}\n0000000000 65535 f \n".encode())
        for offset in offsets[1:]:
            f.write(f"{offset:010} 00000 n \n".encode())
        f.write(f"trailer\n<< /Size {len(offsets)} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n".encode())


def appears(color, timeout=8):
    start = time.monotonic()
    while time.monotonic() - start < timeout:
        shot = ImageGrab.grab(bbox=(440, 180, 840, 640)).resize((100, 115))
        if sum(all(abs(a - b) <= 3 for a, b in zip(pixel, color))
               for pixel in shot.get_flattened_data()) > 400:
            return round(1000 * (time.monotonic() - start), 1)
        time.sleep(.012)
    return None


folder = work / "Fixture Documents"
folder.mkdir()
pdf = folder / "Preview Trial.pdf"
fixture(pdf)
prefs = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"]) / "native-window"
prefs.mkdir(parents=True)
(prefs / "tour-done.json").write_text("true")
with (work / "desktop.log").open("wb") as log:
    app = subprocess.Popen(
        [binary, *(["--disable-gpu"] if mode == "release" else []), pdf],
        start_new_session=True, stdout=log, stderr=subprocess.STDOUT,
    )
    try:
        win = wait_window(pid=app.pid)
        front(win, resize=True)
        time.sleep(1)
        if mode == "release":
            click(687, 461)
            click(330, 140)
        keys("space", delay=0)
        first = appears(colors[0])
        if first is None:
            ImageGrab.grab().save(work / "first-page-missing.png")
            raise AssertionError("first PDF page did not appear")
        move(620, 510)
        for _ in range(11):
            button(display, 5, 1, 0)
            button(display, 5, 0, 0)
        sync(display, 0)
        second = appears(colors[1], timeout=2)
        advance = None
        if mode == "baseline":
            # The historical preview needs its explicit Next Page control.
            move(1044, 107)
            button(display, 1, 1, 0)
            button(display, 1, 0, 0)
            sync(display, 0)
            advance = appears(colors[1])
        print(json.dumps({"mode": mode, "pages": 256, "bytes": pdf.stat().st_size,
                          "firstPageMs": first, "wheelToNextPageMs": second,
                          "buttonToNextPageMs": advance}))
        if second is None:
            ImageGrab.grab().save(work / "second-page-missing.png")
        if mode == "native":
            assert second is not None, "wheel scroll did not paint the second PDF page"
        keys("Escape", "Control_L+q")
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
