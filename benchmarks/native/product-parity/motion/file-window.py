#!/usr/bin/python3
"""Compare file-window motion against tagged curves using XDamage frames."""
import argparse
from contextlib import ExitStack, contextmanager
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import random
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


def capture(window, rect, action, milliseconds, dispatch, *, include_unchanged=False):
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
            if include_unchanged or frame != frames[-1][1]:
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
                 earliest_start=0, resolution=None, latest_start=None):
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

    upper = int(first_change) if latest_start is None else min(int(first_change), latest_start)
    delays = range(earliest_start, upper + 1)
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


def has_failure(report):
    return isinstance(report, dict) and (
        "failure" in report or any(has_failure(value) for value in report.values())
    )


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

    caret_rect = (caret[0] - 6, caret[1] - 6, 12, 12)
    hover = capture(window, caret_rect, lambda: x11.move(*caret), 120, dispatch)

    opening = capture(window, rect, lambda: click(*caret), 240, dispatch)
    assert 53 <= shift(opening[-1][1]) <= 60
    first_child = extent("Nested Project", "button", sidebar)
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
    from dialog_lane import assert_progress, caret_opacity
    comparison(report, "caretHover", lambda: assert_progress(
        caret_opacity(hover, caret_rect[2]), 120, EASE_OUT, args.reduced, max_rms=.10,
        distinguish_linear=True,
    ))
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
    def item_translation():
        child_x, child_y, _, child_height = first_child
        top = child_y - rect[1]
        left = max(0, child_x + 30 - rect[0])
        settled = opening[-1][1]
        ink = []
        for y in range(top + 3, top + child_height - 3):
            background = gray(settled, w, 1, y)
            ink.extend((x, y, value) for x in range(left, min(left + 130, w - 5))
                       if (value := gray(settled, w, x, y) - background) > 55)
        assert len(ink) > 30, "nested folder label missing"
        total = sum(value * value for _, _, value in ink)

        def match(image):
            def strength(offset):
                return sum(value * max(0., gray(image, w, x, y + offset)
                                       - gray(image, w, 1, y + offset))
                           for x, y, value in ink) / total
            return max((strength(offset), offset) for offset in range(-8, 3))

        points = []
        for ms, image in opening:
            strength, offset = match(image)
            if strength >= .58:
                points.append((round(ms, 2), offset))
        assert points and abs(points[-1][1]) <= 1, points
        if args.reduced:
            assert all(abs(offset) <= 1 for _, offset in points), points
            return {"samples": points, "reduced": True}

        delay = report["arrivalHeight"]["presentationDelayMs"]
        compared = [(time, offset, round(-7. * (1. - css_bezier(
            min(1., max(0., (time - delay) / 240.)), *SMOOTH)), 2))
                    for time, offset in points if time >= delay]
        assert any(offset <= -2 for _, offset, _ in compared), compared
        assert all(abs(offset - expected) <= 2. for _, offset, expected in compared), compared
        return {"samples": compared, "presentationDelayMs": delay}

    if not has_failure(report.get("arrivalHeight")):
        comparison(report, "itemTranslation", item_translation)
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


