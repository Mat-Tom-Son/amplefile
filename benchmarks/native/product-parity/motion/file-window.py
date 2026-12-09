#!/usr/bin/python3
"""Compare file-window motion against tagged curves using XDamage frames."""
import argparse
from contextlib import ExitStack
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import time

from capture import DamageRecorder, css_bezier, pixels, stop, x11

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "accessibility"))
import parity as at  # noqa: E402

SMOOTH = ((0.2, 0.), (0., 1.))
EASE_OUT = ((0., 0.), (0.58, 1.))
EASE = ((0.25, 0.1), (0.25, 1.))
BRAND = ((0.2, 0.75), (0.2, 1.))


def capture(window, rect, action, milliseconds, dispatch):
    """Return the resting frame followed by presented damage and a settled frame."""
    recorder = DamageRecorder(window)
    try:
        before = pixels(window, *rect)
        started = time.monotonic()
        action()
        frames = [(0., before)]
        end = started + (milliseconds + 450) / 1000
        while time.monotonic() < end:
            if not recorder.next(min(end, time.monotonic() + .04)):
                dispatch()
                continue
            elapsed = (time.monotonic() - started) * 1000
            frame = pixels(window, *rect)
            if frame != frames[-1][1]:
                frames.append((elapsed, frame))
        frames.append(((time.monotonic() - started) * 1000, pixels(window, *rect)))
        return frames
    finally:
        recorder.close()


def extent(name, role, scope=None):
    return bounds(at.named(name, role, scope))


def bounds(node):
    return tuple(node.queryComponent().getExtents(at.at.DESKTOP_COORDS))


def click(x, y):
    # XTest sends mouse-down and mouse-up without the settling wait in x11.click.
    x11.motion(x11.display, 0, x, y, 0)
    x11.button(x11.display, 1, 1, 0)
    x11.button(x11.display, 1, 0, 0)
    x11.sync(x11.display, 0)


def press(held):
    x11.button(x11.display, 1, held, 0)
    x11.sync(x11.display, 0)


def gray(frame, width, x, y):
    index = (y * width + x) * 4
    return sum(frame[index:index + 3]) / 3


def plus_locator(frame, width, center, y, low, high):
    # The four arms distinguish Add from Close. Take the brightest adjacent
    # pixel in each arm so fractional layout can shift an antialiased stroke
    # between pixel centers without making it look like a different glyph.
    def strength(image, x):
        arms = []
        for delta in (-4, 4):
            arms.append(max(gray(image, width, x + cross, y + delta) for cross in (-1, 0, 1)))
            arms.append(max(gray(image, width, x + delta, y + cross) for cross in (-1, 0, 1)))
        corners = max(gray(image, width, x + dx, y + dy) for dx in (-4, 4) for dy in (-4, 4))
        return min(arms) - corners

    assert strength(frame, center) > 12., (center, y)

    def locate(image):
        return max(range(low, high + 1), key=lambda x: (strength(image, x), -abs(x - center)))
    return locate


def measured(frames, measure):
    return [(round(t, 2), round(measure(frame), 4)) for t, frame in frames]


def save_strip(output, name, frames, width, height):
    from PIL import Image, ImageDraw
    strip = Image.new("RGB", (width + 76, height * len(frames)))
    draw = ImageDraw.Draw(strip)
    for index, (elapsed, pixels) in enumerate(frames):
        y = height * index
        draw.text((2, y + 4), f"{elapsed:.1f} ms", fill="white")
        strip.paste(Image.frombytes("RGB", (width, height), pixels, "raw", "BGRX"), (76, y))
    strip.save(output / f"{name}-strip.png")


def longest_band(frame, width, y, ink, x1, x2):
    start = x1
    bands = []
    for x in range(x1, x2):
        if abs(gray(frame, width, x, y) - ink) > 4:
            if x > start:
                bands.append((x - start, start))
            start = x + 1
    return max(bands)[1] if bands else None


