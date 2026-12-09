"""Measure Quick Look in an isolated 1280x800 X11 session."""
from io import BytesIO
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

from PIL import Image, ImageChops, ImageDraw, ImageGrab

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "settings"))
from x11 import button, click, display, front, keys, move, sync, wait_window

work = Path(sys.argv[1])
binary = Path(sys.argv[2]).resolve()
mode = sys.argv[3]
kind = os.environ.get("AMPLEFILE_PDF_FIXTURE", "vector")
dwell_ms = int(os.environ.get("AMPLEFILE_PDF_DWELL_MS", "0"))
navigation = os.environ.get("AMPLEFILE_PDF_NAVIGATION")
count = {"vector": 256, "scan": 32}[kind]
colors = ((236, 32, 201), (23, 190, 159))


def scan(page):
    image = Image.new("RGB", (2800, 1694), "white")
    ink = ImageDraw.Draw(image)
    for y in range(60, 1640, 28):
        ink.text((140, y), f"{page + 1:02d}  " + "Inventory and reconciliation. " * 13,
                 fill="black", font_size=20)
    ink.rectangle((1200, 140, 2660, 1554), fill=colors[page % 2])
    stream = BytesIO()
    image.save(stream, "JPEG", quality=91)
    return stream.getvalue()


def fixture(path):
    offsets = [0]
    with path.open("wb") as f:
        f.write(b"%PDF-1.4\n")

        def obj(value):
            start = len(offsets)
            offsets.append(f.tell())
            f.write(f"{start} 0 obj\n".encode() + value + b"\nendobj\n")

        obj(b"<< /Type /Catalog /Pages 2 0 R >>")
        stride = 3 if kind == "scan" else 2
        kids = " ".join(f"{3 + i * stride} 0 R" for i in range(count))
        obj(f"<< /Type /Pages /Count {count} /Kids [{kids}] >>".encode())
        for i in range(count):
            contents = 4 + stride * i
            if kind == "scan":
                obj((f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 360] /Contents {contents} 0 R "
                     f"/Resources << /XObject << /Scan {contents + 1} 0 R >> >> >>").encode())
                block = b"q 595 0 0 360 0 0 cm /Scan Do Q\n"
                obj(f"<< /Length {len(block)} >>\nstream\n".encode() + block + b"endstream")
                jpeg = scan(i)
                obj((f"<< /Type /XObject /Subtype /Image /Width 2800 /Height 1694 /BitsPerComponent 8 "
                     f"/ColorSpace /DeviceRGB /Filter /DCTDecode /Length {len(jpeg)} >>\nstream\n").encode()
                    + jpeg + b"\nendstream")
                continue
            obj(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 360] /Contents {contents} 0 R >>".encode())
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


def appears(color, start, timeout=8):
    while time.monotonic() - start < timeout:
        # Exclude the bottom of the viewport, where a prefetched second page
        # can already have a visible edge before the first wheel event.
        shot = ImageGrab.grab(bbox=(500, 190, 870, 540)).resize((100, 100))
        if sum(all(abs(a - b) <= 3 for a, b in zip(pixel, color))
               for pixel in shot.get_flattened_data()) > 400:
            return round(1000 * (time.monotonic() - start), 1)
        time.sleep(.012)
    return None


def wait_until(check, description, timeout=2):
    deadline = time.monotonic() + timeout
    while not (value := check()):
        assert time.monotonic() < deadline, description
        time.sleep(.02)
    return value


def render_worker(desktop):
    # Only inspect and signal renderer children of the desktop this probe started.
    for task in Path(f"/proc/{desktop}/task").iterdir():
        try:
            children = (task / "children").read_text().split()
        except FileNotFoundError:
            continue
        for child in children:
            path = Path(f"/proc/{child}/cmdline")
            try:
                args = path.read_bytes().split(b"\0")
                if b"--pdf-render-worker" in args and b"thumbnail" not in args:
                    return int(child)
            except FileNotFoundError:
                pass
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
        start = time.monotonic()
        keys("space", delay=0)
        first = appears(colors[0], start)
        if first is None:
            ImageGrab.grab().save(work / "first-page-missing.png")
            raise AssertionError("first PDF page did not appear")
        if navigation == "cancel":
            first_worker = wait_until(lambda: render_worker(app.pid), "missing PDF renderer")
            os.kill(first_worker, signal.SIGSTOP)
            keys("Page_Down", delay=0)
            time.sleep(.15)
            keys(*(["Page_Down"] * 10), delay=.025)
            wait_until(lambda: not Path(f"/proc/{first_worker}").exists(),
                       "scrolling past a pending render did not reap the renderer")
            next_worker = wait_until(lambda: render_worker(app.pid), "renderer did not restart")
            os.kill(next_worker, signal.SIGSTOP)
            keys("Page_Down", delay=0)
            time.sleep(.15)
            keys("Escape", delay=0)
            wait_until(lambda: not Path(f"/proc/{next_worker}").exists(),
                       "closing Preview did not reap the renderer")
            print(json.dumps({"mode": mode, "fixture": kind, "renderCancellation": "passed"}))
            keys("Control_L+q")
            sys.exit(0)
        if navigation == "keyboard":
            for key, color in (
                ("space", colors[1]), ("Shift_L+space", colors[0]),
                ("Page_Down", colors[1]), ("Page_Up", colors[0]),
            ):
                start = time.monotonic()
                keys(key, delay=0)
                assert appears(color, start, timeout=3) is not None, f"{key} did not scroll the PDF"
            region = (500, 190, 870, 540)
            time.sleep(.35)
            for key in ("Down", "Up", "Right", "Left"):
                before = ImageGrab.grab(bbox=region)
                keys(key, delay=0)
                deadline = time.monotonic() + 2
                while not ImageChops.difference(before, ImageGrab.grab(bbox=region)).getbbox():
                    assert time.monotonic() < deadline, f"{key} did not move PDF pixels"
                    time.sleep(.02)
            print(json.dumps({"mode": mode, "fixture": kind, "keyboardScroll": "passed"}))
            keys("Escape", "Control_L+q")
            sys.exit(0)
        move(620, 510)
        time.sleep(dwell_ms / 1000)
        start = time.monotonic()
        for _ in range(11):
            button(display, 5, 1, 0)
            button(display, 5, 0, 0)
        sync(display, 0)
        second = appears(colors[1], start, timeout=3)
        advance = None
        if mode == "baseline":
            # The historical preview needs its explicit Next Page control.
            move(1044, 107)
            start = time.monotonic()
            button(display, 1, 1, 0)
            button(display, 1, 0, 0)
            sync(display, 0)
            advance = appears(colors[1], start)
        print(json.dumps({"mode": mode, "fixture": kind, "pages": count, "bytes": pdf.stat().st_size,
                          "dwellMs": dwell_ms,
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
