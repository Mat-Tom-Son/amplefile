"""Curve and endpoint checks for grouped Settings and Tour captures."""
import hashlib
import json
import math
import os
from pathlib import Path
import struct
import subprocess
import time
import zlib

from capture import DamageRecorder, changes, css_bezier, pixels, shade, x11

SMOOTH = ((0.2, 0.), (0., 1.))
EASE_OUT = ((0., 0.), (0.58, 1.))
EASE = ((0.25, 0.1), (0.25, 1.))
LINEAR = ((0., 0.), (1., 1.))


def seed_components(at, folder, state):
    at.seed(folder, state)
    native = Path(__file__).resolve().parents[2]
    tools = state.parent / "bin"
    tools.mkdir()
    (tools / "pi").symlink_to(native / "product-parity/worker-chat/pi-fixture.py")
    os.environ["PATH"] = f"{tools}:{os.environ['PATH']}"
    os.environ["PI_CODING_AGENT_DIR"] = str(state.parent / "pi")
    engine = state / "engine"
    engine.mkdir()
    (engine / "harness-choices.json").write_text(json.dumps({
        "version": 1, "default": {"id": "pi", "model": "fixture/chat-fixture"},
        "scopes": {}, "chats": {}, "reasoning": {},
    }))
    seed_picture(folder, state)


def seed_picture(folder, state):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    width, height = 96, 36
    pixels = (b"\0" + bytes((17, 230, 91)) * width) * height
    png = (b"\x89PNG\r\n\x1a\n"
           + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))
    stamp = "2026-01-01T12:00:00Z"
    key = "b1" * 16
    picture = {"id": key, "name": "Motion picture.png", "mimeType": "image/png",
               "width": width, "height": height}
    store = state / "generated-images"
    store.mkdir()
    (store / f"{key}.png").write_bytes(png)
    (store / f"{key}.json").write_text(json.dumps(dict(
        picture, createdAt=stamp, size=len(png), sha256=hashlib.sha256(png).hexdigest(),
    )))
    chat = folder / ".amplefile/conversations/chat-motion-picture.jsonl"
    records = [
        {"id": "frame-title", "role": "system", "kind": "conversation_title",
         "content": "Picture fixture", "createdAt": stamp},
        {"id": "frame-picture", "role": "assistant", "content": "A picture for the motion probe.",
         "createdAt": stamp, "workTrail": [{"type": "tool", "name": "Generate Image", "image": picture}]},
    ]
    chat.write_text("\n".join(map(json.dumps, records)) + "\n")


def frames(window, region, action, seconds=.42, *, keep_baseline=False, followup=None):
    geometry = x11.attributes(window)
    x, y, width, height = region
    assert (0 <= x < x + width <= geometry.width
            and 0 <= y < y + height <= geometry.height), (
                "requested pixels outside the window", region, (geometry.width, geometry.height),
            )
    read = lambda: pixels(window, *region)
    baseline = read()
    recorder = DamageRecorder(window)
    started = time.monotonic()
    try:
        action()
        result = [(0., baseline)]
        deadline = started + seconds
        while time.monotonic() < deadline:
            next_input = started + followup[0] if followup else deadline
            if not recorder.next(min(deadline, next_input)):
                if followup is None:
                    break
                followup[1]()
                followup = None
                continue
            elapsed = (time.monotonic() - started) * 1000.
            frame = read()
            if frame != result[-1][1] or (keep_baseline and len(result) == 1):
                result.append((elapsed, frame))
        return result
    finally:
        recorder.close()


def paint_progress(samples, offsets=None):
    """Project each raster onto the measured resting-to-final paint change."""
    first, last = samples[0][1], samples[-1][1]
    if offsets is None:
        offsets = range(len(first))
    deltas = [(i, last[i] - first[i]) for i in offsets
              if i % 4 != 3 and abs(last[i] - first[i]) >= 4]
    energy = sum(change ** 2 for _, change in deltas)
    assert energy > 100, ("the target didn't change paint", len(samples))
    return [(round(elapsed, 2), round(sum((frame[i] - first[i]) * change
                                      for i, change in deltas) / energy, 4))
            for elapsed, frame in samples]