def verify_curve(samples, duration, curve, reduced, tolerance, label, linear=lambda t: t,
                 earliest_start=0, resolution=None):
    """Fit presentation delay, then require the tagged curve to fit the entire trace."""
    start, end = samples[0][1], samples[-1][1]
    assert abs(start - end) > 4 * tolerance, (label, samples)
    if reduced:
        assert all(min(abs(value - start), abs(value - end)) <= tolerance
                   for _, value in samples), (label, samples)
        return {"samples": samples, "reduced": True}
    resolution = tolerance if resolution is None else resolution
    assert sum(min(abs(value - start), abs(value - end)) > resolution
               for _, value in samples) >= 2, (label, samples)
    # XDamage tells when pixels were presented. Window commands, layout and
    # presentation add a nonnegative delay, common to all samples in a trace.
    first_change = next(t for t, value in samples if abs(value - start) > tolerance)

    def worst_error(delay, fn):
        return max(abs(value - (start + (end - start) *
                                fn(min(1., max(0., (t - delay) / duration)))))
                   for t, value in samples)

    delays = range(earliest_start, int(first_change) + 1)
    assert delays, (label, "pixels changed before the transition could start", samples)
    delay = min(delays, key=lambda offset: worst_error(offset, curve))
    error = worst_error(delay, curve)
    linear_error = min(worst_error(offset, linear) for offset in delays)
    assert error <= tolerance, (label, error, delay, samples)
    assert linear_error > tolerance, (label, "probe accepted linear easing", linear_error, samples)
    return {"samples": samples, "durationMs": duration, "presentationDelayMs": delay,
            "maxError": round(error, 3), "linearMaxError": round(linear_error, 3)}


def comparison(report, name, verify):
    try:
        report[name] = verify()
    except AssertionError as error:
        report[name] = {"failure": str(error)}


def center(bounds):
    x, y, w, h = bounds
    return x + w // 2, y + h // 2


def sidebar_frames(window, args, dispatch):
    sidebar = at.named("Sidebar", "landmark")
    endpoint = extent("File System", "button", sidebar)
    x, y, w, height = endpoint
    caret = center(extent("Show Connected Folders inside Fixture", "button", sidebar))
    # The first twelve text columns help identify the same anchor row even
    # while a departing copy of the child is still painted above it.
    top = caret[1] - 13
    row_y = y - top
    rect = (x - 3, top, w + 3, y + height + 76 - top)
    w = rect[2]
    start = pixels(window, *rect)
    offsets = [(col, row) for col in range(12, min(w - 2, 122), 3)
               for row in range(row_y + 2, row_y + height - 2, 2)]
    template = [gray(start, w, col, row) for col, row in offsets]
    assert max(template) - min(template) >= 35

    def shift(frame):
        def error(delta):
            return sum(abs(gray(frame, w, col, row + delta) - value)
                       for (col, row), value in zip(offsets, template))
        return min(range(-3, 65), key=error)

    opening = capture(window, rect, lambda: click(*caret), 240, dispatch)
    assert 53 <= shift(opening[-1][1]) <= 60
    extent("Nested Project", "button", sidebar)
    extent("Nested Tasks", "button", sidebar)
    closing = capture(window, rect, lambda: click(*caret), 180, dispatch)
    assert abs(shift(closing[-1][1])) <= 1
    at.eventually("departing child no longer in the accessibility tree", lambda:
                  not any(node.name == "Nested Project" for node in at.tree(sidebar)))
    arrival = measured(opening, shift)
    def verify_arrival():
        if args.reduced == "app":
            row_height = arrival[-1][1] / 2
            assert all(abs(position - round(position / row_height) * row_height) <= 2
                       for _, position in arrival), arrival
            steps = [t for t, position in arrival if abs(position - row_height) <= 2]
            assert steps, ("no painted frame between staggered rows", arrival)
            second = next(t for t, position in arrival if abs(position - 2 * row_height) <= 2)
            assert 8. <= second - steps[0] <= 56., arrival
            return {"samples": arrival, "staggerMsObserved": round(second - steps[0], 2)}

        def staggered(t):
            elapsed = t * 208
            return sum(css_bezier(max(0., min(1., (elapsed - delay) / 180)), *SMOOTH)
                       for delay in (0, 28)) / 2

        return verify_curve(
            arrival, 208, staggered, args.reduced, 6., "nested folder arrival height", resolution=1.5,
        )

    report = {}
    comparison(report, "arrivalHeight", verify_arrival)
    comparison(report, "departureHeight", lambda: verify_curve(
        measured(closing, shift), 180, lambda t: css_bezier(t, *SMOOTH),
        args.reduced, 6., "nested folder departure height", resolution=1.5,
    ))
    arrow_x, arrow_y = caret[0] - rect[0], caret[1] - rect[1]

    def horizontalness(frame):
        def pixel(col, row):
            return gray(frame, w, col, row)
        background = pixel(max(0, arrow_x - 8), arrow_y)
        weights = [(col, row, max(0., pixel(arrow_x + col, arrow_y + row) - background - 8))
                   for col in range(-5, 6) for row in range(-5, 6)]
        fill = sum(weight for _, _, weight in weights)
        assert fill > 0, "caret glyph absent"
        origin_x = sum(col * weight for col, _, weight in weights) / fill
        origin_y = sum(row * weight for _, row, weight in weights) / fill
        axis = sum(weight * ((col - origin_x) ** 2 - (row - origin_y) ** 2)
                   for col, row, weight in weights)
        slope = sum(weight * 2. * (col - origin_x) * (row - origin_y)
                    for col, row, weight in weights)
        return 0.5 * (1. + axis / math.hypot(axis, slope))

    def projection(t):
        return 0.5 * (1. - math.cos(math.pi * t))

    comparison(report, "caretRotation", lambda: verify_curve(
        measured(opening, horizontalness), 220, lambda t: projection(css_bezier(t, *SMOOTH)),
        args.reduced, .18, "folder caret rotation", linear=projection,
    ))
    comparison(report, "divider", lambda: divider_frames(window, args, dispatch))
    return report