def chats_frames(window, args, dispatch):
    if args.chat_list:
        return chat_list_frames(window, args, dispatch)
    sidebar = at.named("Sidebar", "landmark")
    title = extent("Planning — Fixture", "button", sidebar)
    header = extent("Hide Chats", "button", sidebar)
    hide = center(header)
    x, y, width, height = title
    rect = (x + 35, y + 5, min(width - 42, 123), height // 2)
    caret = (header[0] + 36, hide[1] - 8, 20, 16)
    left = min(rect[0], caret[0])
    right = max(rect[0] + rect[2], caret[0] + caret[2])
    region = (left, caret[1], right - left, rect[1] + rect[3] - caret[1])

    from dialog_lane import assert_progress, caret_progress, crop_frames
    departure = capture(window, region, lambda: click(*hide), 180, dispatch, include_unchanged=True)
    closing = crop_frames(departure, region, rect)
    show = center(extent("Show Chats", "button", sidebar))
    opening = capture(window, rect, lambda: click(*show), 180, dispatch, include_unchanged=True)
    empty, full = opening[0][1], opening[-1][1]
    ink = [(i, full[i] - empty[i]) for i in range(2, len(full), 4) if full[i] - empty[i] > 50]
    assert len(ink) > 30, "sidebar Chat title missing"
    energy = sum(weight ** 2 for _, weight in ink)

    def opacity(frame):
        return sum(weight * (frame[i] - empty[i]) for i, weight in ink) / energy

    def coverage(fraction):
        return sum(weight ** 2 * max(0., min(1., height * fraction - (i // 4 // rect[2] + 5)))
                   for i, weight in ink) / energy

    def combined(block, alpha, closes):
        if closes:
            return 1. - coverage(1. - block) * (1. - alpha)
        return coverage(block) * alpha

    report = {}
    comparison(report, "caretRotation", lambda: assert_progress(
        caret_progress(crop_frames(departure, region, caret), *caret[2:]),
        180, SMOOTH, args.reduced, max_rms=.11,
    ))
    for name, frames, closes in (("collapseOpacity", closing, True), ("expandOpacity", opening, False)):
        observed = measured(frames, opacity)
        # Entrance reveals new text behind a fractional clip, which adds
        # uncertainty to its normalized opacity at the first painted edge.
        tolerance = .06 if closes else .10

        def disclosure(t):
            return combined(css_bezier(t, *SMOOTH), css_bezier(t, *EASE_OUT), closes)

        comparison(report, name, lambda: verify_curve(
            observed, 180, disclosure, args.reduced, tolerance, name,
            linear=lambda t: combined(css_bezier(t, *SMOOTH), t, closes), resolution=.055,
        ))
        if not args.reduced:
            comparison(report, name.replace("Opacity", "Height"), lambda: verify_curve(
                observed, 180, disclosure, args.reduced, tolerance, name,
                linear=lambda t: combined(t, css_bezier(t, *EASE_OUT), closes), resolution=.055,
            ))
    comparison(report, "statusWords", lambda: archived_chat_frames(window, args, dispatch, sidebar, title))
    return report


def chat_list_frames(window, args, dispatch):
    sidebar = at.named("Sidebar", "landmark")
    show = at.named("Show All", "button", sidebar)
    x, y, width, height = bounds(show)
    row_height = extent("Planning — Fixture", "button", sidebar)[3]
    growth = row_height
    rect = (x, y, width, height + growth + 4)
    frames = capture(window, rect, lambda: at.activate(show), 180, dispatch,
                     include_unchanged=True)
    less = at.named("Show Less", "button", sidebar)
    _, settled_y, _, _ = bounds(less)
    assert abs(settled_y - y - growth) <= 2, (y, settled_y, growth)

    # Locate the new button's text in each frame. Its position tracks the
    # list's height independently of the opacity of newly included rows.
    ink = [(col, row, gray(frames[-1][1], width, col, row))
           for row in range(growth, growth + height) for col in range(width)
           if gray(frames[-1][1], width, col, row) > 95]
    assert len(ink) > 20, "Show Less label did not paint"
    energy = sum(value * value for _, _, value in ink)

    def support(image, shift):
        return sum(value * gray(image, width, col, row - shift)
                   for col, row, value in ink) / energy

    track = [(0., 0)]
    for time, frame in frames[1:]:
        shift = max(range(growth + 1), key=lambda shift: support(frame, shift))
        if support(frame, shift) >= .86:
            track.append((round(time, 2), growth - shift))
    assert track[-1][1] == growth, track
    report = {}
    comparison(report, "height", lambda: verify_curve(
        track, 180, lambda t: css_bezier(t, *SMOOTH), args.reduced, .075 * growth,
        "sidebar Chat list height", resolution=2.,
    ))

    # The first new row occupies the former end of the list. Read the title
    # away from the moving button and model which ink is inside the clip.
    row_left, row_top, row_width, _ = extent("Task 6 — Fixture", "button", sidebar)
    text_left = max(row_left + 30 - x, 0)
    text_right = min(row_left + min(row_width, 106) - x, width)
    text_top = max(row_top + 4 - y, 0)
    text_bottom = min(row_top + row_height // 2 - y, rect[3])
    before, after = frames[0][1], frames[-1][1]
    title = []
    for line in range(text_top, text_bottom):
        for col in range(text_left, text_right):
            index = (line * width + col) * 4 + 2
            difference = after[index] - before[index]
            if difference > 65:
                title.append((line, index, difference))
    assert len(title) >= 20, "new sidebar Chat title did not paint"
    title_energy = sum(weight ** 2 for _, _, weight in title)

    def title_ink(image):
        return sum(weight * (image[index] - before[index])
                   for _, index, weight in title) / title_energy

    def expected_title(t, fade):
        clip = growth * css_bezier(t, *SMOOTH)
        coverage = sum(weight ** 2 * max(0., min(1., clip - line))
                       for line, _, weight in title) / title_energy
        return coverage * fade(t)

    # Exclude frames where the moving Show Less label shares the title's
    # pixel band. Height and opacity still come from the same capture.
    height_at = dict(track)
    title_frames = [frames[0], *(sample for sample in frames[1:]
                    if height_at.get(round(sample[0], 2), 0) >= text_bottom)]
    def verify_title():
        timing = {}
        if not args.reduced:
            # The list grows in the same layout that mounts the row. Anchor
            # the opacity fit to that independently observed change.
            delay = report["height"].get("presentationDelayMs")
            assert delay is not None, "the Chat list height did not establish the shared onset"
            timing = {"earliest_start": max(0, delay - 8), "latest_start": delay + 8}
        return verify_curve(
            measured(title_frames, title_ink), 180, lambda t: expected_title(t, lambda u: css_bezier(u, *EASE_OUT)),
            args.reduced, .10, "new sidebar Chat title", linear=lambda t: expected_title(t, lambda u: u),
            resolution=.05, **timing,
        )

    comparison(report, "rowEntrance", verify_title)
    return report


def archived_chat_frames(window, args, dispatch, sidebar, title):
    at.activate(at.named("Filter Chats", "button", sidebar))
    menu = at.named("Filter Chats", "menu")
    at.activate(at.named("Show Archived", "check menu item", menu))
    x, y, width, height = title
    rect = (x + 35, y + height // 2, min(width - 54, 103), height // 2)

    def action(label):
        at.activate(at.named("Actions for Planning in Fixture", "button", sidebar))
        menu = at.named("Actions for Planning in Fixture", "menu")
        return at.named(label, "menu item", menu)

    archive = action("Archive")
    appeared = capture(window, rect, lambda: at.activate(archive), 1600, dispatch)
    at.named("Planning — Fixture · Archived", "button", sidebar)
    restore = action("Restore to Active")
    departed = capture(window, rect, lambda: at.activate(restore), 1600, dispatch)
    at.named("Planning — Fixture", "button", sidebar)
    before, after = appeared[0][1], appeared[-1][1]
    # Use only pixels occupied by the new status text. The folder text shifts
    # sideways on the same row and is not part of the fade.
    ink = [(i, after[i] - before[i]) for i in range(2, len(after), 4)
           if after[i] - before[i] > 40 and (i // 4) % rect[2] < 42]
    assert len(ink) > 25, "Archived status words did not paint"
    energy = sum(weight ** 2 for _, weight in ink)

    def opacity(frame):
        return sum(weight * (frame[i] - before[i]) for i, weight in ink) / energy

    result = {}
    comparison(result, "entry", lambda: verify_curve(
        measured(appeared, opacity), 180, lambda t: css_bezier(t, *EASE_OUT),
        args.reduced, .15, "Archived status entry", resolution=.06,
    ))
    comparison(result, "exit", lambda: verify_curve(
        measured(departed, opacity), 110, lambda t: css_bezier(t, *EASE_OUT),
        args.reduced, .15, "Archived status departure", resolution=.06,
    ))
    return result


def update_frames(window, args, dispatch):
    sidebar = at.named("Sidebar", "landmark")
    update = at.named("Update Pi", "button", sidebar)
    hide = at.named("Hide Pi Update", "button", sidebar)
    hide_x, hide_y = center(bounds(hide))
    rect = (hide_x - 6, hide_y - 6, 13, 13)

    def contrast(frame):
        red = frame[2::4]
        return max(red) - min(red)

    hover = capture(window, rect, lambda: x11.move(*center(bounds(update))), 120, dispatch,
                    include_unchanged=True)
    hover = measured(hover, contrast)
    report = {}
    comparison(report, "hideReveal", lambda: verify_curve(
        hover, 120, lambda t: css_bezier(t, *EASE_OUT), args.reduced,
        .085 * abs(hover[-1][1] - hover[0][1]), "Hide Update opacity", resolution=2.,
    ))
    x11.move(800, 750)
    time.sleep(.35)
    focus = capture(window, rect, lambda: update.queryComponent().grabFocus(), 120, dispatch,
                    include_unchanged=True)
    focus = measured(focus, contrast)
    comparison(report, "neighborFocus", lambda: verify_curve(
        focus, 120, lambda t: css_bezier(t, *EASE_OUT), args.reduced,
        .085 * abs(focus[-1][1] - focus[0][1]), "Hide Update neighboring focus", resolution=2.,
    ))
    x, y, width, height = bounds(update)
    card = (x, y - 1, width, height + 12)
    departing = capture(window, card, lambda: at.activate(hide), 180, dispatch,
                        include_unchanged=True)
    assert not any(node.name == "Update Pi" for node in at.tree(sidebar))
    peak = measured(departing, lambda image: max(image[2::4]))
    # As the slot shrinks, the window clips the letters before their fade
    # reaches zero. Use the resting title to model that coverage separately.
    background = peak[-1][1]
    full = departing[0][1]
    row_stride = width * 4
    ink = [max(0., max(full[row + 2:row + row_stride:4]) - background)
           for row in range(0, len(full), row_stride)]
    brightest = max(ink)
    assert brightest > 0, "update title did not paint"
    slot_height = height + 4.  # The lower margin belongs to the shrinking slot.

    def card_opacity(height_progress, opacity_progress):
        visible = slot_height * (1. - height_progress)
        ink_left = max(value * max(0., min(1., visible - (row - 1)))
                       for row, value in enumerate(ink))
        return 1. - (1. - opacity_progress) * ink_left / brightest

    def expected(t):
        return card_opacity(css_bezier(t, *SMOOTH), css_bezier(t, *EASE_OUT))

    for name, alternative in (
        ("cardDepartureOpacity", lambda t: card_opacity(css_bezier(t, *SMOOTH), t)),
        ("cardDepartureHeight", lambda t: card_opacity(t, css_bezier(t, *EASE_OUT))),
    ):
        comparison(report, name, lambda: verify_curve(
            peak, 180, expected, args.reduced, .075 * abs(peak[-1][1] - peak[0][1]),
            name, resolution=4., linear=alternative,
        ))
    return report


def files_frames(window, args, dispatch):
    selection = (bounds(at.named("Alpha.txt", "table cell").parent) if args.release
                 else extent("Alpha.txt", "table row"))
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


def drop_frames(window, args, dispatch):
    click(*center(extent("Icons", "toggle button")))
    source = center(extent("Alpha.txt", "table cell"))
    folder = extent("Drop Here", "table cell")
    grid = extent("Fixture contents", "table")
    gx, gy, gw, gh = grid
    fx, fy, fw, fh = folder
    outside = (gx + gw // 2, gy + gh - 50)
    # Read the root edge and folder fill from the same presented frame.
    edge_y = outside[1]
    rect = (gx, fy, max(fx + 20 - gx, 6), edge_y - fy + 1)
    width = rect[2]

    def edge(frame):
        return sum(frame[(edge_y - fy) * width * 4 + x * 4]
                   - frame[(edge_y - fy) * width * 4 + x * 4 + 2] for x in range(3))

    def fill(frame):
        i = (14 * width + fx + 10 - gx) * 4
        return frame[i] - frame[i + 2]

    def begin_drag():
        x11.move(*source)
        press(1)
        x11.move(source[0] + 14, source[1])
        time.sleep(.04)
        x11.move(*outside)

    try:
        root = capture(window, rect, begin_drag, 140, dispatch, include_unchanged=True)
        tile = capture(window, rect, lambda: x11.move(*center(folder)), 140, dispatch,
                       include_unchanged=True)
    finally:
        x11.move(920, 18)
        press(0)
    root_edge = measured(root, edge)
    tile_edge = measured(tile, edge)
    target = measured(tile, fill)
    assert root_edge[-1][1] - root_edge[0][1] >= 20, root_edge
    assert abs(tile_edge[-1][1] - root_edge[0][1]) <= 5, (root_edge, tile_edge)
    # The Original palette's #0a64d6 contributes 14% of the settled folder
    # background. The probe measures the blue minus red channel.
    expected_tint = .14 * (0xd6 - 0x0a - target[0][1])
    assert abs(target[-1][1] - target[0][1] - expected_tint) <= 2., target
    report = {"rootEdge": root_edge, "edgeYieldsToFolder": tile_edge}
    # The shadow grows in thickness and opacity together. Summing the three
    # edge pixels approximates coverage times opacity, so recover progress
    # from the square root of the normalized contrast.
    resting, settled = root_edge[0][1], root_edge[-1][1]
    # The square root amplifies 8-bit color quantization near the end of
    # departure, where the raster edge is both thin and faint.
    for name, readings, tolerance in (("rootAppearance", root_edge, .05), ("rootDeparture", tile_edge, .08)):
        edge_progress = [(t, math.sqrt(max(0., (value - resting) / (settled - resting))))
                         for t, value in readings]
        comparison(report, name, lambda: verify_curve(
            edge_progress, 140, lambda t: css_bezier(t, *EASE_OUT), args.reduced,
            tolerance, name, resolution=.04,
        ))
    comparison(report, "folderFill", lambda: verify_curve(
        target, 110, lambda t: css_bezier(t, *EASE_OUT), args.reduced,
        .10 * abs(target[-1][1] - target[0][1]), "folder drop fill", resolution=1.,
    ))
    if args.reduced:
        assert all(min(abs(value - root_edge[0][1]), abs(value - root_edge[-1][1])) <= 5
                   for _, value in root_edge), root_edge
    return report


def operations_frames(window, args, dispatch, desktop, state):
    assert not args.release, "the stopped-Engine fixture is native"
    if args.determinate:
        at.pointer(at.named("Archive.bin", "table row"), "b3c")
        action = at.named("Compress “Archive.bin”", "menu item", at.named("Context Menu", "menu"))
    else:
        at.pointer(at.named("Alpha.txt", "table row"), "b3c")
        action = at.named("Duplicate", "menu item", at.named("Context Menu", "menu"))
    path_x, path_y, path_width, _ = extent("Path", "landmark")
    # This edge stays clear of the Stop command and copies' progress text.
    edge = (path_x + path_width - 6, path_y - 44, 2, 42)
    meter = (path_x + path_width - 235, path_y - 34, 218, 35)
    rect = (meter[0], edge[1], edge[0] + edge[2] - meter[0], 44)

    def edge_pixel(frame):
        return gray(frame, rect[2], edge[0] - rect[0], 23)

    with ExitStack() as stack:
        if not args.determinate:
            stack.enter_context(at.hold_desktop_engine(desktop, state))
        frames = capture(window, rect, lambda: at.activate(action), 5500 if args.determinate else 1500, dispatch)
    widths = measured(frames, edge_pixel)
    before = widths[0][1]
    if args.determinate:
        first = next(t for t, value in widths if abs(value - before) > 3.)
        # A completed archive removes the card. Qualify the entrance against
        # its settled paint while it is still showing progress.
        widths = [(t, value) for t, value in widths if t < first + 550.]
    settled = widths[-1][1]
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
    if args.determinate:
        comparison(report, "determinate", lambda: determinate_frames(band, args.reduced))
        return report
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


def determinate_frames(band, reduced):
    rows = [(t, right - left + 1) for t, left, right in band]
    # The Engine publishes progress repeatedly, with about 250 ms between
    # targets. A 120 ms CSS transition leaves a flat plateau before the next.
    # Use its painted width as the target independently of the timing fit.
    jumps = []
    run = [rows[0]]
    for point in rows[1:]:
        if point[0] - run[-1][0] > 132:
            jumps.append(run)
            run = []
        if not run or point[1] != run[-1][1]:
            run.append(point)
    jumps.append(run)
    evidence = []
    for first, last in zip(jumps, jumps[1:]):
        start, end = first[-1][1], last[-1][1]
        if end - start < (2 if reduced else 6):
            continue
        intermediate = [(t, width) for t, width in last if start < width < end]
        if reduced:
            assert not intermediate, last
            evidence.append({"startWidth": start, "endWidth": end})
            continue
        if len(intermediate) < 2:
            continue
        time_origin = last[0][0] - 100.
        trace = [(0., start)] + [(round(t - time_origin, 2), width) for t, width in last]
        try:
            result = verify_curve(trace, 120, lambda t: t, None, max(1.45, .07 * (end - start)),
                                  "determinate width", linear=lambda t: css_bezier(t, *SMOOTH),
                                  resolution=1.)
        except AssertionError:
            continue
        result["smoothMaxError"] = result.pop("linearMaxError")
        evidence.append(result)
    assert evidence, ("no determinate update with qualifying frames", rows)
    return {"updates": evidence, "reduced": bool(reduced)}


def mapped_window(owner):
    def children_of(parent):
        root, actual_parent = x11.W(), x11.W()
        children, count = ctypes.POINTER(x11.W)(), x11.U()
        x11.query(x11.display, parent, ctypes.byref(root), ctypes.byref(actual_parent),
                  ctypes.byref(children), ctypes.byref(count))
        try:
            return [children[i] for i in reversed(range(count.value)) if x11.viewable(children[i])]
        finally:
            if children:
                x11.free(children)

    for candidate in children_of(x11.root):
        # A reparenting window manager draws a frame around the actual client.
        for client in (candidate, *children_of(candidate)):
            pid = subprocess.run(["xprop", "-id", str(client), "_NET_WM_PID"],
                                 capture_output=True, text=True, check=False)
            if pid.stdout.strip().rsplit(" = ", 1)[-1] == str(owner):
                return client


def brand_frames(launch, args, dispatch):
    # Capture from before map. Waiting on the window title misses the brand
    # while the initial folder is being read.
    started = []
    begin = time.monotonic()
    desktop = launch()
    window = None
    while time.monotonic() - begin < 7.:
        dispatch()
        if window is None:
            window = mapped_window(desktop.pid)
            if window is None:
                time.sleep(.004)
                continue
            x11.raise_(x11.display, window)
            x11.focus(x11.display, window, 1, 0)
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
    assert window is not None, "the desktop's startup window did not map"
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
    report = {"positions": samples}
    comparison(report, "opacity", lambda: verify_curve(
        [(0., 0.), *alpha], 460, lambda t: css_bezier(t, *BRAND),
        None, .045, "startup lockup opacity", resolution=.025,
    ))

    def verify_rise():
        delay = report["opacity"]["presentationDelayMs"]
        positions = []
        for time, _, y in samples:
            fraction = min(1., max(0., (time - delay) / 460))
            expected = 6. * (1. - css_bezier(fraction, *BRAND))
            positions.append((time, round(y - settled_y, 3), round(expected, 3)))
        error = max(abs(actual - expected) for _, actual, expected in positions)
        assert max(expected for _, _, expected in positions) >= .25, positions
        assert error <= .22, (error, positions)
        return {"samples": positions, "maxErrorPx": round(error, 3)}

    if "failure" not in report["opacity"]:
        comparison(report, "rise", verify_rise)
    return report


@contextmanager
def startup_gate(path, payload):
    path.parent.mkdir(exist_ok=True)
    if path.exists():
        path.unlink()
    os.mkfifo(path, 0o600)
    fd = os.open(path, os.O_RDWR | os.O_NONBLOCK)
    try:
        yield
    finally:
        path.unlink(missing_ok=True)
        path.write_bytes(payload)
        os.write(fd, payload)
        os.close(fd)


def tab_frames(window, args, dispatch):
    x11.keys("Control_L+t")
    time.sleep(.65)
    if args.compact_only:
        return {"compactCloseControls": narrow_tab_close(window)}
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
    close_hover = capture(window, close_box, lambda: x11.move(close_x, add_y), 110, dispatch,
                          include_unchanged=True)

    def close_fill(frame):
        # Sample the button surface around the X glyph.
        return sum(gray(frame, 15, x, y) for x, y in ((2, 4), (2, 10), (12, 4), (12, 10))) / 4

    def tab_color(name, frames, measure):
        values = measured(frames, measure)
        comparison(report, name, lambda: verify_curve(
            values, 110, lambda t: css_bezier(t, *EASE_OUT), args.reduced,
            .055 * abs(values[-1][1] - values[0][1]), name, resolution=1.,
        ))

    tab_color("closeHover", close_hover, close_fill)
    tab_color("closeHoverInk", close_hover, lambda frame: gray(frame, 15, 7, 7))

    x11.move(1205, 740)
    time.sleep(.3)
    base = pixels(window, *rect)
    hovered = capture(window, rect, lambda: x11.move(add_x, add_y), 110, dispatch,
                      include_unchanged=True)
    tab_color("roundToolHover", hovered, lambda frame: gray(frame, rect[2], center - 9, y + 5))
    tab_color("roundToolHoverInk", hovered, lambda frame: gray(frame, rect[2], center, y))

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
    if not args.release:
        comparison(report, "compactCloseControls", lambda: narrow_tab_close(window))
    return report


def narrow_tab_close(window):
    x11.keys(*(["Control_L+t"] * 8), delay=.16)
    strip = at.named("Folder Tabs", "page tab list")

    def controls(count, minimum=0, maximum=200):
        nodes = list(at.tree(strip))
        tabs = [node for node in nodes if node.getRoleName() == "page tab"]
        close = [node for node in nodes if node.name == "Close Tab"]
        if len(tabs) == 10 and len(close) == count:
            widths = sorted(bounds(node)[2] for node in tabs)
            if all(minimum <= width <= maximum for width in widths[:-1]):
                return widths

    def check(label, count, minimum=0, maximum=200):
        try:
            return at.eventually(label, lambda: controls(count, minimum, maximum))
        except AssertionError as error:
            nodes = list(at.tree(strip))
            widths = sorted(bounds(node)[2] for node in nodes if node.getRoleName() == "page tab")
            closes = sum(node.name == "Close Tab" for node in nodes)
            raise AssertionError(f"{label}. Tab widths {widths}. Close controls {closes}.") from error

    wide = check("Close controls at wide tab widths", 10, 100)
    x11.move_resize(x11.display, window, 0, 0, 740, 800)
    x11.sync(x11.display, 0)
    narrow = check("Only the front tab has room for Close", 1)
    assert sum(width > 72 for width in narrow) == 1, narrow
    assert all(width > 72 for width in wide), wide
    x11.move_resize(x11.display, window, 0, 0, 848, 800)
    x11.sync(x11.display, 0)
    below = check("Close stays absent just below 72 px", 1, 71, 72)
    x11.move_resize(x11.display, window, 0, 0, 870, 800)
    x11.sync(x11.display, 0)
    above = check("Close appears just above 72 px", 10, 73, 76)
    x11.move_resize(x11.display, window, 0, 0, 1280, 800)
    x11.sync(x11.display, 0)
    restored = check("Close returns when the strip widens", 10, 119, 120)
    assert restored == wide, (restored, wide)
    return {"wideWidths": wide, "narrowWidths": narrow, "justBelowCutoff": below,
            "justAboveCutoff": above, "restoredWidths": restored}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    drivers = {"tabs": tab_frames, "files": files_frames, "drops": drop_frames, "sidebar": sidebar_frames,
               "chats": chats_frames, "updates": update_frames, "operations": operations_frames}
    parser.add_argument("component", choices=(*drivers, "brand"))
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--reduced", choices=("app", "system"))
    parser.add_argument("--determinate", action="store_true", help="stream a local archive instead of holding the Engine")
    parser.add_argument("--compact-only", action="store_true", help="limit the tab probe to width cutoffs")
    parser.add_argument("--chat-list", action="store_true", help="measure an expanding sidebar Chat list")
    args = parser.parse_args()
    if args.determinate and (args.component != "operations" or args.release):
        parser.error("--determinate requires the native operations probe")
    if args.compact_only and (args.component != "tabs" or args.release):
        parser.error("--compact-only requires the native tabs probe")
    if args.chat_list and (args.component != "chats" or args.release):
        parser.error("--chat-list requires the native chats probe")
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    assert state.parent == args.output
    fixture = args.output / "Fixture"
    large_startup_fixture = args.component == "brand" and os.environ.get("AMPLEFILE_BRAND_FIXTURE")
    if large_startup_fixture:
        fixture = Path(large_startup_fixture).resolve(strict=True)
        assert fixture.is_relative_to(args.output.parent) and fixture.is_dir()
    elif args.component in ("sidebar", "chats", "updates") or (args.component == "brand" and args.release):
        at.seed(fixture, state)
    else:
        fixture.mkdir()
    if args.chat_list:
        logs = fixture / ".amplefile/conversations"
        date = json.loads((logs / "conversation-planning.jsonl").read_text().splitlines()[0])["createdAt"]
        for number in range(1, 7):
            events = [
                {"id": f"task-{number}", "role": "user", "content": "Plan this task", "createdAt": date},
                {"id": f"title-{number}", "role": "system", "kind": "conversation_title",
                 "content": f"Task {number}", "createdAt": date},
            ]
            (logs / f"conversation-task-{number}.jsonl").write_text("\n".join(map(json.dumps, events)) + "\n")
    if args.component == "sidebar":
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
    if args.component == "updates":
        at.seed_update_offer(args.output)
    if args.component == "drops":
        (fixture / "Drop Here").mkdir()
    if not large_startup_fixture:
        for name in ("Alpha.txt", "Bravo.txt"):
            (fixture / name).touch()
    if args.determinate:
        random_bytes = random.Random(47)
        with (fixture / "Archive.bin").open("wb") as archive:
            # The incompressible prefix keeps the real job alive past its
            # appearance delay. The sparse middle produces a wide progress step.
            for segment in range(2):
                if segment:
                    archive.seek(128 * 1024 * 1024, os.SEEK_CUR)
                for _ in range(48):
                    archive.write(random_bytes.randbytes(1024 * 1024))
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
            return app

        try:
            if args.component == "brand":
                if large_startup_fixture:
                    report = brand_frames(launch, args, dispatch)
                elif args.release:
                    registry = state / "connected-folder-registry.json"
                    payload = registry.read_bytes()
                    with startup_gate(registry, payload):
                        report = brand_frames(launch, args, dispatch)
                else:
                    # Delay the asynchronous folder snapshot at its ordinary
                    # preferences read. A regular small folder can finish
                    # before the first frame of the startup surface.
                    key = hashlib.sha256(os.fsencode(fixture)).hexdigest()
                    gate = state / "native-window/views" / f"{key}.json"
                    (state / "native-window/windows.json").write_text(json.dumps({
                        "windows": [{"id": "primary", "bounds": [0, 0, 1280, 800]}],
                        "front": "primary",
                    }))
                    payload = b'{"mode":"List","sort":"Name","descending":false}'
                    with startup_gate(gate, payload):
                        report = brand_frames(launch, args, dispatch)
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
            assert not has_failure(report), "one or more curve comparisons failed"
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