def flat_progress(samples, width, height):
    # Sample uniform patches on both endpoints. Text and borders can move
    # through a fixed pixel as the composer scales about its bottom edge.
    stride = width * 4
    neighbors = [dy * stride + dx * 4 for dy in (-8, 0, 8) for dx in (-5, 0, 5)]
    ends = (samples[0][1], samples[-1][1])
    offsets = (y * stride + x * 4 + channel for y in range(8, height - 8)
               for x in range(5, width - 5) for channel in range(3))
    flat = [i for i in offsets if all(abs(frame[i] - frame[i + offset]) <= 2
                                    for frame in ends for offset in neighbors)]
    return paint_progress(samples, flat)


def crop_frames(samples, full, region):
    dx, dy = region[0] - full[0], region[1] - full[1]
    stride, width, height = full[2] * 4, *region[2:]
    assert dx >= 0 and dy >= 0 and dx + width <= full[2] and dy + height <= full[3]
    return [(ms, b"".join(raw[row * stride + 4 * dx:row * stride + 4 * (dx + width)]
                          for row in range(dy, dy + height))) for ms, raw in samples]


def outline_progress(samples):
    # The inner ring lies outside the opening, where the previous step and
    # the new step both dim the sidebar. Keep pixels of the settled inner
    # outline and average their blue channel as one opacity sample.
    first, last = samples[0][1], samples[-1][1]
    offsets = [i for i in range(0, len(last), 4)
               if all(abs(last[i + j] - color) <= 1
                      for j, color in enumerate((223, 134, 64)))
               and last[i] - first[i] >= 40]
    assert len(offsets) >= 40, ("settled Tour outline was missing", len(offsets))
    values = [sum(frame[i] for i in offsets) for _, frame in samples]
    change = values[-1] - values[0]
    return [(round(elapsed, 2), round((value - values[0]) / change, 4))
            for (elapsed, _), value in zip(samples, values)]