def divider_frames(window, args, dispatch):
    x, y, width, height = extent("Resize the sidebar", "separator")
    x, y = x + width // 2, y + height // 2
    rect = (x - 3, y, 7, 30)
    x11.move(x, y)
    time.sleep(.2)

    try:
        frames = capture(window, rect, lambda: press(1), 120, dispatch)
    finally:
        press(0)

    def accent(frame):
        return max(sum(frame[i] - frame[i + 2] for i in
                       range(col * 4, len(frame), 7 * 4)) / 30. for col in range(7))

    track = measured(frames, accent)
    return verify_curve(track, 120, lambda t: css_bezier(t, *EASE), args.reduced,
                        0.0625 * abs(track[-1][1] - track[0][1]), "sidebar divider opacity")


def files_frames(window, args, dispatch):
    selection = (bounds(at.named("Alpha.txt", "table cell").parent) if args.release
                 else extent("Alpha.txt", "list item"))
    x, y, w, h = selection
    pointer = (x + min(210, w // 2), y + h // 2)
    rect = (*pointer, 10, 3)

    def light(frame):
        return sum(frame[i] for i in range(len(frame)) if i % 4 != 3) / 90

    hover = measured(capture(window, rect, lambda: x11.move(pointer[0], y + h - 2), 110, dispatch), light)
    try:
        pressed = measured(capture(window, rect, lambda: press(1), 110, dispatch), light)
    finally:
        x11.move(pointer[0], y + h + 1)
        press(0)
        x11.move(pointer[0], pointer[1] + 55)
        time.sleep(.26)
    selection = capture(window, rect, lambda: click(*pointer), 110, dispatch)
    selection = measured(selection, light)
    assert all(abs(value - hover[0][1]) <= 1 for _, value in (*hover, *pressed)), (hover, pressed)
    assert abs(selection[0][1] - hover[0][1]) <= 1, (selection, hover)
    result = {"listHover": {"samples": hover, "stable": True},
              "listPress": {"samples": pressed, "stable": True}}
    comparison(result, "listSelection", lambda: verify_curve(
        selection, 110, lambda t: css_bezier(t, *EASE_OUT), args.reduced,
        0.045 * abs(selection[-1][1] - selection[0][1]), "list selection fill",
    ))
    x11.click(pointer[0], pointer[1] + 75)
    icons = center(extent("Icons", "toggle button"))
    content = (x, y - 33, 103, 110)
    settle = capture(window, content, lambda: click(*icons), 220, dispatch)
    width = content[2]
    before, after = settle[0][1], settle[-1][1]
    # Sample the new icon's interior and discard anything already painted in
    # List view. Match both its vertical offset and contrast in the same frame.
    reference = []
    background = gray(after, width, 2, 75)
    for py in range(12, 81):
        for px in range(16, 86):
            ink = gray(after, width, px, py)
            if abs(gray(before, width, px, py) - background) < 5 and ink - background > 55:
                reference.append((px, py, ink - background))
    assert len(reference) >= 40, ("new icon did not paint", len(reference))
    norm = sum(intensity ** 2 for _, _, intensity in reference)

    def readability(frame):
        def fit(shift):
            observed = [gray(frame, width, px, py + shift) - background for px, py, _ in reference]
            contrast = sum(pixel * intensity for pixel, (_, _, intensity) in zip(observed, reference)) / norm
            error = sum((pixel - contrast * intensity) ** 2
                        for pixel, (_, _, intensity) in zip(observed, reference))
            return error, contrast, shift
        _, contrast, shift = min(fit(shift) for shift in range(4))
        return contrast, shift

    samples = [(round(t, 2), round(contrast, 4), shift)
               for t, frame in settle for contrast, shift in [readability(frame)]]
    progress = [(t, contrast) for t, contrast, _ in samples]
    def verify_settle():
        motion = verify_curve(
            progress, 220, lambda t: 0.25 + 0.75 * css_bezier(t, *SMOOTH) if t > 0. else 0.,
            args.reduced, 0.14, "list-to-icons settle alpha",
            linear=lambda t: 0.25 + 0.75 * t if t > 0. else 0.,
        )
        for _, contrast, shift in samples:
            if .35 < contrast < .91:
                predicted = 3. * (1. - contrast) / .75
                assert abs(shift - predicted) <= 1.3, samples
        motion["positions"] = samples
        return motion

    comparison(result, "listToIconsSettle", verify_settle)
    return result


def operations_frames(window, args, dispatch, desktop, state):
    assert not args.release, "the stopped-Engine fixture is native"
    at.pointer(at.named("Alpha.txt", "list item"), "b3c")
    duplicate = at.named("Duplicate", "menu item", at.named("Context Menu", "menu"))
    path_x, path_y, path_width, _ = extent("Path", "landmark")
    # This edge stays clear of the Stop command and copies' progress text.
    edge = (path_x + path_width - 6, path_y - 44, 2, 42)
    meter = (path_x + path_width - 235, path_y - 34, 218, 35)
    rect = (meter[0], edge[1], edge[0] + edge[2] - meter[0], 44)

    def edge_pixel(frame):
        return gray(frame, rect[2], edge[0] - rect[0], 23)

    with at.hold_desktop_engine(desktop, state):
        frames = capture(window, rect, lambda: at.activate(duplicate), 1500, dispatch)
    widths = measured(frames, edge_pixel)
    settled = widths[-1][1]
    before = widths[0][1]
    assert abs(settled - before) > 3, widths
    report = {}
    comparison(report, "entry", lambda: verify_curve(
        widths, 180, lambda t: css_bezier(t, *SMOOTH), args.reduced,
        abs(settled - before) * .12, "file operation card opacity",
        earliest_start=600,
    ))

    def accent_pixels(frame):
        # The only saturated blue at the height of the operation card is the
        # moving band. Read each sweep in the same root-window coordinate space.
        stride = rect[2]
        colors = []
        for y in range(8, 38):
            row = []
            for x in range(0, meter[2]):
                i = (y * stride + x) * 4
                blue, green, red = frame[i:i+3]
                if blue - red >= 38 and green - red >= 12:
                    row.append(x)
            if row:
                colors.append(row)
        return max(colors, key=len, default=[])

    band = [(round(t, 2), min(p), max(p)) for t, frame in frames if (p := accent_pixels(frame))]
    assert band, "operation meter never painted"
    report["band"] = band
    if args.reduced:
        assert len({(left, right) for _, left, right in band[-3:]}) == 1, band
        return report
    track_start = min(left for _, left, _ in band)
    track_end = max(right for _, _, right in band)
    assert 67 <= track_end - track_start <= 74, band
    track = track_end - track_start + 1
    # Only frames with the full band inside the track have both ends visible.
    internal = [(t, left) for t, left, right in band if right - left >= 18
                and left > track_start + 2 and right < track_end - 2]
    assert len(internal) >= 4, band
    colors_at = report["entry"].get("presentationDelayMs")

    def errors(fn, delay):
        return max(abs((left - track_start) / track -
                       (-.3 + 1.3 * fn(((t - delay) / 1200) % 1)))
                   for t, left in internal)

    first = int(next(t for t, value in widths if abs(value - before) > .75))
    delays = (range(colors_at - 30, colors_at + 31) if colors_at is not None
              else range(600, first + 1))
    motion_error = min(errors(lambda t: css_bezier(t, (.42, 0.), (.58, 1.)), d) for d in delays)
    linear_error = min(errors(lambda t: t, d) for d in delays)
    report["sweep"] = {"maxPositionError": motion_error, "linearMaxPositionError": linear_error}
    if not (motion_error <= .08 < linear_error):
        report["sweep"]["failure"] = "The sweep trace did not distinguish the tagged curve."
    return report


def brand_frames(launch, args, dispatch):
    # Capture from before map. Waiting on the window title misses the brand
    # while the initial folder is being read.
    started = []
    begin = time.monotonic()
    launch()
    window = None
    while time.monotonic() - begin < 3.:
        dispatch()
        if window is None:
            window = next((win for win, title in x11.windows()
                           if not args.release or "AmpleFile" in title), None)
            if window is None:
                time.sleep(.008)
                continue
            x11.move_resize(x11.display, window, 0, 0, 1280, 800)
            x11.raise_(x11.display, window)
            x11.focus(x11.display, window, 1, 0)
            expose = x11.api(x11.L, "XClearArea", x11.I, x11.P, x11.W,
                              x11.I, x11.I, x11.U, x11.U, x11.I)
            expose(x11.display, window, 0, 0, 0, 0, 1)
            x11.sync(x11.display, 0)
            bounds = x11.attributes(window)
            rect = (bounds.width // 2 - 118, bounds.height // 2 - 46, 240, 106)
        image = pixels(window, *rect)
        if not started or image != started[-1][1]:
            started.append(((time.monotonic() - begin) * 1000, image))
        time.sleep(.008)
    samples = []
    for t, frame in started:
        gold = []
        for index in range(0, len(frame), 4):
            blue, green, red = frame[index:index + 3]
            if red - blue > 20 and red >= green > blue:
                gold.append((index // 4 // rect[2], red - blue))
        if len(gold) >= 40:
            strength = max(color for _, color in gold)
            center_y = sum(row * color for row, color in gold) / sum(color for _, color in gold)
            samples.append((round(t, 2), strength, round(center_y, 3)))
    if not samples and window is not None:
        subprocess.run(["import", "-window", str(window), str(args.output / "brand-diagnostic.png")],
                       timeout=4, check=False)
    assert samples, "no startup lockup pixels"
    settled_ink = samples[-1][1]
    # The final logo frame must reach the declared gold artwork. Estimate
    # opacity with the same gold fill rather than including text anti-aliasing.
    assert settled_ink >= 100, samples
    if args.reduced:
        assert max(tint for _, tint, _ in samples) - min(tint for _, tint, _ in samples) <= 3, samples
        assert max(y for _, _, y in samples) - min(y for _, _, y in samples) <= 1., samples
        return {"samples": samples, "stable": True}
    settled_y = samples[-1][2]
    alpha = [(t, tint / settled_ink) for t, tint, _ in samples]
    # Before map the lockup is absent. The startup surface can leave as
    # soon as the ordinary folder reads finish.
    evidence = verify_curve(
        [(0., 0.), *alpha], 460, lambda t: css_bezier(t, *BRAND),
        None, .16, "startup lockup opacity",
    )
    for _, tint, y in samples:
        if .25 < tint / settled_ink < .90:
            assert abs(y - settled_y - 6. * (1. - tint / settled_ink)) < 1.5, samples
    evidence["positions"] = samples
    return evidence


def tab_frames(window, args, dispatch):
    x11.keys("Control_L+t")
    time.sleep(.65)
    if args.release:
        add_x, add_y = 658, 115
        left, top = 228, 103
    else:
        x, y, w, h = extent("New Tab", "button")
        add_x, add_y = x + w // 2, y + h // 2
        left, top = 0, add_y - 12
    # Native and released bars live at different points in the window. Keep
    # all pixel measurements relative to each measured strip/control.
    rect = (left, top, 1280 - left, 25)
    template = pixels(window, *rect)
    center, y = add_x - left, add_y - top
    locate_add = plus_locator(template, rect[2], center, y, center - 6, center + 204)
    samples = capture(window, rect, lambda: x11.keys("Control_L+t", delay=0), 180, dispatch)
    opened = measured(samples, locate_add)
    assert abs((opened[-1][1] - opened[0][1]) - 202.) <= 3, opened
    samples = capture(window, rect, lambda: x11.keys("Control_L+w", delay=0), 170, dispatch)
    closed = measured(samples, locate_add)
    assert abs((closed[0][1] - closed[-1][1]) - 202.) <= 3, closed
    if os.environ.get("AMPLEFILE_MOTION_DEBUG_STRIP"):
        save_strip(args.output, "tab-close", samples, rect[2], rect[3])
    report = {}
    comparison(report, "open", lambda: verify_curve(
        opened, 180, lambda t: css_bezier(t, *SMOOTH), args.reduced, 22., "open", resolution=4.,
    ))
    comparison(report, "close", lambda: verify_curve(
        closed, 170, lambda t: css_bezier(t, *SMOOTH), args.reduced, 22., "close", resolution=4.,
    ))
    ink = gray(samples[-1][1], rect[2], center - 90, y + 8)
    samples = capture(window, rect, lambda: x11.keys("Control_L+Tab", delay=0), 180, dispatch)
    travel = [(round(t, 2), x) for t, frame in samples
              if (x := longest_band(frame, rect[2], y + 8, ink, 3, center - 16)) is not None]
    assert len(travel) == len(samples), ("selection frame disappeared", travel)
    assert abs(abs(travel[-1][1] - travel[0][1]) - 202.) <= 3, travel
    comparison(report, "selection", lambda: verify_curve(
        travel, 180, lambda t: css_bezier(t, *SMOOTH), args.reduced, 22., "selection", resolution=4.,
    ))

    close_x = add_x - 34
    close_box = (close_x - 7, add_y - 7, 15, 15)
    reveal = capture(window, close_box, lambda: x11.move(close_x - 42, add_y), 110, dispatch)
    contrast = measured(reveal, lambda frame: max(frame[::4]) - min(frame[::4]))
    assert contrast[0][1] <= 6 and contrast[-1][1] >= 25, contrast
    assert all(value <= 6 or value >= 25 for _, value in contrast), contrast
    report["closeReveal"] = {"samples": contrast, "stableEndpoints": True}

    x11.move(1205, 740)
    time.sleep(.3)
    base = pixels(window, *rect)
    x11.move(add_x, add_y)
    time.sleep(.28)

    down = capture(window, rect, lambda: press(1), 160, dispatch)
    # Keep release outside the control so Add does not create yet another tab.
    x11.move(add_x, add_y + 26)
    press(0)
    def diameter(frame):
        # Press can also focus the native control. Measure its boundary,
        # where focus ink changes color without changing the scale.
        return sum(
            abs(gray(frame, rect[2], x, row) - gray(base, rect[2], x, row)) > 9
            for x in range(center - 14, center + 15)
            for row in range(y - 6, y + 7)
        ) / 13

    span = measured(down, diameter)
    assert 0.90 <= span[-1][1] / span[0][1] <= 0.98, span
    # styles.css:7282 wins over .fm-round-tool's transition list. The
    # :active scale still applies and must already be settled on first paint.
    assert all(abs(value - span[-1][1]) <= 0.6 for _, value in span[1:]), span
    report["roundToolPress"] = {"samples": span, "spanRatio": round(span[-1][1] / span[0][1], 4)}

    first = int(travel[-1][1] + left + 90)
    second = first + 252
    x11.move(first, add_y)
    x11.button(x11.display, 1, 1, 0)
    x11.sync(x11.display, 0)
    for x in range(first + 12, second, 12):
        x11.move(x, add_y)
        time.sleep(.023)
    x11.move(second, add_y)
    time.sleep(.10)
    reordered = capture(window, rect, lambda: press(0), 180, dispatch)
    positions = [(0., travel[-1][1])]
    positions.extend((round(t, 2), x) for t, frame in reordered[1:]
                     if (x := longest_band(frame, rect[2], y + 8, ink, 3, center - 16)) is not None)
    def verify_reorder():
        assert len(positions) >= 2, positions
        assert abs(positions[-1][1] - positions[0][1] - 202.) <= 3, positions
        assert all(min(abs(value - positions[0][1]), abs(value - positions[-1][1])) <= 3
                   for _, value in positions), positions
        return {"samples": positions, "stableEndpoints": True}

    comparison(report, "reorder", verify_reorder)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    drivers = {"tabs": tab_frames, "files": files_frames,
               "sidebar": sidebar_frames, "operations": operations_frames}
    parser.add_argument("component", choices=(*drivers, "brand"))
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--reduced", choices=("app", "system"))
    args = parser.parse_args()
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    assert state.parent == args.output
    fixture = args.output / "Fixture"
    if args.component == "sidebar":
        at.seed(fixture, state)
        registry = state / "connected-folder-registry.json"
        folders = json.loads(registry.read_text())
        parent = folders["connectedFolders"][0]
        for number, name in enumerate(("Nested Project", "Nested Tasks"), 2):
            nested = fixture / name
            (nested / ".amplefile").mkdir(parents=True)
            child = dict(parent, id=f"space-{number:016x}", name=name,
                         connectedFolderRoot=str(nested))
            folders["connectedFolders"].append(child)
            (nested / ".amplefile/connected-folder.json").write_text(json.dumps({
                key: value for key, value in child.items()
                if key not in ("connectedFolderRoot", "location")
            }))
        registry.write_text(json.dumps(folders))
    else:
        fixture.mkdir()
    for name in ("Alpha.txt", "Bravo.txt"):
        (fixture / name).touch()
    flags = []
    with ExitStack() as stack:
        dispatch = lambda: None
        if args.release:
            assert args.reduced != "app", "Use the portal/media test for the installed tag"
            flags.append("--disable-gpu")
            if args.reduced:
                flags.append("--force-prefers-reduced-motion")
            if args.component not in ("tabs", "brand"):
                flags.append("--force-renderer-accessibility")
                stack.enter_context(at.private_accessibility(at.portal_frontend()))
        else:
            settings = state / "native-window"
            settings.mkdir(exist_ok=True)
            (settings / "tour-done.json").write_text("true")
            (settings / "appearance.json").write_text(json.dumps({
                "version": 1, "mode": "dark", "motion": "reduce" if args.reduced == "app" else "system",
            }))
            bus = at.portal_frontend()
            portal = at.PortalSettings({
                "org.freedesktop.appearance": {"color-scheme": at.GLib.Variant("u", 1)},
                "org.gnome.desktop.interface": {
                    "enable-animations": at.GLib.Variant("b", args.reduced != "system"),
                },
            }, bus)
            dispatch = portal.dispatch
            stack.enter_context(at.private_accessibility(bus))
        log = stack.enter_context((args.output / "desktop.log").open("w"))
        app = None
        window = None

        def launch():
            nonlocal app
            app = subprocess.Popen([args.binary, *flags, fixture], start_new_session=True,
                                   stdout=log, stderr=subprocess.STDOUT)

        try:
            if args.component == "brand":
                if args.release:
                    report = brand_frames(launch, args, dispatch)
                else:
                    # Delay the asynchronous folder snapshot at its ordinary
                    # preferences read. A regular small folder can finish
                    # before the first frame of the startup surface.
                    key = hashlib.sha256(os.fsencode(fixture)).hexdigest()
                    gate = state / "native-window/views" / f"{key}.json"
                    gate.parent.mkdir()
                    os.mkfifo(gate, 0o600)
                    fd = os.open(gate, os.O_RDWR | os.O_NONBLOCK)
                    try:
                        report = brand_frames(launch, args, dispatch)
                    finally:
                        payload = b'{"mode":"List","sort":"Name","descending":false}'
                        gate.unlink()
                        gate.write_bytes(payload)
                        os.write(fd, payload)
                        os.close(fd)
            else:
                launch()
                window = x11.wait_window("AmpleFile" if args.release else None,
                                         None if args.release else app.pid)
                x11.front(window, resize=True)
                for _ in range(40):
                    dispatch()
                    time.sleep(.05)
                if args.release:
                    x11.click(668, 457)
                    x11.keys("Escape")
                x11.move(1205, 740)
                driver = drivers[args.component]
                report = (driver(window, args, dispatch, app, state) if args.component == "operations"
                          else driver(window, args, dispatch))
            print(json.dumps(report, indent=2))
            (args.output / f"{args.component}.json").write_text(json.dumps(report, indent=2) + "\n")
            assert not any(isinstance(effect, dict) and "failure" in effect
                           for effect in report.values()), "one or more curve comparisons failed"
        except Exception:
            if window is not None:
                subprocess.run(["import", "-window", str(window), str(args.output / "diagnostic.png")],
                               timeout=4, check=False)
            raise
        finally:
            try:
                if app is not None and app.poll() is None:
                    x11.keys("Control_L+q", delay=0)
                    app.wait(timeout=6)
            except subprocess.TimeoutExpired:
                pass
            finally:
                if app is not None:
                    stop(app)


if __name__ == "__main__":
    main()
