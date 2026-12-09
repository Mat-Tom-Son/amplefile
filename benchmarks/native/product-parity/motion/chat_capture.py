#!/usr/bin/python3
"""Assert Chat motion against sampled paint in a private native window."""
import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import time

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


def frames(window, area, action, length=.75):
    before = image(window, area)
    recorder = DamageRecorder(window)
    try:
        start = time.monotonic()
        action()
        captures = [(0., before)]
        while recorder.next(start + length):
            issued = time.monotonic()
            frame = image(window, area)
            at = ((issued + time.monotonic()) / 2. - start) * 1000
            if ImageChops.difference(frame, captures[-1][1]).getbbox():
                captures.append((at, frame))
        return captures
    finally:
        recorder.close()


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


def check_curve(name, readings, duration, curve, reduced, delay=0., travel=None):
    if reduced:
        assert all(v[1] < .05 or v[1] > .95 for v in readings), (name, readings)
        assert readings[-1][1] > .95, (name, readings)
        return
    intermediate = [v for v in readings if .07 < v[1] < .94]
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
    opened = frames(window, area, lambda: a11y.activate(disclosure))
    work_file = a11y.named("Read Parity note.txt", "button")
    message_open = local(reply, area)
    box = local(work_file, area)
    opening_height = moving_row(opened, message_closed, message_open)
    closure = frames(window, area, lambda: a11y.activate(disclosure))
    closing_height = moving_row(closure, message_open, message_closed)
    verify("Work Steps opening height", opening_height, 320, SMOOTH)
    verify("Work Steps closing height", closing_height, 320, SMOOTH)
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
            "stepsReopenOpacity": step_alpha, "chatSwitch": swap}


def controls(window, folder, reduced):
    a11y.activate(a11y.named(f"Planning — {folder.name}", "button"))
    message = a11y.named("The oak plan is ready.", "paragraph")
    copy = a11y.named("Copy Message", "button")
    mx, my, mw, mh = message.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
    cx, cy, cw, ch = copy.queryComponent().getExtents(a11y.at.DESKTOP_COORDS)
    local_x, local_y, _, _ = copy.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    time.sleep(.5)
    footer = (local_x + cw + 3, local_y, 120, ch)
    entered = frames(window, footer, lambda: x11.move(mx + mw // 2, my + mh // 2), .4)
    discarded = frames(window, footer, lambda: x11.move(640, 350), .4)
    # The timestamp has its own fade inside the panel footer's separate fade.
    # Both paint opacities apply at the ink on screen.
    timestamp_enter = lambda t: eased(t, EASE) * eased(t * 1.2, EASE_OUT)
    timestamp_exit = lambda t: 1. - (1. - eased(t, EASE)) * (1. - eased(t * 1.2, EASE_OUT))
    times = [progress_samples(captures, (0, 0, 120, ch)) for captures in (entered, discarded)]
    check_curve("message time reveal", times[0], 120, timestamp_enter, reduced)
    check_curve("message time conceal", times[1], 120, timestamp_exit, reduced)
    x11.move(mx + mw // 2, my + mh // 2)
    time.sleep(.3)
    copy_area = (local_x, local_y, cw, ch)
    copy_hover = frames(window, copy_area, lambda: x11.move(cx + cw // 2, cy + ch // 2), .4)
    copy_samples = progress_samples(copy_hover, (2, 2, cw - 2, ch - 2), minimum=400)
    check_curve("Copy hover", copy_samples, 110, EASE_OUT, reduced)
    return {"timeReveal": times[0], "timeConceal": times[1], "copyHover": copy_samples}


def working(window, folder, reduced, scratch):
    a11y.activate(a11y.named(f"Planning — {folder.name}", "button"))
    input_box = a11y.named("Message Worker", "entry")
    assert input_box.queryEditableText().setTextContents("Hold motion fixture waiting")

    def available_send():
        send = a11y.named("Send Message", "button")
        return send if a11y.has_state(send, a11y.at.STATE_SENSITIVE) else None

    send = a11y.eventually("the fixture draft can be sent", available_send)
    panel = (944, 36, 336, 680)
    sending = frames(window, panel, lambda: a11y.activate(send))
    prompt = a11y.named("Hold motion fixture waiting", "paragraph")
    prompt_samples = after_mount(row_samples(sending, local(prompt, panel, 12), 8))
    label = a11y.named("Working…", "label")
    x, y, width, height = label.queryComponent().getExtents(a11y.at.WINDOW_COORDS)
    # Working… has a fixed layout. A changing gray value must come from
    # its ink, and the same gradient should pass twice 1.7 seconds apart.
    area = (x, y, min(100, width), height)
    samples = frames(window, area, lambda: None, length=3.8)
    try:
        check_curve("live prompt entry", prompt_samples, 240, SMOOTH, reduced, travel=8)
        if reduced:
            assert len(samples) == 1, [(at, mass(frame)) for at, frame in samples]
            return {"settled": True, "captureMs": 3800, "prompt": prompt_samples}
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
        paired = [(now, min(readings, key=lambda later: abs(later[0] - now[0] - 1700)))
                  for now in glints if now[0] + 1710 < readings[-1][0]]
        assert len(paired) > 2, (glints, readings)
        assert statistics.median(abs(old[1] - new[1]) for old, new in paired) < .17, paired
        assert statistics.median(abs(old[0] + 1700 - new[0]) for old, new in paired) < 30, paired
        width = x1 - x0
        assert glints[-1][2] is not None
        positions = [value[2] for value in glints]
        assert max(positions) - min(positions) > .2 * width, (positions, width)
        centers = [r for r in glints if x0 + .28 * width < r[2] < x0 + .72 * width]
        speeds = [(b[2] - a[2]) / (b[0] - a[0])
                  for a, b in zip(centers, centers[1:]) if 12 < b[0] - a[0] < 90]
        expected = width * 4.16 / 1700
        assert speeds and abs(statistics.median(speeds) / expected - 1.) < .22, (speeds, expected)
        return {"inkWidth": width, "centerPixelsPerMs": statistics.median(speeds), "glintSamples": [[round(v, 2) for v in row] for row in glints],
                "prompt": prompt_samples}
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
    chat = a11y.named("Agenda", "button")
    actions = a11y.named("Actions for Agenda", "button")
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
    reduction = parser.add_mutually_exclusive_group()
    reduction.add_argument("--app-reduced", action="store_true")
    reduction.add_argument("--system-reduced", action="store_true")
    scenario = parser.add_mutually_exclusive_group()
    scenario.add_argument("--agent", action="store_true")
    scenario.add_argument("--working", action="store_true")
    scenario.add_argument("--controls", action="store_true")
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
    if args.agent:
        management = state / "management"
        (management / ".amplefile" / "conversations").mkdir(parents=True)
        write_chat(management, "Agenda", [
            {"id": "agenda-user", "role": "user", "content": "Plan the agenda."},
        ])
    if args.working:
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
                else:
                    evidence = worker(window, folder, reduced)
                (scratch / "chat-motion.json").write_text(json.dumps(evidence, indent=2) + "\n")
                if errors := evidence.get("errors"):
                    raise AssertionError("\n".join(errors))
            finally:
                subprocess.run([args.binary.resolve(), "--quit"], timeout=8, check=False)


if __name__ == "__main__":
    main()