def caret_progress(samples, width, height):
    def angle(raw):
        # The chevron's long axis goes from horizontal to vertical as it
        # closes. Moments of its ink measure that angle without fitting time.
        background = raw[0]
        ink = [(i // 4 % width, i // 4 // width, max(0, abs(raw[i] - background) - 3))
               for i in range(0, width * height * 4, 4)]
        mass = sum(weight for _, _, weight in ink)
        assert mass > 70, ("disclosure caret paint was missing", mass)
        cx = sum(x * weight for x, _, weight in ink) / mass
        cy = sum(y * weight for _, y, weight in ink) / mass
        moment = sum(weight * complex(x - cx, y - cy) ** 2 for x, y, weight in ink)
        return abs(math.atan2(moment.imag, moment.real)) / math.pi

    first, last = angle(samples[0][1]), angle(samples[-1][1])
    assert first < .13 and last > .87, (first, last)
    return [(round(ms, 2), round((angle(raw) - first) / (last - first), 4)) for ms, raw in samples]


def caret_opacity(samples, width):
    # Subtract the contemporaneous toggle fill. The caret's opacity is a
    # separate track from the fill and its ink stays in place on hover.
    def ink(raw):
        return sum(abs(raw[i] - raw[i // (width * 4) * (width * 4)])
                   for i in range(0, len(raw), 4))

    first, last = ink(samples[0][1]), ink(samples[-1][1])
    assert last - first > 70, ("caret ink did not gain opacity", first, last)
    return [(round(ms, 2), round((ink(raw) - first) / (last - first), 4))
            for ms, raw in samples]


def settings_page_paint(samples, width, height, reduced):
    # The About version text paints onto a solid background. Compare the
    # sampled glyphs to shifted copies of their final raster. Fit opacity and
    # vertical position independently before comparing them to the CSS curve.
    stride = width * 4
    final = samples[-1][1]
    base = final[0]
    assert all(abs(final[y * stride] - base) < 2 for y in range(height)), (
        "About version borders a second surface", width, height,
    )
    offsets = range(4, len(final) - 4, 4)
    templates = []
    for dy in range(10):
        delta = [final[i - stride * dy] - base if i >= stride * dy else 0
                 for i in offsets]
        energy = sum(value ** 2 for value in delta)
        assert energy > 100, ("missing About version paint", width, height, energy)
        templates.append((dy, delta, energy))

    observations = [(0., 0., None)]
    for elapsed, raster in samples[1:]:
        values = [raster[i] - base for i in offsets]
        power = sum(value ** 2 for value in values)
        fits = []
        for dy, delta, energy in templates:
            progress = max(0., min(1., sum(a * b for a, b in zip(values, delta)) / energy))
            error = sum((a - progress * b) ** 2 for a, b in zip(values, delta))
            fits.append((error, progress, dy))
        error, opacity, dy = min(fits)
        if power < templates[0][2] * .002:
            observations.append((round(elapsed, 2), 0., None))
        elif error < power * .23:
            observations.append((round(elapsed, 2), round(opacity, 4), dy))
    fit = assert_progress([(ms, alpha) for ms, alpha, _ in observations],
                          180, SMOOTH, reduced, max_rms=.045)
    for _, opacity, dy in observations:
        if dy is not None:
            assert abs(dy - 4 * (1. - opacity)) <= 1.5, observations
    if not reduced:
        assert any(dy is not None and dy >= 2 for _, _, dy in observations), observations
    fit["positionSamples"] = observations
    return fit


def assert_progress(samples, duration, bezier, reduced, *, reversed_curve=False, max_rms=.095,
                    distinguish_linear=False):
    if reduced:
        assert all(min(abs(value), abs(1. - value)) < .035
                   for _, value in samples), samples
        return {"samples": samples}

    # Presentation trails dispatch and can skip the first few frames. Fit one
    # clock offset for the entire sequence, then assert intermediate values
    # and the endpoint on that clock. A different clock per frame could make
    # any monotone motion appear to pass.
    moving = [(ms, value) for ms, value in samples if .035 < value < .965]
    assert len(moving) >= 2, ("insufficient intermediate frames", samples)

    def expected(ms, start, curve):
        t = max(0., min(1., (ms - start) / duration))
        if reversed_curve:
            return 1. - css_bezier(1. - t, *curve)
        return css_bezier(t, *curve)

    final = next(sample for sample in samples if sample[0] > moving[-1][0] and sample[1] >= .965)
    baseline = [(ms, value) for ms, value in samples if 0. < ms < moving[0][0] and value < .035]
    measured = baseline[-1:] + moving + [final]
    times = range(max(-20, int(final[0] - duration - 42)), int(moving[0][0]) + 1)
    assert times, ("clock fit has no feasible endpoint", samples)
    def fit(curve):
        def squared_error(offset):
            return sum((value - expected(ms, offset, curve)) ** 2 for ms, value in measured)

        start = min(times, key=squared_error)
        return start, math.sqrt(squared_error(start) / len(measured))

    start, rms = fit(bezier)
    comparisons = [(ms, value, round(expected(ms, start, bezier), 4)) for ms, value in measured]
    assert rms < max_rms, ("curve differs from 0.4.1", start, rms, comparisons, samples)
    report = {"samples": samples, "predicted": comparisons, "rms": round(rms, 4)}
    if distinguish_linear:
        _, linear_rms = fit(LINEAR)
        assert linear_rms - rms >= .018, ("samples also fit a linear track", rms, linear_rms, samples)
        report["linearRms"] = round(linear_rms, 4)
    return report


def extents(at, node):
    return tuple(node.queryComponent().getExtents(at.at.DESKTOP_COORDS))


def press(at, node, button=1):
    x, y, width, height = extents(at, node)
    assert width > 0 and height > 0, (x, y, width, height)

    def send():
        x11.move(x + width // 2, y + height // 2)
        x11.button(x11.display, button, 1, 0)
        x11.button(x11.display, button, 0, 0)
        x11.sync(x11.display, 0)

    return send


def review_dialog(window, at, reduced, binary, folder):
    at.cli(str(binary), "history", "save", "--connected-folder", "space-0000000000000001",
           "--label", "Motion fixture", cwd=folder, timeout=45)
    note = at.named("Parity note.txt", "table row")
    press(at, note, button=3)()
    review = at.named("Version History", "menu item", at.named("Context Menu", "menu"))
    # The strip crosses the center of the card and ends past the backdrop edge.
    # Infer time from the shade and check the card scale on that same frame.
    geometry = x11.attributes(window)
    center_x = geometry.width / 2.
    menu_region = (0, geometry.height // 2 - 4, geometry.width, 1)
    onset = frames(window, menu_region, press(at, review), .7)
    at.named("Version History", "dialog")
    end = frames(window, menu_region, lambda: x11.keys("Escape", delay=0))
    shade_of = lambda raw: shade(raw[-60 * 4:-40 * 4])
    shade_start, shade_end = shade_of(onset[0][1]), shade_of(onset[-1][1])
    assert abs(shade_start - shade_end) > 6.
    edge_center = int(center_x + min(340, center_x - 24))
    settled_right = changes(onset[-1][1], edge_center - 30,
                            min(edge_center + 25, geometry.width - 1))[1]
    observations = []
    for phase, duration, samples in (("open", 180, onset), ("close", 150, end)):
        series = []
        for ms, raw in samples:
            proportion = (shade_of(raw) - shade_start) / (shade_end - shade_start)
            toward_endpoint = proportion if phase == "open" else 1. - proportion
            series.append((round(ms, 2), round(toward_endpoint, 4)))
            if reduced or not .20 < proportion < .97:
                continue
            time = duration * css_bezier(toward_endpoint, (0., 0.), (1., .58))
            amount = (1. - css_bezier(min(1., time / 140.), *EASE_OUT) if phase == "open"
                      else css_bezier(min(1., time / 150.), *SMOOTH))
            edge = changes(raw, settled_right - 12, settled_right + 5)[1]
            expected = settled_right - .02 * (settled_right - center_x) * amount
            assert abs(edge - expected) < 3., (phase, ms, edge, expected)
            observations.append((phase, round(ms, 2), edge, round(expected, 2)))
        assert_progress(series, duration, EASE_OUT, reduced)
    if not reduced:
        assert any(phase == "open" and abs(edge - settled_right) >= 1
                   for phase, _, edge, _ in observations), observations
    return {"settledRight": settled_right, "observedAndExpectedEdges": observations}


def menu_geometry(samples, opacity, width, height, content_edge, content_top, content_bottom,
                  anchor_x, *, right_aligned=False, shrink=.04, rise=4):
    baseline = samples[0][1]
    side = -1 if right_aligned else 1
    search_x = sorted((content_edge + 19 * side, content_edge - 5 * side))
    assert 0 < search_x[0] < search_x[1] <= width and content_bottom + 1 < height, (
        "menu edges exceed the sample", width, height, content_edge, content_bottom,
    )

    def strongest_edge(raw, xs, ys, horizontal):
        def contrast(x, y):
            offset = 4 * (y * width + x)
            return raw[offset] - baseline[offset]

        if horizontal:
            return max(xs, key=lambda x: sum(abs(contrast(x, y) - contrast(x - 1, y)) for y in ys))
        return max(ys, key=lambda y: sum(abs(contrast(x, y) - contrast(x, y - 1)) for x in xs))

    def edges(raw):
        # Measure the edge opposite the horizontal anchor and the top edge,
        # which both move as the popover expands from its bottom corner.
        side_edge = strongest_edge(raw, range(*search_x), range(44, 52), True)
        top = strongest_edge(raw, range(44, 100), range(2, content_top + 4), False)
        bottom = strongest_edge(raw, range(38, 78), range(content_bottom + 1, height), False)
        return side_edge, top, bottom

    settled_edge, settled_top, settled_bottom = edges(samples[-1][1])
    assert 7 <= side * (settled_edge - content_edge) <= 15, settled_edge
    assert content_top - 15 <= settled_top <= content_top - 7, settled_top
    assert content_bottom + 7 <= settled_bottom <= content_bottom + 15, settled_bottom
    observed = []
    for (ms, raw), (_, alpha) in zip(samples, opacity, strict=True):
        if not .18 < alpha < .72:
            continue
        edge, top, _ = edges(raw)
        target_edge = settled_edge + (anchor_x - settled_edge) * shrink * (1 - alpha)
        target_top = settled_top + (rise + (settled_bottom - settled_top) * shrink) * (1 - alpha)
        assert abs(edge - target_edge) <= 2.5 and abs(top - target_top) <= 2.5, (
            ms, alpha, edge, top, target_edge, target_top,
        )
        observed.append((round(ms, 2), alpha, edge, top, round(target_edge, 2), round(target_top, 2)))
    assert any(abs(entry[4] - settled_edge) > 2.5 for entry in observed), (
        "no frame distinguishes an animated edge from a fixed edge", opacity, observed,
    )
    return {"settledSide": settled_edge, "settledTop": settled_top,
            "settledBottom": settled_bottom, "observed": observed}


def composer_model(window, at, reduced):
    at.activate(at.named("Planning — Fixture", "button"))
    trigger = at.named("Change the model saved for Fixture. Selected model: Fixture Model", "button")
    click = press(at, trigger)
    _, trigger_y, _, _ = extents(at, trigger)
    click()
    x, y, width, height = extents(at, at.named("Chat Models", "list box"))
    assert width > 20 and height > 20 and y + height < trigger_y, (x, y, width, height, trigger_y)
    geometry = x11.attributes(window)
    region = (x - geometry.x + 6, y - geometry.y + 4, min(140, width - 6), min(40, height - 4))
    exit_region = (x - geometry.x - 16, y - geometry.y + 48, 12, 40)
    _, heading_y, _, _ = extents(at, at.named("Model for Next Message", "heading"))
    _, settings_y, _, settings_height = extents(at, at.named("Model Settings", "button"))
    close = lambda: x11.keys("Escape", delay=0)
    close()
    at.eventually("Chat Models removed from the tree", lambda: not any(
        node.name == "Chat Models" and node.getRoleName() == "list box" for node in at.tree()
    ))
    time.sleep(.4)
    opening = frames(window, region, click, .7)
    at.named("Chat Models", "list box")
    closing = frames(window, exit_region, close, .55)
    result = {"menuBottom": y + height, "triggerTop": trigger_y}
    result["enter"] = capture_component(lambda: assert_progress(
        flat_progress(opening, *region[2:]), 150, SMOOTH, reduced,
        max_rms=.045, distinguish_linear=True,
    ))
    result["exit"] = capture_component(lambda: assert_progress(
        paint_progress(closing), 110, EASE_OUT, reduced,
        max_rms=.06, distinguish_linear=True,
    ))
    for phase in ("enter", "exit"):
        if "failure" in result[phase]:
            result.setdefault("failure", result[phase]["failure"])
    if not reduced:
        x0, y0 = x - 17, heading_y - 18
        full = (x0 - geometry.x, y0 - geometry.y, width + 38, trigger_y - y0)
        try:
            large = frames(window, full, click, .7)
            departing = frames(window, full, close, .55)
            for name, screenshots, options, opacity in (
                ("geometry", large, {}, flat_progress(crop_frames(large, full, region), *region[2:])),
                ("exitGeometry", departing[::-1], {"shrink": .03, "rise": 0},
                 paint_progress(crop_frames(departing[::-1], full, exit_region))),
            ):
                result[name] = capture_component(lambda: menu_geometry(
                    screenshots, opacity, *full[2:], x + width - x0, heading_y - y0,
                    settings_y + settings_height - y0, x - 12 - x0, **options,
                ))
                if "failure" in result[name]:
                    result.setdefault("failure", result[name]["failure"])
        except AssertionError as error:
            result["geometryFailure"] = str(error)
            result.setdefault("failure", str(error))
    return result


def composer_context(window, at, reduced):
    at.activate(at.named("Planning — Fixture", "button"))
    trigger = at.eventually("Context trigger", lambda: next((
        node for node in at.tree() if node.name.startswith("Context.")
        and node.getRoleName() == "button"
    ), None))
    tx, ty, tw, _ = extents(at, trigger)
    click = press(at, trigger)
    geometry = x11.attributes(window)
    pointer_away = (geometry.x + 25, geometry.y + 60)
    x11.move(*pointer_away)
    time.sleep(.25)
    trigger_region = (tx - geometry.x + 8, ty - geometry.y + 3, 12, 4)
    trigger_paint = frames(window, trigger_region, lambda: x11.move(tx + tw // 2, ty + 9),
                           keep_baseline=True)
    meter = capture_component(lambda: assert_progress(
        paint_progress(trigger_paint), 110, EASE, reduced, max_rms=.05, distinguish_linear=True,
    ))
    click()
    details = at.named("Context", "dialog")
    x, y, width, height = extents(at, details)
    assert y + height + 12 <= ty and abs((x + width + 12) - (tx + tw)) <= 3, (
        "Context panel must anchor above the right edge", (x, y, width, height), (tx, ty, tw),
    )
    # The right edge is at the transform origin. Sample the painted border
    # there so moving text does not bias the opacity fit.
    region = (x + width + 6 - geometry.x, y + height // 4 - geometry.y, 12, min(40, height // 2))
    point = (geometry.x + geometry.width // 2, geometry.y + geometry.height // 2)

    def dismiss():
        x11.move(*point)
        x11.button(x11.display, 1, 1, 0)
        x11.button(x11.display, 1, 0, 0)
        x11.sync(x11.display, 0)

    def await_dismissal():
        at.eventually("Context panel dismissed", lambda: not any(
            node.name == "Context" and node.getRoleName() == "dialog" for node in at.tree()
        ))

    dismiss()
    await_dismissal()
    time.sleep(.3)
    opening = frames(window, region, click, .65)
    at.named("Context", "dialog")
    closing = frames(window, region, dismiss, .55)
    result = {"panelBottom": y + height + 12, "triggerTop": ty,
              "panelRight": x + width + 12, "triggerRight": tx + tw, "triggerFill": meter}
    if "failure" in meter:
        result["failure"] = meter["failure"]
    for phase, samples, duration, curve in (
        ("enter", opening, 150, SMOOTH), ("exit", closing, 110, EASE_OUT),
    ):
        result[phase] = capture_component(lambda: assert_progress(
            paint_progress(samples), duration, curve, reduced, distinguish_linear=True,
        ))
        if "failure" in result[phase]:
            result["failure"] = result[phase]["failure"]
    if not reduced:
        await_dismissal()
        x0, y0 = x - 20, y - 18
        full = (x0 - geometry.x, y0 - geometry.y, width + 38, ty - y0)
        large = frames(window, full, click, .65)
        at.named("Context", "dialog")
        departing = frames(window, full, dismiss, .55)
        for name, screenshots, options in (
            ("geometry", large, {}),
            ("exitGeometry", departing[::-1], {"shrink": .03, "rise": 0}),
        ):
            result[name] = capture_component(lambda: menu_geometry(
                screenshots, paint_progress(crop_frames(screenshots, full, region)),
                *full[2:], x - x0, y - y0, y + height - y0,
                tx + tw - x0, right_aligned=True, **options,
            ))
            if "failure" in result[name]:
                result.setdefault("failure", result[name]["failure"])
    return result


def picture_toolbar(window, at, reduced):
    at.activate(at.named("Picture fixture — Fixture", "button"))
    picture = at.named("Motion picture.png", "image")
    copy = at.named("Copy Picture", "button")
    px, py, pw, ph = extents(at, picture)
    x, y, width, height = extents(at, copy)
    geometry = x11.attributes(window)
    assert px < x < px + pw and py < y < py + ph, (px, py, pw, ph, x, y)
    region = (x - geometry.x + 4, y - geometry.y + 4, width - 8, height - 8)
    away = (geometry.x + 30, geometry.y + 60)
    x11.move(*away)
    time.sleep(.3)
    enter = frames(window, region, lambda: x11.move(px + pw // 2, py + 15), keep_baseline=True)
    exit = frames(window, region, lambda: x11.move(*away), keep_baseline=True)
    assert enter[-1][1] == exit[0][1] and enter[0][1] == exit[-1][1]
    revealed = enter[-1][1]
    hidden = enter[0][1]
    assert revealed != hidden
    report = {}
    for name, frameset in (("reveal", enter), ("hide", exit)):
        progress = paint_progress(frameset)
        check = capture_component(lambda: assert_progress(
            progress, 120, EASE, reduced, max_rms=.06, distinguish_linear=True,
        ))
        report[name] = {"samples": progress, **check}
        if "failure" in check:
            report["failure"] = check["failure"]
    try:
        assert copy.queryComponent().grabFocus()
        at.eventually("Keyboard focus reveals the picture toolbar", lambda: (
            at.focused(copy) and pixels(window, *region) != hidden
        ))
        report["keyboardReveal"] = True
    except AssertionError as error:
        report["failure"] = str(error) or "Could not focus the image action"
    return report


def customize_swatch(window, at, reduced):
    at.activate(at.named("Customize", "button"))
    panel = at.named("Customize Connected Folder", "dialog")
    swatch = at.named("Use Rose Color", "toggle button", panel)
    x, y, width, height = extents(at, swatch)
    geometry = x11.attributes(window)
    region = (x - geometry.x + width - 12, y - geometry.y + 3, 6, 7)
    away = (geometry.x + 25, geometry.y + 50)
    x11.move(*away)
    time.sleep(.25)
    hover = frames(window, region, lambda: x11.move(x + width - 12, y + height // 2),
                   keep_baseline=True)
    settle = frames(window, region, lambda: x11.move(*away), keep_baseline=True)
    at.activate(at.named("Close Customize Connected Folder", "button", panel))
    result = {}
    for phase, samples in (("enter", hover), ("exit", settle)):
        result[phase] = capture_component(lambda: assert_progress(
            paint_progress(samples), 120, EASE, reduced, max_rms=.075, distinguish_linear=True,
        ))
        if "failure" in result[phase]:
            result.setdefault("failure", result[phase]["failure"])
    return result


def capture_component(probe):
    try:
        return probe()
    except (AssertionError, StopIteration, subprocess.CalledProcessError) as error:
        return {"failure": str(error) or "no settled frame"}


def capture_components(window, at, reduced, binary, folder, group="all"):
    report = {}

    if group == "panels":
        from panel_capture import inspect_panels
        return inspect_panels(window, at, reduced)
    if group == "picture":
        return {"pictureToolbar": capture_component(lambda: picture_toolbar(window, at, reduced))}
    if group == "menus":
        report["customizeSwatch"] = capture_component(lambda: customize_swatch(window, at, reduced))
        x11.keys("Escape")
        report["composerModelAbove"] = capture_component(lambda: composer_model(window, at, reduced))
        x11.keys("Escape")
        report["composerContextAbove"] = capture_component(lambda: composer_context(window, at, reduced))
        return report

    def verify(name, samples, duration, curve, *, measure=paint_progress, **options):
        progress = []
        try:
            progress = measure(samples)
            report[name] = assert_progress(progress, duration, curve, reduced, **options)
        except AssertionError as error:
            report[name] = {"samples": progress, "failure": str(error)}
        except StopIteration:
            report[name] = {"samples": progress, "failure": "no settled frame"}

    geometry = x11.attributes(window)
    # Only the callout is exposed through AT-SPI during the Tour. Scan the
    # sidebar where its Connected Folders outline will be painted.
    tour_region = (0, 0, min(420, geometry.width), geometry.height)

    x11.keys("Control_L+comma")
    tabs = at.named("Settings Pages", "page tab list")
    about = at.named("About", "page tab", tabs)
    appearance = at.named("Appearance", "page tab", tabs)
    providers = at.named("AI Providers", "page tab", tabs)
    at.activate(appearance)
    at.named("Appearance", "scroll pane")
    geometry = x11.attributes(window)
    away = (geometry.x + geometry.width - 5, geometry.y + geometry.height // 2)
    x11.move(*away)
    time.sleep(.35)

    x, y, width, height = extents(at, providers)
    probe = (x - geometry.x + width - 26, y - geometry.y + height // 2 - 3, 8, 6)
    samples = frames(window, probe, lambda: x11.move(x + width - 18, y + height // 2))
    verify("settingsTabHover", samples, 140, EASE_OUT, max_rms=.010)
    x11.move(*away)
    time.sleep(.2)

    at.activate(about)
    version = at.eventually("About version label", lambda: next((
        node for node in at.tree() if node.getRoleName() == "label"
        and node.name.startswith("Version ")
    ), None))
    vx, vy, vw, vh = extents(at, version)
    version_region = (vx - geometry.x - 8, vy - geometry.y - 8, vw + 16, vh + 22)
    # On Appearance this patch of the page is empty, so the About glyphs
    # can be separated from the rail, panel chrome and pointer paint.
    at.activate(appearance)
    time.sleep(.3)
    samples = frames(window, version_region, press(at, about), .7)
    try:
        report["settingsPage"] = settings_page_paint(samples, *version_region[2:], reduced)
    except (AssertionError, StopIteration) as error:
        report["settingsPage"] = {"failure": str(error) or "no settled frame"}

    credits = at.named("Icon Credits", "button")
    at.activate(credits)
    time.sleep(.45)
    cx, cy, cw, ch = extents(at, credits)
    caret_region = (cx - geometry.x + 4, cy - geometry.y + ch // 2 - 10, 21, 20)
    x11.move(*away)
    time.sleep(.25)
    hover = frames(window, caret_region, lambda: x11.move(cx + cw // 2, cy + ch // 2),
                   keep_baseline=True)
    verify("settingsDisclosureCaretOpacity", hover, 120, EASE,
           measure=lambda samples: caret_opacity(samples, caret_region[2]), max_rms=.055,
           distinguish_linear=True)
    x11.move(cx + cw // 2, cy + ch // 2)
    time.sleep(.2)
    caret = frames(window, caret_region, press(at, credits))
    verify("settingsDisclosureCaret", caret, 180, SMOOTH,
           measure=lambda samples: caret_progress(samples, *caret_region[2:]), max_rms=.07,
           distinguish_linear=True)
    at.activate(credits)
    time.sleep(.35)
    _, cy, _, ch = extents(at, credits)
    # The top line of the disclosure body keeps its position while the
    # opening clip below it grows. Read its opacity on the collapse.
    page_x, _, page_width, _ = extents(at, at.named("About", "scroll pane"))
    region = (page_x + 32, cy + ch + 5, min(page_width - 64, 300), 16)
    samples = frames(window, region, press(at, credits))
    verify("settingsDisclosure", samples, 180, EASE_OUT)

    at.activate(at.named("AI Models", "page tab", tabs))
    picker = at.named("Worker Model", "combo box")
    at.eventually("Worker Model trigger is available",
                  lambda: at.has_state(picker, at.at.STATE_SENSITIVE))
    at.activate(picker)
    field = at.named("Search Models", "entry")
    x, y, w, _ = extents(at, field)
    assert w > 40, (x, y, w)
    # Include the catalog border above and to the left of its search field.
    region = (x - 12, y - 12, min(w, 180), 36)
    time.sleep(.35)
    x11.keys("Escape")
    time.sleep(.25)
    verify(
        "settingsCatalogEntrance", frames(window, region, press(at, picker)),
        150, SMOOTH,
    )
    verify(
        "settingsCatalogExit", frames(window, region, lambda: x11.keys("Escape", delay=0)),
        110, EASE_OUT,
    )
    if group == "settings":
        return report
    at.activate(at.named("About", "page tab", tabs))
    start = at.named("Take the Tour", "button")
    at.activate(start)
    advance = at.named("Start Tour", "button")
    time.sleep(.4)
    card = at.named("AmpleFile", "dialog")
    card_x, card_y, card_width, card_height = extents(at, card)
    assert card_width > 80 and card_height > 60
    region = (card_x + 35, card_y + 29, min(card_width - 70, 220), 58)
    samples = frames(window, region, press(at, advance), .65)
    if not reduced and len(samples) >= 3:
        # The old body is repainted at the new card's position for the exit.
        # Use that first presentation as the outgoing paint endpoint, since
        # the previous step's layout can place the card several pixels away.
        alignment = samples[1][0]
        samples = [(ms - alignment, raw) for ms, raw in samples[1:]]
    verify("tourStep", samples, 180, SMOOTH, reversed_curve=True, max_rms=.060)
    next_button = at.named("Next", "button", at.named("Connect Any Folder", "dialog"))
    outline_samples = frames(window, tour_region, press(at, next_button), .85)
    at.named("Connected Folders", "dialog")
    verify("tourOutline", outline_samples, 180, EASE_OUT, measure=outline_progress, max_rms=.040)
    at.activate(at.named("Skip", "button"))
    report["customizeSwatch"] = capture_component(lambda: customize_swatch(window, at, reduced))
    if "failure" in report["customizeSwatch"]:
        x11.keys("Escape")
    report["versionHistory"] = capture_component(lambda: review_dialog(window, at, reduced, binary, folder))
    x11.keys("Escape")
    report["composerModelAbove"] = capture_component(lambda: composer_model(window, at, reduced))
    x11.keys("Escape")
    report["composerContextAbove"] = capture_component(lambda: composer_context(window, at, reduced))
    x11.keys("Escape")
    report["pictureToolbar"] = capture_component(lambda: picture_toolbar(window, at, reduced))
    return report
