"""Sample real X11 window pixels while Settings opens and closes."""
import argparse
import ctypes as c
import json
import os
from contextlib import nullcontext
from pathlib import Path
import select
import shutil
import signal
import statistics
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "settings"))
import x11  # noqa: E402


class XImage(c.Structure):
    _fields_ = [
        ("width", c.c_int), ("height", c.c_int), ("xoffset", c.c_int),
        ("format", c.c_int), ("data", c.c_void_p), ("byte_order", c.c_int),
        ("bitmap_unit", c.c_int), ("bitmap_bit_order", c.c_int),
        ("bitmap_pad", c.c_int), ("depth", c.c_int),
        ("bytes_per_line", c.c_int), ("bits_per_pixel", c.c_int),
    ]


get_image = x11.api(
    x11.L, "XGetImage", c.POINTER(XImage), x11.P, x11.W,
    x11.I, x11.I, x11.U, x11.U, x11.W, x11.I,
)
destroy_image = x11.api(x11.L, "XDestroyImage", x11.I, c.POINTER(XImage))


class DamageRecorder:
    """Wake on window damage so recording starts before the first paint."""

    def __init__(self, window):
        damage = c.CDLL("libXdamage.so.1")
        query = x11.api(damage, "XDamageQueryExtension", x11.I, x11.P,
                        c.POINTER(x11.I), c.POINTER(x11.I))
        self.event_type, error_type = x11.I(), x11.I()
        assert query(x11.display, c.byref(self.event_type), c.byref(error_type)), "XDamage unavailable"
        create = x11.api(damage, "XDamageCreate", x11.W, x11.P, x11.W, x11.I)
        self.subtract = x11.api(damage, "XDamageSubtract", None, x11.P, x11.W, x11.W, x11.W)
        self.destroy = x11.api(damage, "XDamageDestroy", None, x11.P, x11.W)
        self.check = x11.api(x11.L, "XCheckTypedEvent", x11.I, x11.P, x11.I, x11.P)
        self.fd = x11.api(x11.L, "XConnectionNumber", x11.I, x11.P)(x11.display)
        self.event = (c.c_long * 24)()
        self.handle = create(x11.display, window, 3)  # DamageReportNonEmpty
        self.subtract(x11.display, self.handle, 0, 0)
        x11.sync(x11.display, 0)
        while self.check(x11.display, self.event_type, self.event):
            pass

    def next(self, deadline):
        while time.monotonic() < deadline:
            if self.check(x11.display, self.event_type, self.event):
                self.subtract(x11.display, self.handle, 0, 0)
                return True
            select.select([self.fd], [], [], max(0., deadline - time.monotonic()))
        return False

    def close(self):
        self.destroy(x11.display, self.handle)
        x11.sync(x11.display, 0)


def pixels(window, x, y, width, height):
    image = get_image(x11.display, window, x, y, width, height, -1, 2)
    if not image:
        raise RuntimeError("X11 window stopped presenting")
    try:
        layout = image.contents
        assert layout.bits_per_pixel == 32 and layout.byte_order == 0
        return c.string_at(layout.data, layout.bytes_per_line * height)
    finally:
        destroy_image(image)


def capture(window, send):
    def read():
        # A single XGetImage keeps the backdrop sample and both card edges on
        # the same presented frame even if the next frame is already ready.
        data = pixels(window, 0, 40, 1280, 413)
        stride = 1280 * 4
        shade = b"".join(data[y * stride + 1235 * 4:y * stride + 1259 * 4]
                         for y in range(410, 413))
        width = data[356 * stride:357 * stride]
        height = b"".join(data[y * stride + 640 * 4:y * stride + 641 * 4] for y in range(200))
        return shade, width, height

    before = read()
    deadline = time.monotonic() + 3
    unchanged = time.monotonic()
    while time.monotonic() - unchanged < 0.15:
        time.sleep(0.015)
        frame = read()
        if frame != before:
            before = frame
            unchanged = time.monotonic()
        if time.monotonic() > deadline:
            raise AssertionError("the starting window did not settle")
    recorder = DamageRecorder(window)
    try:
        started = time.monotonic()
        send()
        samples = [(0.0, before)]
        # A cold Settings page can take longer to prepare than its animation.
        # Keep its first unchanged paint as a timing reference too.
        deadline = started + 2.0
        while recorder.next(deadline):
            time_ms = (time.monotonic() - started) * 1000
            frame = read()
            if len(samples) == 1 or frame != samples[-1][1]:
                samples.append((time_ms, frame))
        return samples
    finally:
        recorder.close()


