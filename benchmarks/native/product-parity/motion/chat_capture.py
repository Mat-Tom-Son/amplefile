#!/usr/bin/python3
"""Assert Chat motion against sampled paint in a private native window."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import time
import uuid

from PIL import Image, ImageChops, ImageStat

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "accessibility"))
import parity as a11y
from capture import DamageRecorder, css_bezier, pixels, x11

SMOOTH = ((.2, 0), (0, 1))
EASE_OUT = ((0, 0), (.58, 1))
EASE = ((.25, .1), (.25, 1))
DATE = "2026-01-01T00:00:00Z"


def eased(t, control):
    if callable(control):
        return control(t)
    return css_bezier(max(0., min(1., t)), *control)


def image(window, area):
    x, y, width, height = area
    return Image.frombytes("RGB", (width, height), pixels(window, *area), "raw", "BGRX")


def frames(window, area, action, length=.75, asynchronous=False):
    before = image(window, area)
    recorder = DamageRecorder(window)
    pool = ThreadPoolExecutor(max_workers=1) if asynchronous else None
    try:
        start = time.monotonic()
        if pool is None:
            action()
        else:
            pending = pool.submit(action)
        captures = [(0., before)]
        while recorder.next(start + length):
            issued = time.monotonic()
            frame = image(window, area)
            at = ((issued + time.monotonic()) / 2. - start) * 1000
            if ImageChops.difference(frame, captures[-1][1]).getbbox():
                captures.append((at, frame))
        if pool is not None:
            pending.result(timeout=3)
        return captures
    finally:
        recorder.close()
        if pool is not None:
            pool.shutdown(wait=False)


def mass(im):
    return ImageStat.Stat(im.convert("L")).sum[0]


def local(node, area, padding=0):
    x, y, width, height = node.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    return (max(0, x - area[0] - padding), max(0, y - area[1] - padding),
            min(area[2], x + width - area[0] + padding),
            min(area[3], y + height - area[1] + padding))


def shift_and_opacity(template, image, background, maximum):
    # Evaluate the actual ink's alignment, then measure its fractional paint.
    # The template uses the settled render of this exact font, background and DPI.
    image_ground = Image.new("RGB", image.size, image.getpixel((0, 0)))
    signal = ImageChops.difference(image, image_ground).convert("L")
    target = ImageChops.difference(template, background).convert("L")
    reference = mass(target)
    assert reference > 1000, reference
    mask = target.point(lambda value: 255 if value > 22 else 0)
    possible = []
    for distance in range(maximum + 1):
        shifted = ImageChops.offset(mask, 0, distance)
        matching = mass(ImageChops.multiply(signal, shifted))
        possible.append((matching, distance))
    score, dy = max(possible)
    expected = mass(ImageChops.multiply(target, mask))
    return min(1., score / expected), dy


def check_curve(name, readings, duration, curve, reduced, delay=0., travel=None, extent=(.07, .94)):
    if reduced:
        assert all(v[1] < .05 or v[1] > .95 for v in readings), (name, readings)
        assert readings[-1][1] > .95, (name, readings)
        return
    intermediate = [v for v in readings if extent[0] < v[1] < extent[1]]
    assert len(intermediate) >= 2, (name, "missing intermediate frames", readings)
    # Frame submission and XDamage delivery have separate clocks. Find the
    # nearest start within one refresh of the first painted change, then
    # assert all intermediate samples and the painted endpoint.
    start = intermediate[0][0] - delay
    times = range(round(start - 55), round(start + 2))
    error, origin = min(
        (sum(abs(alpha - eased((at - offset - delay) / duration, curve))
             for at, alpha, *_ in intermediate) / len(intermediate), offset)
        for offset in times
    )
    assert error < .12, (name, "curve", error, origin, readings)
    assert max(abs(alpha - eased((at - origin - delay) / duration, curve))
               for at, alpha, *_ in intermediate) < .23, (name, "curve outlier", origin, readings)
    if travel is not None:
        for _, alpha, dy in intermediate:
            assert abs(dy - travel * (1. - alpha)) <= 2, (name, "position", alpha, dy, readings)
    assert readings[-1][1] > .95, (name, "endpoint", readings)


def row_samples(sequence, box, distance):
    final = sequence[-1][1].crop(box)
    mask = Image.new("RGB", final.size, final.getpixel((0, 0)))
    return [[round(at, 2), round(alpha, 3), dy]
            for at, frame in sequence[1:]
            for alpha, dy in [shift_and_opacity(final, frame.crop(box), mask, distance)]]


def after_mount(readings):
    # The eventual label's rectangle can contain other ink before its first
    # paint. A fully transparent frame separates that ink from this entrance.
    invisible = [i for i, (_, opacity, _) in enumerate(readings) if opacity < .05]
    return readings[invisible[-1]:] if invisible else readings


def progress_samples(sequence, box, minimum=1000):
    first, last = sequence[0][1].crop(box), sequence[-1][1].crop(box)
    total = mass(ImageChops.difference(first, last))
    assert total > minimum, total
    return [[round(at, 2), round(min(1., mass(
        ImageChops.difference(first, frame.crop(box))) / total), 3)] for at, frame in sequence[1:]]


def outgoing_ink(sequence):
    first, last = sequence[0][1], sequence[-1][1]
    ground = max(last.getcolors(maxcolors=last.width * last.height))[1]
    ink = [(x, y) for y in range(last.height) for x in range(last.width)
           if last.getpixel((x, y)) == ground
           and sum(abs(a - b) for a, b in zip(first.getpixel((x, y)), ground)) > 90]
    assert len(ink) > 20, "could not isolate the outgoing glyphs"

    def strength(frame):
        return sum(sum(abs(a - b) for a, b in zip(frame.getpixel(position), ground)) for position in ink)

    initial = strength(first)
    return [[round(at, 2), round(max(0., 1. - strength(frame) / initial), 3)]
            for at, frame in sequence[1:]]


def write_chat(folder, name, rows):
    log = folder / ".amplefile" / "conversations" / f"conversation-{name.lower()}.jsonl"
    rows.append({"id": f"{name}-title", "role": "system", "kind": "conversation_title", "content": name})
    log.write_text("".join(json.dumps(dict(row, createdAt=DATE)) + "\n" for row in rows))


def moving_row(sequence, first, last):
    x, y, right, bottom = last
    anchor = sequence[-1][1].crop(last)
    distance = y - first[1]
    assert abs(distance) >= 15, (first, last)
    search = range(min(y, first[1]) - 2, max(y, first[1]) + 3)
    return [[round(at, 2), round((position - first[1]) / distance, 3)]
            for at, frame in sequence[1:]
            for position in [min(search, key=lambda top: mass(ImageChops.difference(
                anchor, frame.crop((x, top, right, top + bottom - y)))))]]


def chevron_samples(sequence, control):
    x, y, right, bottom = control
    box = (x, y, min(x + 32, right), bottom)
    first, final = (sequence[index][1].crop(box) for index in (0, -1))
    changed = ImageChops.difference(first, final).convert("L").point(lambda v: 0 if v < 20 else 255).getbbox()
    assert changed, "the Work Steps chevron did not rotate"
    a, b, c, d = changed
    assert c - a < 18 and d - b < 18, changed
    crop = (x + a - 2, y + b - 2, x + c + 2, y + d + 2)
    def direction(frame):
        patch = frame.crop(crop).convert("L")
        ground = max(patch.getcolors())[1]
        weights = [(x, y, abs(ground - patch.getpixel((x, y))))
                   for x in range(patch.width) for y in range(patch.height)]
        total = sum(w for _, _, w in weights)
        if total < 200:
            return None
        cx = sum(x * w for x, _, w in weights) / total
        cy = sum(y * w for _, y, w in weights) / total
        xx = sum((x - cx)**2 * w for x, _, w in weights)
        yy = sum((y - cy)**2 * w for _, y, w in weights)
        xy = sum((x - cx) * (y - cy) * w for x, y, w in weights)
        return .5 * math.atan2(2 * xy, xx - yy)

    start = direction(sequence[0][1])
    assert start is not None, "starting chevron is outside the captured ink"
    def rotation(frame):
        end = direction(frame)
        if end is None:
            return None
        delta = (end - start + math.pi / 2) % math.pi - math.pi / 2
        return abs(delta) / (math.pi / 2)

    final = rotation(sequence[-1][1])
    assert final is not None and abs(final - 1.) < .13, final
    return [[round(at, 2), round(value, 3)] for at, frame in sequence[1:]
            if (value := rotation(frame)) is not None]


def worker(window, folder, reduced):
    errors = []

    def verify(name, samples, duration, curve, **kwargs):
        try:
            check_curve(name, samples, duration, curve, reduced, **kwargs)
        except (AssertionError, ValueError) as error:
            errors.append(str(error))

    # Use AT-SPI for interaction and independent geometry. Only the X11
    # framebuffer supplies values used to qualify timing and easing.
    area = (944, 36, 336, 680)
    planning = a11y.named(f"Planning — {folder.name}", "button")
    reading = frames(window, area, lambda: a11y.activate(planning))
    reply = a11y.named("The oak plan is ready.", "paragraph")
    landing = a11y.named("Turn Summary", "panel")
    message = row_samples(reading, local(reply, area, 10), 8)
    # The summary's padding keeps the heading away from the outside edge.
    x, y, right, bottom = local(landing, area)
    summary = row_samples(reading, (x + 3, y + 4, right - 3, bottom + 6), 5)
    # Initial panel travel also affects the message. The live prompt probe
    # measures its own entry with the panel settled.
    verify("landing", summary, 320, SMOOTH, delay=100, travel=5)

    disclosure = a11y.named("Read 2 files", "button")
    message_closed = local(reply, area)
    disclosure_bounds = local(disclosure, area)
    opened = frames(window, area, lambda: a11y.activate(disclosure))
    work_file = a11y.named("Read Parity note.txt", "button")
    message_open = local(reply, area)
    box = local(work_file, area)
    opening_height = moving_row(opened, message_closed, message_open)
    closure = frames(window, area, lambda: a11y.activate(disclosure))
    closing_height = moving_row(closure, message_open, message_closed)
    verify("Work Steps opening height", opening_height, 320, SMOOTH)
    verify("Work Steps closing height", closing_height, 320, SMOOTH)
    angles = {}
    for direction, sequence in (("stepsChevronOpen", opened), ("stepsChevronClose", closure)):
        try:
            angles[direction] = chevron_samples(sequence, disclosure_bounds)
            check_curve(direction, angles[direction], 200, SMOOTH, reduced)
        except (AssertionError, ValueError) as error:
            errors.append(f"{direction}: {error}")
    assert box[2] > box[0] and box[3] > box[1], box
    fold = progress_samples(opened, box)
    # Reverse the samples of the same area: pixels belonging to the outgoing
    # row should fade as their slot clips from the bottom.
    closed = progress_samples(closure, box)
    assert closed[-1][1] == 1., closed
    if reduced:
        assert all(alpha < .05 or alpha > .95 for _, alpha in fold + closed), (fold, closed)
    else:
        assert any(.12 < alpha < .9 for _, alpha in fold), fold
        assert any(.12 < alpha < .9 for _, alpha in closed), closed

    reopened = frames(window, area, lambda: a11y.activate(disclosure))
    step_alpha = after_mount(row_samples(reopened, box, 0))
    # Earlier step entrances have settled. This pass isolates the fold's
    # opacity from the 180 ms entrance a new Work Step plays on first mount.
    verify("Work Steps reopening opacity", step_alpha, 250, EASE)
    a11y.activate(disclosure)
    time.sleep(.4)

    survey = a11y.named(f"Survey — {folder.name}", "button")
    switched = frames(window, area, lambda: a11y.activate(survey))
    a11y.named("Survey marker.", "paragraph")
    # Look where the outgoing reply drew text. The new Chat's markers
    # have different text and a different vertical position.
    swap = progress_samples(switched, (x + 3, y + 4, right - 3, bottom - 1))
    verify("chat switch", swap, 180, SMOOTH)
    return {"errors": errors, "message": message, "landing": summary, "stepsOpen": fold, "stepsClose": closed,
            "stepsOpenHeight": opening_height, "stepsCloseHeight": closing_height,
            "stepsReopenOpacity": step_alpha, "chatSwitch": swap, **angles}


def controls(window, folder, reduced):
    errors = []

    def check(name, samples, duration, curve, **options):
        try:
            check_curve(name, samples, duration, curve, reduced, **options)
        except AssertionError as error:
            errors.append(str(error))

    a11y.activate(a11y.named(f"Planning — {folder.name}", "button"))
    message = a11y.named("The oak plan is ready.", "paragraph")
    copy = a11y.named("Copy Message", "button")
    mx, my, mw, mh = message.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
    cx, cy, cw, ch = copy.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
    local_x, local_y, _, _ = copy.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    time.sleep(.5)
    footer = (local_x + cw + 3, local_y, 120, ch)
    entered = frames(window, footer, lambda: x11.move(mx + mw // 2, my + mh // 2), .4)
    discarded = frames(window, footer, lambda: x11.move(420, 330), .4)
    # The timestamp has its own fade inside the panel footer's separate fade.
    # Both paint opacities apply at the ink on screen.
    timestamp_enter = lambda t: eased(t, EASE) * eased(t * 1.2, EASE_OUT)
    timestamp_exit = lambda t: 1. - (1. - eased(t, EASE)) * (1. - eased(t * 1.2, EASE_OUT))
    times = [progress_samples(captures, (0, 0, 120, ch)) for captures in (entered, discarded)]
    check("message time reveal", times[0], 120, timestamp_enter)
    check("message time conceal", times[1], 120, timestamp_exit, extent=(.07, .99))
    x11.move(mx + mw // 2, my + mh // 2)
    time.sleep(.3)
    copy_area = (local_x, local_y, cw, ch)
    copy_hover = frames(window, copy_area, lambda: x11.move(cx + cw // 2, cy + ch // 2), .4)
    copy_samples = progress_samples(copy_hover, (2, 2, cw - 2, ch - 2), minimum=400)
    check("Copy hover", copy_samples, 110, EASE_OUT)
    copy_left = frames(window, copy_area, lambda: x11.move(mx + mw // 2, my + mh // 2), .4)
    dim, bright = copy_hover[0][1], copy_hover[-1][1]
    _, dim_ground = max(dim.getcolors())
    _, bright_ground = max(bright.getcolors())

    def delta(a, b):
        return sum(abs(x - y) for x, y in zip(a, b))

    interior = [(x, y) for x in range(3, cw - 3) for y in range(3, ch - 3)]
    fill = [p for p in interior if dim.getpixel(p) == dim_ground and bright.getpixel(p) == bright_ground]
    darkest = max(delta(bright.getpixel(p), bright_ground) for p in interior)
    ink = [p for p in interior if delta(bright.getpixel(p), bright_ground) > .85 * darkest]

    def copy_paint(sequence, points, foreground):
        assert points
        def signal(frame):
            if foreground:
                _, ground = max(frame.getcolors())
                return sum(delta(frame.getpixel(p), ground) for p in points)
            return sum(delta(frame.getpixel(p), dim_ground) for p in points)
        low, high = signal(sequence[0][1]), signal(sequence[-1][1])
        assert abs(high - low) > 60
        return [[round(at, 2), round((signal(frame) - low) / (high - low), 3)]
                for at, frame in sequence[1:]]

    copy_evidence = {}
    # The backdrop and the button's own paint opacity interpolate together.
    fill_in = lambda t: eased(t, EASE_OUT) * (.6 + .4 * eased(t, EASE_OUT))
    fill_out = lambda t: 1. - (1. - eased(t, EASE_OUT)) * (1. - .4 * eased(t, EASE_OUT))
    for name, trace, paint, curve in (
        ("copyFillIn", copy_hover, fill, fill_in), ("copyFillOut", copy_left, fill, fill_out),
        ("copyInkIn", copy_hover, ink, EASE_OUT), ("copyInkOut", copy_left, ink, EASE_OUT),
    ):
        copy_evidence[name] = copy_paint(trace, paint, paint is ink)
        check(name, copy_evidence[name], 110, curve)
    a11y.activate(a11y.named(f"Filed — {folder.name}", "button"))
    file = a11y.named(f"Saved Second note.txt, {folder.name}", "button")
    fx, fy, fw, fh = file.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
    flx, fly, _, _ = file.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    x11.move(420, 330)
    time.sleep(.45)
    file_area = (flx + fw - 24, fly + 4, 16, fh - 8)
    file_entered = frames(window, file_area, lambda: x11.move(fx + fw // 2, fy + fh // 2), .4)
    file_left = frames(window, file_area, lambda: x11.move(420, 330), .4)
    file_hover, file_leave = (progress_samples(sequence, (0, 0, 16, fh - 8), minimum=200)
                             for sequence in (file_entered, file_left))
    for name, samples in (("reply file hover", file_hover), ("reply file leave", file_leave)):
        check(name, samples, 110, EASE)
    return {"timeReveal": times[0], "timeConceal": times[1], "copyHover": copy_samples,
            "replyFileHover": file_hover, "replyFileLeave": file_leave, "errors": errors, **copy_evidence}


def seed_picture(folder, state):
    picture = "0123456789abcdef" * 2
    store = state / "generated-images"
    store.mkdir()
    png = store / f"{picture}.png"
    Image.new("RGB", (96, 36), (34, 123, 71)).save(png)
    desc = {"id": picture, "name": "Motion fixture.png", "mimeType": "image/png"}
    (store / f"{picture}.json").write_text(json.dumps(dict(
        desc, size=png.stat().st_size, createdAt=DATE,
        sha256=hashlib.sha256(png.read_bytes()).hexdigest(),
    )))
    write_chat(folder, "Gallery", [{
        "id": "photo", "role": "assistant", "content": "The picture is ready.",
        "workTrail": [{"kind": "tool", "toolName": "generate_image", "image": desc}],
    }])


def pictures(window, folder, reduced):
    a11y.activate(a11y.named(f"Gallery — {folder.name}", "button"))
    picture = a11y.named("Open Motion fixture.png", "button")
    copy = a11y.named("Copy Picture", "button")
    x, y, width, height = picture.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
    copy_area = tuple(copy.queryComponent().getExtents(a11y.at.WINDOW_COORDS))
    time.sleep(.5)
    entered = frames(window, copy_area, lambda: x11.move(x + width // 2, y + height // 2), .4)
    hidden = frames(window, copy_area, lambda: x11.move(640, 350), .4)
    place = a11y.named("Add to Folder, Motion fixture.png", "button")
    other_area = tuple(place.queryComponent().getExtents(a11y.at.WINDOW_COORDS))
    composer = a11y.named("Message Worker", "entry")

    def focus(node):
        assert node.queryComponent().grabFocus()

    focused = frames(window, other_area, lambda: focus(copy), .4, asynchronous=True)
    blurred = frames(window, other_area, lambda: focus(composer), .4, asynchronous=True)
    evidence = {"errors": []}
    for name, sequence, area in (
        ("toolbarReveal", entered, copy_area), ("toolbarConceal", hidden, copy_area),
        ("toolbarFocus", focused, other_area), ("toolbarBlur", blurred, other_area),
    ):
        try:
            evidence[name] = progress_samples(sequence, (0, 0, area[2], area[3]))
            check_curve(name, evidence[name], 120, EASE, reduced)
        except (AssertionError, ValueError) as error:
            evidence["errors"].append(f"{name} {error}")
    return evidence


def questions(window, folder, binary, reduced):
    a11y.activate(a11y.named(f"Planning — {folder.name}", "button"))
    a11y.named("The oak plan is ready.", "paragraph")

    def act(*arguments):
        command = [binary.with_name("amplefile"), "chat", *arguments,
                   "--connected-folder", folder.name, "--request-id", str(uuid.uuid4()), "--json"]
        result = subprocess.run(command, capture_output=True, text=True, timeout=15)
        assert result.returncode == 0, (result.stdout, result.stderr)
        return json.loads(result.stdout)["data"]

    turn = act("send", "--conversation", "conversation-planning", "--message", "Motion fixture waiting")
    question = "Which outline should I use?"
    act("ask", "--task", turn["taskId"], "--asynchronous", "--question", question,
        "--option", "Use the original outline", "--option", "Use the revised outline")
    field = a11y.named(f"Your answer to {question}", "entry")
    choice = a11y.named("Use the original outline", "button")
    composer = a11y.named("Message Worker", "entry")
    fx, fy, fw, _ = field.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    gx, gy, gw, gh = choice.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    dx, dy, _, _ = choice.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
    time.sleep(.45)
    area = (fx + fw // 5, fy - 12, fw * 3 // 5, 22)

    def focus(node):
        assert node.queryComponent().grabFocus()

    focused = frames(window, area, lambda: focus(field), .4, asynchronous=True)
    blurred = frames(window, area, lambda: focus(composer), .4, asynchronous=True)
    changed = ImageChops.difference(focused[0][1], focused[-1][1]).convert("L")
    choice_area = (gx, gy, gw, gh)
    entered = frames(window, choice_area, lambda: x11.move(dx + gw // 2, dy + gh // 2), .4)
    left = frames(window, choice_area, lambda: x11.move(500, 350), .4)
    ring_focus = lambda t: eased(t, EASE_OUT) ** 2
    ring_blur = lambda t: 1. - (1. - eased(t, EASE_OUT)) ** 2
    evidence = {"errors": [], "answerEdgeInkByRow": [
        round(mass(changed.crop((0, y, area[2], y + 1))) / area[2], 3)
        for y in range(area[3])
    ]}
    for name, sequence, region, curve in (
        ("answerBorderFocus", focused, (0, 11, area[2], 12), EASE_OUT),
        ("answerBorderBlur", blurred, (0, 11, area[2], 12), EASE_OUT),
        ("answerRingFocus", focused, (0, 8, area[2], 11), ring_focus),
        ("answerRingBlur", blurred, (0, 8, area[2], 11), ring_blur),
        ("choiceHover", entered, (3, 3, gw - 3, gh - 3), EASE_OUT),
        ("choiceLeave", left, (3, 3, gw - 3, gh - 3), EASE_OUT),
    ):
        try:
            evidence[name] = progress_samples(sequence, region, 300)
            check_curve(name, evidence[name], 110, curve, reduced)
        except (AssertionError, ValueError) as error:
            evidence["errors"].append(f"{name} {error}")
    return evidence


def child_chats(window, folder, reduced, in_agent):
    if in_agent:
        x11.keys("Control_L+j")
        window = x11.wait_window("AmpleFile Agent")
        x11.front(window)
        a11y.activate(a11y.named("Chats", "button"))
        a11y.activate(a11y.named("Agenda", "button"))
        title, original, entry = "Agenda", "Review Agenda.", "Message the AmpleFile Agent"
    else:
        a11y.activate(a11y.named(f"Planning — {folder.name}", "button"))
        title, original, entry = "Planning", "The oak plan is ready.", "Message Worker"

    def starts_with(prefix, role, root=None):
        return a11y.eventually(prefix, lambda: next((node for node in a11y.tree(root)
            if node.name.startswith(prefix) and node.getRoleName() == role), None))

    def pointer_at(node):
        x, y, width, height = node.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
        return x + width // 2, y + height // 2

    def click_now(point):
        # The shared click helper waits 200 ms after sending the event.
        x11.move(*point)
        x11.button(x11.display, 1, 1, 0)
        x11.button(x11.display, 1, 0, 0)
        x11.sync(x11.display, 0)

    composer = a11y.named(entry, "entry")
    assert composer.queryEditableText().setTextContents("Provider child acceptance")
    send = a11y.eventually("enabled Send Message", lambda: next(
        (node for node in a11y.tree() if node.name == "Send Message"
         and node.getRoleName() == "button" and a11y.has_state(node, a11y.at.STATE_SENSITIVE)), None))
    a11y.activate(send)
    starts_with("Native researcher · ", "button")
    evidence = {"errors": []}

    def test(name, readings, millis, curve):
        evidence[name] = readings
        try:
            check_curve(name, readings, millis, curve, reduced)
        except AssertionError as error:
            evidence["errors"].append(str(error))

    def hover(name, node, keyboard_target=None):
        bounds = node.queryComponent()
        px, py, width, height = bounds.getExtents(a11y.at.DESKTOP_COORDS)
        lx, ly, _, _ = bounds.getExtents(a11y.at.WINDOW_COORDS)
        outside = (px + width // 2, py + height + 38)
        x11.move(*outside)
        time.sleep(.25)
        area = (lx + 4, ly + 4, width - 8, height - 8)
        entered = frames(window, area, lambda: x11.move(px + width // 2, py + height // 2), .35)
        left = frames(window, area, lambda: x11.move(*outside), .35)
        for action, samples in (("Hover", entered), ("Leave", left)):
            try:
                test(name + action, progress_samples(samples, (0, 0, area[2], area[3]), 250), 110, EASE_OUT)
            except AssertionError as error:
                evidence["errors"].append(f"{name}{action}: {error}")
        if keyboard_target is not None:
            def focus(target):
                assert target.queryComponent().grabFocus()
            gained = frames(window, area, lambda: focus(node), .35, asynchronous=True)
            lost = frames(window, area, lambda: focus(keyboard_target), .35, asynchronous=True)
            for action, samples in (("Focus", gained), ("Blur", lost)):
                try:
                    test(name + action, progress_samples(samples, (0, 0, area[2], area[3]), 250), 110, EASE_OUT)
                except AssertionError as error:
                    evidence["errors"].append(f"{name}{action}: {error}")

    if not in_agent:
        button = a11y.named(title, "button")
        a11y.activate(button)
        menu = a11y.named(title, "menu")
        width = x11.attributes(window).width
        area = (width - 380, 36, 380, 450)
        try:
            parent = starts_with(title, "menu item", menu)
            sibling = a11y.eventually("the next Chat choice", lambda: next((node for node in a11y.tree(menu)
                if node.name.startswith("Survey") and "menu item" in node.getRoleName()), None))
            point = pointer_at(parent)
            x11.move(*point)
            time.sleep(.35)
            anchor = local(sibling, area)
            left, top, right, bottom = local(parent, area)
            chevron_box = (max(left, right - 24), top, right, bottom)
            opened = frames(window, area, lambda: click_now(point), .6)
            moved = a11y.eventually("a lower sibling after opening", lambda: (
                bounds if (bounds := local(sibling, area)) != anchor else None
            ))
            first_child = starts_with("Native researcher", "menu item", menu)
            left, top, right, bottom = local(first_child, area)
            # Keep the top half of the label so its sampled ink is fully
            # inside the clip during most of the simultaneous height change.
            child_label = (left + 20, top, right - 18, top + (bottom - top + 1) // 2)
            folded = frames(window, area, lambda: click_now(point), .6)
            for name, trace, start, end in (("Open", opened, anchor, moved),
                                             ("Close", folded, moved, anchor)):
                for metric, sample in (
                    ("branchHeight", lambda: moving_row(trace, start, end)),
                    ("branchChevron", lambda: chevron_samples(trace, chevron_box)),
                ):
                    try:
                        test(metric + name, sample(), 180, SMOOTH)
                    except AssertionError as error:
                        evidence["errors"].append(f"{metric}{name}: {error}")
            try:
                test("branchFadeOpen", after_mount(row_samples(opened, child_label, 0)), 180, SMOOTH)
            except AssertionError as error:
                evidence["errors"].append(f"branchFadeOpen: {error}")
            try:
                cropped = [(at, frame.crop(child_label)) for at, frame in folded]
                test("branchFadeClose", outgoing_ink(cropped), 180, EASE_OUT)
            except AssertionError as error:
                evidence["errors"].append(f"branchFadeClose: {error}")
        except (AssertionError, ValueError) as error:
            evidence["errors"].append(f"Child Chat branch: {error}")
        finally:
            x11.keys("Escape")

    child = starts_with("Native researcher · ", "button")
    hover("childRow", child, a11y.named("Chats" if in_agent else title, "button"))
    original_message = a11y.named(original, "paragraph")
    area = tuple(original_message.queryComponent().getExtents(a11y.at.WINDOW_COORDS))
    x, y, width, height = area
    assert x >= 0 and y >= 0 and height > 0 and width > 0, area
    time.sleep(.45)
    switched = frames(window, area, lambda: a11y.activate(child), .55, asynchronous=True)
    back = a11y.named(f"Back to {title}", "button")
    try:
        test("childCrossfade", progress_samples(switched, (0, 0, width, height), 400), 180, SMOOTH)
    except AssertionError as error:
        evidence["errors"].append(f"childCrossfade: {error}")
    if a11y.focused(back):
        starts_with("Native reviewer · ", "button").queryComponent().grabFocus()
    hover("breadcrumb", back)

    assignment = starts_with("Review prices", "label")
    area = tuple(assignment.queryComponent().getExtents(a11y.at.WINDOW_COORDS))
    returning = frames(window, area, lambda: a11y.activate(back), .5, asynchronous=True)
    a11y.named(original, "paragraph")
    try:
        test("childCrossfadeBack", outgoing_ink(returning), 180, SMOOTH)
    except AssertionError as error:
        evidence["errors"].append(f"childCrossfadeBack: {error}")

    if in_agent:
        a11y.activate(a11y.named("Chats", "button"))
        toggle = a11y.named(f"Show child Chats of {title}", "button")
        size = x11.attributes(window)
        history = (0, 44, size.width, size.height - 44)
        point = pointer_at(toggle)
        x11.move(*point)
        time.sleep(.2)
        opened = frames(window, history, lambda: click_now(point), .6)
        row = starts_with("Native researcher · ", "button")
        box = local(row, history)
        close = a11y.named(f"Hide child Chats of {title}", "button")
        closed = frames(window, history, lambda: click_now(pointer_at(close)), .6)
        try:
            test("agentChildEntrance", after_mount(row_samples(opened, box, 0)), 180, EASE_OUT)
            cropped = [(at, frame.crop(box)) for at, frame in closed]
            test("agentChildExit", outgoing_ink(cropped), 110, EASE_OUT)
        except AssertionError as error:
            evidence["errors"].append(f"Agent Child Chat row: {error}")
        a11y.activate(a11y.named("Back to Chat", "button"))
    a11y.activate(starts_with("Native researcher · ", "button"))

    nested = starts_with("Native reviewer · ", "button")
    a11y.activate(nested)
    choice = a11y.named("Estimate with tax", "check box")
    x, y, width, _ = choice.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    edge = (x + width // 4, y, width // 2, 4)
    selected = frames(window, edge, lambda: a11y.activate(choice), .45, asynchronous=True)
    try:
        test("choiceBorder", progress_samples(selected, (0, 0, edge[2], 1), 200), 110, EASE_OUT)
        difference = ImageChops.difference(selected[0][1], selected[-1][1])
        inset = mass(difference.crop((0, 1, edge[2], 2)))
        ground = mass(difference.crop((0, 3, edge[2], 4)))
        evidence["choiceInsetInk"] = inset
        evidence["choiceFillDifference"] = ground
        assert inset > 200 and inset > 2 * ground, ("no distinct inset stroke", inset, ground)
    except AssertionError as error:
        evidence["errors"].append(f"choiceBorder: {error}")
    a11y.activate(a11y.named("Send Answer", "button"))
    return evidence


def composer_field(window, folder, reduced):
    a11y.activate(a11y.named(f"Planning — {folder.name}", "button"))
    composer = a11y.named("Message Worker", "entry")
    back = a11y.named("Back to Info", "button")

    def focus(node):
        assert node.queryComponent().grabFocus()
        a11y.eventually(f"focus {node.name}", lambda: a11y.focused(node))

    focus(back)
    time.sleep(.5)
    x, y, width, _ = composer.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    area = (x + width // 5, y - 15, width * 3 // 5, 23)
    gained = frames(window, area, lambda: focus(composer), .5, asynchronous=True)
    lost = frames(window, area, lambda: focus(back), .5, asynchronous=True)
    edge = ImageChops.difference(gained[0][1], gained[-1][1]).convert("L")
    rows = [round(mass(edge.crop((0, row, area[2], row + 1))) / area[2], 3)
            for row in range(area[3])]
    border = max(range(len(rows)), key=rows.__getitem__)
    assert border >= 3, rows
    evidence = {"errors": [], "ringInkByRow": rows}
    for name, capture, leaving in (("Focus", gained, False), ("Blur", lost, True)):
        ring = (lambda t: 1. - (1. - eased(t, SMOOTH)) ** 2) if leaving else (
            lambda t: eased(t, SMOOTH) ** 2)
        for effect, start, stop, curve in (
            ("Border", border, border + 1, SMOOTH), ("Ring", border - 3, border, ring),
        ):
            key = effect + name
            try:
                samples = progress_samples(capture, (0, start, area[2], stop), 300)
                evidence[key] = samples
                check_curve(key, samples, 180, curve, reduced)
            except AssertionError as error:
                evidence["errors"].append(f"{key}: {error}")
    return evidence


def working(window, folder, reduced, scratch):
    a11y.activate(a11y.named(f"Planning — {folder.name}", "button"))
    a11y.named("The oak plan is ready.", "paragraph")
    input_box = a11y.named("Message Worker", "entry")
    assert input_box.queryEditableText().setTextContents("Hold motion fixture waiting")

    def available_send():
        send = a11y.named("Send Message", "button")
        return send if a11y.has_state(send, a11y.at.STATE_SENSITIVE) else None

    send = a11y.eventually("the fixture draft can be sent", available_send)
    time.sleep(.45)
    panel = (944, 36, 336, 680)
    sending = frames(window, panel, lambda: a11y.activate(send), 1.0, asynchronous=True)
    prompt = a11y.named("Hold motion fixture waiting", "paragraph")
    prompt_samples = after_mount(row_samples(sending, local(prompt, panel, 12), 8))
    label = a11y.named("Working…", "label")
    x, y, width, height = label.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    # Working… has a fixed layout. A changing gray value must come from
    # its ink, and the same gradient should pass twice 1.7 seconds apart.
    area = (x, y, min(100, width), height)
    samples = frames(window, area, lambda: None, length=3.8 if reduced else 5.7)
    errors = []
    try:
        try:
            check_curve("live prompt entry", prompt_samples, 240, SMOOTH, reduced, travel=8)
        except (AssertionError, ValueError) as error:
            errors.append(str(error))
        if reduced:
            assert len(samples) == 1, [(at, mass(frame)) for at, frame in samples]
            return {"settled": True, "captureMs": 3800, "prompt": prompt_samples, "errors": errors}
        background = min((frame for _, frame in samples), key=mass)
        contents = ImageChops.difference(background, Image.new(
            "RGB", background.size, background.getpixel((background.width - 1, 0))
        )).getbbox()
        assert contents, "the running label painted no glyphs"
        x0, _, x1, _ = contents
        peak = max(mass(frame) - mass(background) for _, frame in samples)
        assert peak > 1000, peak

        def center(frame):
            delta = ImageChops.difference(frame, background).convert("L")
            columns = [mass(delta.crop((i, 0, i + 1, delta.height))) for i in range(delta.width)]
            return sum(i * value for i, value in enumerate(columns)) / sum(columns)

        readings = [[at, (mass(frame) - mass(background)) / peak,
                     center(frame) if mass(frame) - mass(background) > .1 * peak else None]
                    for at, frame in samples]
        glints = [reading for reading in readings if reading[1] > .65]
        assert len(glints) > 5, glints
        width = x1 - x0
        positions = [value[2] for value in glints]
        assert max(positions) - min(positions) > .2 * width, (positions, width)
        centers = [r for r in glints if x0 + .28 * width < r[2] < x0 + .72 * width]
        speeds = [(b[2] - a[2]) / (b[0] - a[0])
                  for a, b in zip(centers, centers[1:]) if 12 < b[0] - a[0] < 90]
        expected = width * 4.16 / 1700
        assert speeds and abs(statistics.median(speeds) / expected - 1.) < .22, (speeds, expected)
        # Compare equivalent positions across passes. XDamage can skip
        # an intermediate sample when the host is busy.
        phases = []
        for at, _, position in centers:
            phase = at - position / expected
            if not phases or abs(phase - phases[-1][-1]) > 600:
                phases.append([])
            phases[-1].append(phase)
        offsets = [statistics.median(cycle) for cycle in phases]
        periods = [round(b - a, 2) for a, b in zip(offsets, offsets[1:])]
        assert len(periods) >= 2 and abs(statistics.median(periods) - 1700) < 45, periods
        assert all(abs(period - 1700) < 100 for period in periods), periods
        still_intervals = [round(later[0] - earlier[0], 2)
                           for earlier, later in zip(samples, samples[1:])
                           if later[0] - earlier[0] >= 600]
        assert still_intervals, "idle shimmer paint did not hold between glints"
        return {"inkWidth": width, "centerPixelsPerMs": statistics.median(speeds),
                "periodsMs": periods, "glintSamples": [[round(v, 2) for v in row] for row in glints],
                "unchangedIntervalsMs": still_intervals, "prompt": prompt_samples, "errors": errors}
    finally:
        (scratch / "home/peer/settle").touch()


def agent(reduced):
    x11.keys("Control_L+j")
    popover = x11.wait_window("AmpleFile Agent")
    x11.front(popover)
    time.sleep(.4)
    chats = a11y.named("Chats", "button")
    left, top, width, height = chats.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
    lx, ly, _, _ = chats.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    x11.move(left - 25, top + 80)
    area = (lx, ly, width, height)
    highlighted = frames(popover, area, lambda: x11.move(left + width // 2, top + height // 2), .35)
    unhighlighted = frames(popover, area, lambda: x11.move(left - 25, top + 80), .35)
    dim, bright = highlighted[0][1], highlighted[-1][1]

    def samples_for(sequence, candidates):
        first, last = sequence[0][1], sequence[-1][1]
        def contrast(left, right):
            return sum(sum(abs(a - b) for a, b in zip(left.getpixel(p), right.getpixel(p)))
                       for p in candidates)
        total = contrast(first, last)
        assert total >= 60, ("expected a visible color change", candidates, total)
        return [[round(at, 2), round(contrast(first, frame) / total, 3)] for at, frame in sequence[1:]]

    points = [(x, y) for x in range(width) for y in range(height)]
    _, dim_ground = max(dim.getcolors())
    _, bright_ground = max(bright.getcolors())

    def distance(rgb, ground):
        return sum(abs(a - b) for a, b in zip(rgb, ground))

    strongest = max(distance(bright.getpixel(p), bright_ground) for p in points)
    ink = [p for p in points if distance(bright.getpixel(p), bright_ground) >= .85 * strongest]
    fill = [p for p in points if bright.getpixel(p) == bright_ground
            and dim.getpixel(p) == dim_ground]
    assert strongest > 100 and bright_ground != dim_ground, (dim_ground, bright_ground, strongest)
    evidence = {"errors": [], "baseFill": list(dim_ground), "hoverFill": list(bright_ground)}
    for name, samples in (("titleHover", highlighted), ("titleLeave", unhighlighted)):
        for property_, candidates in (("Ink", ink), ("Fill", fill)):
            key = name + property_
            try:
                evidence[key] = samples_for(samples, candidates)
                check_curve(key, evidence[key], 110, EASE_OUT, reduced)
            except (AssertionError, ValueError) as error:
                evidence["errors"].append(str(error))
    a11y.activate(chats)
    name = next(label for label in ("Agenda", "Inbox") if not a11y.has_state(
        a11y.named(label, "button"), a11y.at.STATE_SELECTED
    ))
    chat = a11y.named(name, "button")
    actions = a11y.named(f"Actions for {name}", "button")
    left, top, width, height = chat.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
    ax, ay, aw, ah = actions.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    # The visible fill covers the row outside the Chat button's own hitbox.
    # Hovering the main label must tint the area beside the Actions control.
    beside_actions = (ax + min(5, aw // 4), ay + 2, 5, max(1, ah - 4))
    x11.move(left + width // 2, top + height + 25)
    time.sleep(.15)
    hover = frames(popover, beside_actions,
                   lambda: x11.move(left + width // 2, top + height // 2), .4)
    try:
        evidence["historyRowFill"] = progress_samples(hover, (0, 0, 5, beside_actions[3]), minimum=150)
        check_curve("Agent history row fill", evidence["historyRowFill"], 110, EASE_OUT, reduced)
    except (AssertionError, ValueError) as error:
        evidence["errors"].append(str(error))
    return evidence


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--dark", action="store_true")
    parser.add_argument("--compact-window", action="store_true")
    reduction = parser.add_mutually_exclusive_group()
    reduction.add_argument("--app-reduced", action="store_true")
    reduction.add_argument("--system-reduced", action="store_true")
    scenario = parser.add_mutually_exclusive_group()
    scenario.add_argument("--agent", action="store_true")
    scenario.add_argument("--working", action="store_true")
    scenario.add_argument("--controls", action="store_true")
    scenario.add_argument("--pictures", action="store_true")
    scenario.add_argument("--question", action="store_true")
    scenario.add_argument("--children", action="store_true")
    scenario.add_argument("--agent-children", action="store_true")
    scenario.add_argument("--composer", action="store_true")
    args = parser.parse_args()
    scratch = args.output.resolve()
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    folder = scratch / "home" / "Motion Workshop"
    a11y.seed(folder, state)
    appearance = state / "native-window/appearance.json"
    appearance.write_text(json.dumps({"version": 1, "mode": "dark" if args.dark else "light",
                                      "motion": "reduce" if args.app_reduced else "system"}))
    (folder / "Second note.txt").touch()
    write_chat(folder, "Planning", [{
        "id": "oak-reply", "role": "assistant", "content": "The oak plan is ready.",
        "landing": {"summary": "Checked the workshop brief", "nextActions": ["Check the outline"]},
        "workTrail": [{"kind": "tool", "toolName": "read", "phase": "complete",
                       "paths": [file], "order": order}
                      for order, file in enumerate(("Parity note.txt", "Second note.txt"))],
    }])
    write_chat(folder, "Survey", [{"id": "survey-msg", "role": "user", "content": "Survey marker."}])
    if args.controls:
        write_chat(folder, "Filed", [{
            "id": "filed-reply", "role": "assistant", "content": "The workshop note is filed.",
            "workTrail": [{"kind": "tool", "toolName": "write", "phase": "complete",
                           "paths": ["Second note.txt"], "order": 0}],
        }])
    if args.pictures:
        seed_picture(folder, state)
    if args.agent or args.agent_children:
        management = state / "management"
        (management / ".amplefile" / "conversations").mkdir(parents=True)
        for name in ("Agenda", "Inbox"):
            write_chat(management, name, [
                {"id": f"{name.lower()}-user", "role": "user", "content": f"Review {name}."},
            ])
    if args.working or args.question:
        programs = scratch / "bin"
        programs.mkdir()
        peer = Path(__file__).resolve().parent.parent / "worker-chat/pi-fixture.py"
        shutil.copy(peer, programs / "pi")
        (programs / "pi").chmod(0o700)
        os.environ["PATH"] = f"{programs}:{os.environ['PATH']}"
        os.environ["PI_CODING_AGENT_DIR"] = str(scratch / "pi")
        (state / "engine").mkdir()
        (state / "engine/harness-choices.json").write_text(json.dumps({
            "version": 1, "default": {"id": "pi", "model": "fixture/chat-fixture"},
            "scopes": {}, "chats": {}, "reasoning": {},
        }))
    if args.children or args.agent_children:
        programs = scratch / "bin"
        programs.mkdir()
        peer = Path(__file__).resolve().parents[4] / "target/debug/examples/window-smoke"
        assert peer.is_file(), "Build the window-smoke example for the Claude protocol fixture"
        (programs / "claude").symlink_to(peer)
        os.environ["PATH"] = f"{programs}:{os.environ['PATH']}"
        (state / "engine").mkdir()
        (state / "engine/harness-choices.json").write_text(json.dumps({
            "version": 1, "default": {"id": "claudeAgent", "model": "smoke-model"},
            "scopes": {}, "chats": {}, "reasoning": {},
        }))
    settings = a11y.PortalSettings({
        "org.gnome.desktop.interface": {
            "enable-animations": a11y.GLib.Variant("b", not args.system_reduced),
        },
    })
    with a11y.private_accessibility(settings.bus), (scratch / "desktop.log").open("w") as log:
        with a11y.process(args.binary.resolve(), folder, stderr=log) as desktop:
            try:
                window = x11.wait_window(pid=desktop.pid)
                x11.front(window, resize=True)
                if args.compact_window:
                    x11.move_resize(x11.display, window, 0, 0, 960, 640)
                    x11.sync(x11.display, 0)
                x11.move(500, 350)
                a11y.eventually("the desktop read its device appearance", lambda: (
                    settings.dispatch(), settings.reads,
                )[1])
                time.sleep(.2)
                reduced = args.app_reduced or args.system_reduced
                if args.agent:
                    evidence = agent(reduced)
                elif args.working:
                    evidence = working(window, folder, reduced, scratch)
                elif args.controls:
                    evidence = controls(window, folder, reduced)
                elif args.pictures:
                    evidence = pictures(window, folder, reduced)
                elif args.question:
                    evidence = questions(window, folder, args.binary.resolve(), reduced)
                elif args.children or args.agent_children:
                    evidence = child_chats(window, folder, reduced, args.agent_children)
                elif args.composer:
                    evidence = composer_field(window, folder, reduced)
                else:
                    evidence = worker(window, folder, reduced)
                (scratch / "chat-motion.json").write_text(json.dumps(evidence, indent=2) + "\n")
                if errors := evidence.get("errors"):
                    raise AssertionError("\n".join(errors))
            finally:
                subprocess.run([args.binary.resolve(), "--quit"], timeout=8, check=False)


if __name__ == "__main__":
    main()