def shade(strip):
    return sum(sum(strip[i:i+3]) for i in range(0, len(strip), 4)) / (len(strip) / 4 * 3)


def changes(strip, first, last):
    steps = []
    for i in range(first * 4, last * 4, 4):
        edge = sum(abs(strip[i + channel] - strip[i - 4 + channel]) for channel in range(3))
        steps.append((edge, i // 4))
    return max(steps)


def describe(samples):
    first_shade = shade(samples[0][1][0])
    final_shade = shade(samples[-1][1][0])
    if abs(final_shade - first_shade) < 5:
        raise AssertionError(f"Settings backdrop did not change ({first_shade:.1f}, {final_shade:.1f})")
    return [
        {
            "ms": round(at, 1),
            "shadeProgress": round((shade(frame[0]) - first_shade) / (final_shade - first_shade), 3),
            "leftEdge": changes(frame[1], 80, 350),
            "rightEdge": changes(frame[1], 930, 1220),
            "topEdge": changes(frame[2], 5, 190),
        }
        for at, frame in samples
    ]


def css_bezier(fraction, first, second):
    def component(t, a, b):
        remaining = 1. - t
        return 3. * remaining * remaining * t * a + 3. * remaining * t * t * b + t ** 3

    low, high = 0., 1.
    for _ in range(18):
        middle = (low + high) / 2.
        if component(middle, first[0], second[0]) < fraction:
            low = middle
        else:
            high = middle
    return component((low + high) / 2., first[1], second[1])


def dialog_geometry(samples):
    """Infer card progress from the backdrop on the same presented frame."""
    right = samples[-1]["rightEdge"][1]
    top = samples[-1]["topEdge"][1] + 40  # vertical strip starts at y=40
    comparisons = []
    for sample in samples:
        shade_progress = sample["shadeProgress"]
        x, y = sample["rightEdge"][1], sample["topEdge"][1] + 40
        if not (0.05 < shade_progress < 0.95 and right - 20 <= x <= right + 2
                and top - 2 <= y <= top + 22):
            continue  # The largest edge before the card is visible belongs to the file window.
        # Invert CSS ease-out by exchanging the two control-point axes.
        elapsed = 180. * css_bezier(shade_progress, (0., 0.), (1., 0.58))
        progress = css_bezier(elapsed / 260., (0.2, 0.), (0., 1.))
        expected_x = right - 0.03 * (right - 640.) * (1. - progress)
        expected_y = top + (0.03 * (400. - top) + 8.) * (1. - progress)
        comparisons.append({"ms": sample["ms"], "shadeProgress": shade_progress,
                            "edge": [x, y], "expectedEdge": [round(expected_x, 2), round(expected_y, 2)]})
    return {"settledEdge": [right, top], "comparisons": comparisons}


def assert_dialog_entrance(geometry):
    right, top = geometry["settledEdge"]
    comparisons = geometry["comparisons"]
    assert any(x < right or y > top for x, y in (row["edge"] for row in comparisons)), geometry
    for row in comparisons:
        (x, y), (expected_x, expected_y) = row["edge"], row["expectedEdge"]
        # Pixel-edge estimates include card borders, shadows, and raster rounding.
        assert abs(x - expected_x) <= 2.5 and abs(y - expected_y) <= 3.5, row


def menu_trial(window, warm, pointer=(610, 365)):
    x, y = pointer
    geometry = x11.attributes(window)
    left = min(x - 12, geometry.width - 420)
    top = min(y - 12, geometry.height - 580)
    width = min(420, geometry.width - left)
    height = min(580, geometry.height - top)

    def image():
        return pixels(window, left, top, width, height)

    x11.move(x, y)
    time.sleep(0.2)
    closed = image()

    def open_menu():
        x11.button(x11.display, 3, 1, 0)
        x11.button(x11.display, 3, 0, 0)
        x11.sync(x11.display, 0)

    if warm:
        open_menu()
        time.sleep(0.6)
        x11.keys("Escape", delay=0)
        time.sleep(0.45)
        closed = image()

    def sequence(send):
        recorder = DamageRecorder(window)
        changes = [(0., image())]
        started = time.monotonic()
        try:
            send()
            while recorder.next(started + .55):
                elapsed = (time.monotonic() - started) * 1000.
                frame = image()
                if frame != changes[-1][1]:
                    changes.append((elapsed, frame))
            changes.append(((time.monotonic() - started) * 1000., image()))
            return changes
        finally:
            recorder.close()

    offset_x = left - x

    def relative_signal(samples, settled):
        # Compare the direction of each pixel change to the fully painted menu.
        # Counting pixels above a threshold alone can overshoot when soft text
        # covers more pixels before its scale settles.
        reference = [(i, settled[i] - closed[i]) for i in range(0, len(settled), 4)
                     if abs(settled[i] - closed[i]) >= 12]
        energy = sum(change * change for _, change in reference)
        described = []
        for at, frame in samples:
            mask = [
                index // 4 for index in range(0, len(frame), 4)
                if abs(frame[index] - closed[index]) >= 12
            ]
            box = None
            if mask:
                left = min(i % width for i in mask)
                right = max(i % width for i in mask)
                box = [left + offset_x, mask[0] // width + top - y, right - left + 1,
                       (mask[-1] // width) - (mask[0] // width) + 1]
            described.append({
                "ms": round(at, 1), "signal": round(len(mask) / len(reference), 3),
                "paintProgress": round(sum(
                    (frame[i] - closed[i]) * change for i, change in reference
                ) / energy, 3), "box": box,
            })
        return described

    opening = sequence(open_menu)
    maximum = sum(abs(a - b) >= 12 for a, b in zip(opening[-1][1][::4], closed[::4]))
    if maximum < 60:
        raise AssertionError("The file-window context menu did not appear in the captured region")
    closing = sequence(lambda: x11.keys("Escape", delay=0))
    return {
        "opening": relative_signal(opening, opening[-1][1]),
        "closing": relative_signal(closing, opening[-1][1]),
    }


def button_trial(window, at, file_manager, reduced):
    from dialog_lane import EASE_OUT, assert_progress, frames, paint_progress
    target = at.named("New Folder…", "button")
    x, y, width, height = target.queryComponent().getExtents(at.at.DESKTOP_COORDS)
    # Sample the hover fill before opening a dialog. The backdrop blur can
    # exceed the virtual display's frame budget during the 110 ms trace.
    x11.move(x - 16, y - 16)
    time.sleep(.3)
    hover_frames = frames(window, (x + 7, y + height // 2 - 2, 4, 5),
                          lambda: x11.move(x + width // 2, y + height // 2))
    hover = assert_progress(paint_progress(hover_frames), 110, EASE_OUT, reduced,
                            max_rms=.10, distinguish_linear=True)

    if not file_manager:
        at.activate(target)
        target = at.named("Cancel", "button")
        x, y, width, height = target.queryComponent().getExtents(at.at.DESKTOP_COORDS)
        x11.move(x + width // 2, y + height // 2)
        time.sleep(.55)
    assert width > 30 and height > 16, (x, y, width, height)

    def extent():
        strip = pixels(window, x - 5, y + height // 2, width + 10, 1)
        outside = strip[:3]
        mask = [
            i // 4 for i in range(4, len(strip), 4)
            if sum(abs(strip[i + c] - outside[c]) for c in range(3)) >= 18
        ]
        return (mask[0] - 5, mask[-1] - 5) if mask else None

    rest = None
    stable_at = time.monotonic()
    deadline = stable_at + 4
    while rest is None or time.monotonic() - stable_at < 0.25:
        sample = extent()
        if sample != rest:
            rest = sample
            stable_at = time.monotonic()
        if time.monotonic() > deadline:
            raise AssertionError("The unpressed button did not reach a stable painted width")
        time.sleep(0.012)
    started = time.monotonic()
    x11.button(x11.display, 1, 1, 0)
    x11.sync(x11.display, 0)
    changes = []
    try:
        while time.monotonic() - started < 0.5:
            sample = extent()
            if not changes or changes[-1]["extent"] != sample:
                changes.append({"ms": round((time.monotonic() - started) * 1000, 1), "extent": sample})
            time.sleep(0.008)
        held = extent()
        assert rest is not None and held is not None, (rest, held, changes)
        unpressed_width = rest[1] - rest[0] + 1
        held_width = held[1] - held[0] + 1
        scale = 0.95 if file_manager else 0.96
        assert abs(held_width - scale * unpressed_width) <= 1., (rest, held, changes)
        if reduced:
            assert all(change["extent"] in (rest, held) for change in changes), changes
        else:
            assert held[1] < rest[1], (held, rest)
            assert next(change["ms"] for change in changes
                        if change["extent"] == held) <= 115., changes
        x11.move(x + width - 1, y + height // 2)
    finally:
        x11.button(x11.display, 1, 0, 0)
        x11.sync(x11.display, 0)
    at.eventually("Release in the original hitbox reached the button",
                  lambda: any(node.getRoleName() == "dialog" for node in at.tree()) == file_manager)
    return {"rest": rest, "held": held, "accessibleWidth": width,
            "referenceScale": scale, "reduced": reduced, "hover": hover,
            "hoverControl": "New Folder…", "pressedControl": "New Folder…" if file_manager else "Cancel",
            "releasedFromStableHitbox": True, "samples": changes}


def paint_primitive_trial(binary, output, reduced=False):
    points = {
        "translatedInside": (90, 36), "translatedOutside": (110, 36),
        "nestedClipInside": (90, 60), "nestedClipOutside": (110, 60),
        "captured": (190, 35), "replayedInside": (320, 35), "replayedOutside": (360, 35),
        "row": (45, 108), "phaseMarker": (147, 105),
        "firstBlur": (244, 180), "firstBlurEdge": (244, 170),
        "secondBlur": (344, 180), "aboveBlur": (244, 165),
        "whiteOutsideBlur": (247, 165),
    }

    def sample(window):
        stride = 400 * 4
        data = pixels(window, 0, 0, 400, 220)
        return {name: tuple(data[y * stride + x * 4:y * stride + x * 4 + 3][::-1])
                for name, (x, y) in points.items()}

    def wait_for(window, field, expected):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            frame = sample(window)
            if expected(frame[field]):
                return frame
            time.sleep(0.01)
        raise AssertionError((field, frame))

    black, red, green, blue = (0, 0, 0), (255, 0, 0), (0, 255, 0), (0, 0, 255)
    with (output / "desktop.log").open("w") as log:
        env = os.environ.copy()
        if reduced:
            env["AMPLEFILE_PROBE_REDUCED"] = "1"
        app = subprocess.Popen([binary], env=env, start_new_session=True, stdout=log, stderr=log)
        try:
            window = x11.wait_window("Motion Paint Probe", app.pid)
            x11.front(window, resize=True)
            first = wait_for(window, "captured", lambda color: color == green)
            assert first["translatedInside"] == red and first["translatedOutside"] == black, first
            assert first["nestedClipInside"] == blue and first["nestedClipOutside"] == black, first
            assert 0 < first["secondBlur"][0] < first["firstBlur"][0] < 255, first
            assert abs(first["firstBlur"][0] - first["firstBlurEdge"][0]) <= 1, first
            assert first["aboveBlur"] == black and first["whiteOutsideBlur"] == (255, 255, 255), first
            from dialog_lane import EASE_OUT, assert_progress, frames, paint_progress
            # Read both sides of the same box in one X11 request, then isolate
            # the settled child fill and the new shadow from those frames.
            x11.move(30, 150)
            time.sleep(.2)
            capture = frames(window, (86, 168, 20, 6), lambda: x11.move(145, 177))
            def split(left, width):
                return [(ms, b"".join(raw[(row * 20 + left) * 4:(row * 20 + left + width) * 4]
                                     for row in range(6))) for ms, raw in capture]
            shadow = assert_progress(paint_progress(split(0, 3)), 110, EASE_OUT, reduced)
            brightness = assert_progress(paint_progress(split(15, 4)), 110, EASE_OUT, reduced)
            x11.move(30, 150)
            time.sleep(.2)
            x11.click(10, 10)
            selected = wait_for(window, "phaseMarker", lambda color: color == blue)
            assert selected["row"] == blue and selected["captured"] == green, selected
            x11.click(10, 10)
            replay = wait_for(window, "replayedInside", lambda color: 0 < color[1] < 255)
            assert replay["replayedOutside"] == black and replay["captured"] == black, replay
            assert replay["row"] == green, replay
            assert replay["firstBlur"] == replay["secondBlur"] == black, replay
        finally:
            stop(app)
    return {"initial": first, "cachedPaint": selected, "exit": replay,
            "controlShadow": shadow, "controlBrightness": brightness}


def menu_dialog_trial(window, at, reduced, warm):
    if warm:
        x11.click(945, 545, 3)
        at.activate(at.named("New Folder Here…", "menu item"))
        at.named("New Folder", "dialog")
        time.sleep(0.4)
        x11.keys("Escape")
        time.sleep(0.4)
    x11.click(945, 545, 3)
    item = at.named("New Folder Here…", "menu item")
    x, y, width, height = item.queryComponent().getExtents(at.at.DESKTOP_COORDS)
    assert width > 80 and y > 200, (x, y, width, height)
    x11.move(x + width // 2, y + height // 2)
    time.sleep(0.3)

    def sample():
        # The menu label and a neutral patch above it come from a single paint.
        stride = (1279 - x) * 4
        data = pixels(window, x, 100, 1279 - x, y + height - 100)
        label = [data[(row - 100) * stride + column * 4]
                 for row in range(y + 5, y + height - 5)
                 for column in range(10, min(width - 8, 160))]
        shade = statistics.mean(data[row * stride + 4 * (1245 - x)]
                                for row in range(8))
        label.sort()
        label_contrast = statistics.mean(label[-32:]) - statistics.mean(label[:32])
        return round(shade, 2), round(label_contrast, 2)

    before_shade, before_contrast = sample()
    assert before_contrast > 25, before_contrast
    recorder = DamageRecorder(window)
    try:
        start = time.monotonic()
        x11.button(x11.display, 1, 1, 0)
        x11.button(x11.display, 1, 0, 0)
        x11.sync(x11.display, 0)
        frames = []
        while recorder.next(start + 1.5):
            shade, contrast = sample()
            frames.append({"ms": round((time.monotonic() - start) * 1000, 1),
                           "shade": shade, "menuContrast": contrast})
    finally:
        recorder.close()
    at.named("New Folder", "dialog")
    final_shade, final_contrast = sample()
    assert abs(final_shade - before_shade) > 8 and final_contrast < 8
    overlap = [frame for frame in frames
               if abs(frame["shade"] - before_shade) > 3 and frame["menuContrast"] > 12]
    return {"reduced": reduced, "openMenu": [before_shade, before_contrast],
            "settledDialog": [final_shade, final_contrast], "overlap": overlap, "frames": frames}


def rapid_pointer_trial(window, at):
    row = at.named("Reference.txt", "table row")
    x, y, width, height = row.queryComponent().getExtents(at.at.DESKTOP_COORDS)
    sample_x = x + width // 3
    sample = lambda: tuple(pixels(window, sample_x, y + height // 2, 1, 1)[:3][::-1])
    x11.move(1200, 470)
    time.sleep(0.3)
    rest = sample()
    samples = []
    for _ in range(3):
        x11.move(sample_x, y + height - 2)
        time.sleep(0.2)
        hover = sample()
        assert hover == rest
        # Send the press and cancellation before the application can repaint.
        x11.button(x11.display, 1, 1, 0)
        x11.motion(x11.display, 0, sample_x, y + height + 1, 0)
        x11.button(x11.display, 1, 0, 0)
        x11.motion(x11.display, 0, 1200, 470, 0)
        x11.sync(x11.display, 0)
        time.sleep(0.4)
        samples.append(sample())
    return {"rest": rest, "released": samples}


def assert_menu_frames(result, reduced):
    settled = result["opening"][-1]["box"]
    assert settled is not None and result["closing"][-1]["box"] is None, result
    for phase, samples in result.items():
        intermediate = [sample for sample in samples if 0.06 < sample["paintProgress"] < 0.94]
        if reduced:
            assert not intermediate, (phase, intermediate)
            continue
        assert intermediate, (phase, samples)
        duration = 150 if phase == "opening" else 110
        final = 1. if phase == "opening" else 0.
        settled_at = next(sample["ms"] for sample in samples
                          if sample["ms"] > intermediate[-1]["ms"]
                          and abs(sample["paintProgress"] - final) <= .04)
        assert settled_at - intermediate[0]["ms"] <= duration + 25, (phase, samples)
        if phase == "closing":
            # At low opacity the panel rim drops out of the thresholded mask
            # before the menu text does. Check the fade and removal directly.
            assert all(sample["paintProgress"] <= previous["paintProgress"] + .025
                       for previous, sample in zip(samples, samples[1:])), samples
            continue
        # Below half opacity the soft shadow and round rim fall out of the
        # thresholded mask at different times. Use the established rim to
        # measure scale and its pointer anchor in the remaining moving frames.
        measured = [sample for sample in intermediate
                    if sample["box"] and sample["paintProgress"] >= .55]
        assert measured, (phase, samples)
        for sample in measured:
            x, y, width, height = sample["box"]
            progress = sample["paintProgress"]
            scale = 0.96 + 0.04 * progress
            expected_x = settled[0] + max(0, -settled[0]) * (1. - scale)
            expected_y = settled[1] + max(0, -settled[1]) * (1. - scale)
            expected_y -= 4. * (1. - progress)
            assert abs(x - expected_x) <= 6 and abs(y - expected_y) <= 6, (phase, sample)
            assert abs(width / settled[2] - scale) <= 0.035, (phase, sample)
            assert abs(height / settled[3] - scale) <= 0.035, (phase, sample)
        assert any(sample["box"][2:] != settled[2:] for sample in measured), (phase, measured)


def cpu_ticks(pid):
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


def profile(window, pid):
    x11.move(700, 370)
    time.sleep(0.5)
    tick_frequency = os.sysconf("SC_CLK_TCK")
    quiet = 0
    deadline = time.monotonic() + 12
    while quiet < 3:
        ticks = cpu_ticks(pid)
        time.sleep(0.25)
        quiet = quiet + 1 if cpu_ticks(pid) - ticks <= 1 else 0
        if time.monotonic() > deadline:
            raise AssertionError("The loaded listing did not reach an idle window")
    idle = []
    for _ in range(3):
        start = cpu_ticks(pid)
        before = time.monotonic()
        time.sleep(3)
        elapsed = time.monotonic() - before
        idle.append(round((cpu_ticks(pid) - start) / tick_frequency / elapsed * 100, 2))

    latencies = []
    for _ in range(16):
        before = pixels(window, 275, 223, 480, 30)
        started = time.monotonic()
        x11.button(x11.display, 5, 1, 0)
        x11.button(x11.display, 5, 0, 0)
        x11.sync(x11.display, 0)
        while pixels(window, 275, 223, 480, 30) == before:
            if time.monotonic() - started >= 1.5:
                raise AssertionError("A wheel detent did not repaint the 100,000-file listing")
            time.sleep(0.004)
        latencies.append(round((time.monotonic() - started) * 1000, 2))
        time.sleep(0.16)
    return {
        "entries": 100_000,
        "idleDesktopCpuPercent": idle,
        "wheelFirstPixelMs": latencies,
        "wheelMedianMs": round(statistics.median(latencies), 2),
    }


def stop(app):
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(app.pid, sig)
        except ProcessLookupError:
            return
        try:
            app.wait(timeout=3)
        except subprocess.TimeoutExpired:
            continue
        return


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--reduced", action="store_true")
    parser.add_argument("--system-reduced", action="store_true")
    parser.add_argument("--dialog-components", action="store_true")
    parser.add_argument("--dialog-group", choices=("all", "settings", "menus", "composer", "picture", "panels"),
                        default="all")
    parser.add_argument("--dialog-size", type=int, nargs=2, metavar=("WIDTH", "HEIGHT"))
    parser.add_argument("--performance", action="store_true")
    parser.add_argument("--menu", action="store_true")
    parser.add_argument("--clamped-menu", action="store_true",
                        help="open a file menu beside the window's right edge")
    parser.add_argument("--press", action="store_true")
    parser.add_argument("--file-manager-press", action="store_true")
    parser.add_argument("--paint-primitives", action="store_true")
    parser.add_argument("--menu-dialog", action="store_true")
    parser.add_argument("--rapid-pointer", action="store_true")
    parser.add_argument("--warm", action="store_true", help="open and close the surface once before sampling")
    args = parser.parse_args()
    if args.clamped_menu and (not args.menu or args.release):
        parser.error("--clamped-menu requires the native --menu probe")
    if args.dialog_size and not (args.dialog_components or args.press):
        parser.error("--dialog-size needs --dialog-components or --press")
    if args.dialog_group != "all" and not args.dialog_components:
        parser.error("--dialog-group needs --dialog-components")
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    assert state.is_dir() and state.parent == args.output
    if args.paint_primitives:
        result = paint_primitive_trial(args.binary.resolve(), args.output, args.reduced)
        (args.output / "paint-primitives.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps(result))
        return
    reduced = args.reduced or args.system_reduced
    flags = ["--disable-gpu"] if args.release else []
    if args.release and reduced:
        flags.append("--force-prefers-reduced-motion")
    accessibility = nullcontext()
    if (args.press or args.file_manager_press or args.menu_dialog or args.rapid_pointer
            or (args.menu and not args.release)
            or args.dialog_components or (args.system_reduced and not args.release)):
        sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "accessibility"))
        import parity as at
        if args.system_reduced:
            portal = at.PortalSettings({
                "org.gnome.desktop.interface": {
                    "enable-animations": at.GLib.Variant("b", False),
                },
            })
            accessibility = at.private_accessibility(portal.bus)
        else:
            accessibility = at.private_accessibility(at.portal_frontend())
    folder = args.output / "Fixture"
    if args.dialog_components:
        from dialog_lane import seed_components
        seed_components(at, folder, state)
    else:
        folder.mkdir()
    if args.performance:
        for index in range(100_000):
            (folder / f"Item-{index:06d}.txt").touch()
    elif not (args.press or args.file_manager_press):
        (folder / "Reference.txt").write_text("Motion fixture\n")
    if not args.release:
        preferences = state / "native-window"
        preferences.mkdir(exist_ok=True)
        (preferences / "tour-done.json").write_text("true")
        (preferences / "appearance.json").write_text(json.dumps({
            "version": 1, "mode": "dark" if args.dialog_group == "panels" else "light",
            "motion": "reduce" if args.reduced else "system",
        }))
    with accessibility, (args.output / "desktop.log").open("w") as log:
        app = subprocess.Popen(
            [args.binary.resolve(), *flags, folder], start_new_session=True,
            stdout=log, stderr=subprocess.STDOUT,
        )
        try:
            window = x11.wait_window("AmpleFile" if args.release else None, None if args.release else app.pid)
            if args.dialog_size:
                x11.move_resize(x11.display, window, 0, 0, *args.dialog_size)
            x11.front(window, resize=args.dialog_size is None)
            time.sleep(2)
            if args.release:
                x11.click(668, 457)
                x11.keys("Escape")
            if args.system_reduced and not args.release:
                def device_preference_read():
                    portal.dispatch()
                    return portal.reads
                at.eventually("the app read the system Reduce Motion preference", device_preference_read)
                time.sleep(0.2)
            x11.move(1225, 740)
            if args.dialog_components:
                from dialog_lane import capture_components
                report = capture_components(window, at, reduced, args.binary.resolve(), folder,
                                            args.dialog_group)
                (args.output / "dialog-components.json").write_text(json.dumps(report, indent=2) + "\n")
                failures = {key: value["failure"] for key, value in report.items() if "failure" in value}
                assert not failures, failures
                return
            if args.performance:
                result = profile(window, app.pid)
                (args.output / "performance.json").write_text(json.dumps(result, indent=2) + "\n")
                print(json.dumps(result))
                return
            if args.press or args.file_manager_press:
                result = button_trial(window, at, args.file_manager_press, reduced)
                (args.output / "button-frames.json").write_text(json.dumps(result, indent=2) + "\n")
                print(json.dumps(result))
                return
            if args.menu_dialog:
                result = menu_dialog_trial(window, at, reduced, args.warm)
                (args.output / "menu-dialog.json").write_text(json.dumps(result, indent=2) + "\n")
                print(json.dumps(result))
                assert bool(result["overlap"]) != reduced, result
                return
            if args.rapid_pointer:
                result = rapid_pointer_trial(window, at)
                (args.output / "rapid-pointer.json").write_text(json.dumps(result, indent=2) + "\n")
                print(json.dumps(result))
                assert all(color == result["rest"] for color in result["released"]), result
                return
            if args.menu:
                if args.release:
                    pointer = (610, 365)
                else:
                    target = at.named("Reference.txt", "table row")
                    at.activate(target)
                    at.eventually("selected Reference.txt", lambda: at.selected(target))
                    def row_bounds():
                        return tuple(target.queryComponent().getExtents(at.at.DESKTOP_COORDS))

                    panel = at.named("Show or hide the panel", "toggle button")
                    if args.clamped_menu:
                        at.activate(panel)
                        edge = x11.attributes(window).width - 20
                        def spans_window():
                            x, _, width, _ = row_bounds()
                            return x + width >= edge
                        at.eventually("file row reaches the window edge", spans_window)
                    # Keep the file selected but move focus away from its row.
                    # The active-to-inactive selection color would otherwise
                    # obscure the edge of the menu over the first file row.
                    assert panel.queryComponent().grabFocus()
                    at.eventually("the toolbar has focus", lambda: at.focused(panel))
                    x, y, width, height = row_bounds()
                    pointer = (x + (width - 8 if args.clamped_menu else min(width // 2, 100)),
                               y + height // 2)
                    time.sleep(.3)
                result = menu_trial(window, args.warm, pointer)
                evidence = {"pointer": pointer, "reduced": reduced, **result}
                (args.output / "menu-frames.json").write_text(json.dumps(evidence, indent=2) + "\n")
                assert_menu_frames(result, reduced)
                if args.clamped_menu:
                    assert result["opening"][-1]["box"][0] < -40, evidence
                for kind, samples in result.items():
                    print(f"menu {kind}: {len(samples)} paint samples")
                return
            open_settings = lambda: x11.keys("Control_L+comma", delay=0)
            if args.warm:
                open_settings()
                time.sleep(1.2)
                x11.keys("Escape", delay=0)
                time.sleep(0.45)
            opening = describe(capture(window, open_settings))
            closing = describe(capture(window, lambda: x11.keys("Escape", delay=0)))
            geometry = dialog_geometry(opening)
            (args.output / "frames.json").write_text(json.dumps({
                "width": 1280, "height": 800, "reduced": reduced,
                "opening": opening, "closing": closing, "openingGeometry": geometry,
            }, indent=2) + "\n")
            if not reduced:
                assert_dialog_entrance(geometry)
            for kind, samples in (("opening", opening), ("closing", closing)):
                if reduced:
                    assert all(
                        min(abs(sample["shadeProgress"]), abs(1. - sample["shadeProgress"])) <= 0.02
                        for sample in samples
                    ), (kind, samples)
                    # An asynchronous text paint may change pixels inside the
                    # card after the full backdrop appears. Its outer edges
                    # should already be at their resting coordinates.
                    for sample in samples:
                        if abs(1. - sample["shadeProgress"]) <= 0.02:
                            assert all(
                                abs(sample[edge][1] - samples[-1][edge][1]) <= 1
                                for edge in ("leftEdge", "rightEdge", "topEdge")
                            ), (kind, samples)
                else:
                    assert any(0.05 < sample["shadeProgress"] < 0.95 for sample in samples), (kind, samples)
                print(f"{kind}: {len(samples)} paint samples")
        finally:
            try:
                if app.poll() is None:
                    x11.keys("Control_L+q")
                    app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                pass
            finally:
                stop(app)
                if args.performance:
                    shutil.rmtree(folder)


if __name__ == "__main__":
    main()
