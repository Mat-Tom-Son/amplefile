"""Curve and endpoint checks for grouped Settings and Tour captures."""
import math
import json
import os
from pathlib import Path
import time

from capture import DamageRecorder, changes, css_bezier, pixels, shade, x11

SMOOTH = ((0.2, 0.), (0., 1.))
EASE_OUT = ((0., 0.), (0.58, 1.))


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


def frames(window, region, action, seconds=.42):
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
        while recorder.next(started + seconds):
            elapsed = (time.monotonic() - started) * 1000.
            frame = read()
            if frame != result[-1][1]:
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


def assert_progress(samples, duration, bezier, reduced, *, reversed_curve=False, max_rms=.095):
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

    def expected(ms, start):
        t = max(0., min(1., (ms - start) / duration))
        if reversed_curve:
            return 1. - css_bezier(1. - t, *bezier)
        return css_bezier(t, *bezier)

    final = next(ms for ms, value in samples if ms > moving[-1][0] and value >= .965)
    times = range(max(-20, int(final - duration - 42)), int(moving[0][0]) + 1)
    assert times, ("clock fit has no feasible endpoint", samples)
    start = min(times, key=lambda offset: sum((value - expected(ms, offset)) ** 2
                                             for ms, value in moving + [(final, 1.)]))
    comparisons = [(ms, value, round(expected(ms, start), 4))
                   for ms, value in moving + [(final, 1.)]]
    rms = math.sqrt(sum((actual - target) ** 2 for _, actual, target in comparisons)
                    / len(comparisons))
    assert rms < max_rms, ("curve differs from 0.4.1", start, rms, comparisons, samples)
    return {"samples": samples, "predicted": comparisons, "rms": round(rms, 4)}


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
    note = at.named("Parity note.txt", "list item")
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


def composer_model(window, at, reduced):
    at.activate(at.named("Planning — Fixture", "button"))
    trigger = at.named("Model, Fixture Model", "button")
    click = press(at, trigger)
    _, trigger_y, _, _ = extents(at, trigger)
    click()
    x, y, width, height = extents(at, at.named("Chat Models", "list box"))
    assert width > 20 and height > 20 and y + height < trigger_y, (x, y, width, height, trigger_y)
    geometry = x11.attributes(window)
    region = (x - geometry.x + 6, y - geometry.y + 4, min(140, width - 6), min(40, height - 4))
    close = lambda: x11.keys("Escape", delay=0)
    close()
    at.eventually("Chat Models removed from the tree", lambda: not any(
        node.name == "Chat Models" and node.getRoleName() == "list box" for node in at.tree()
    ))
    time.sleep(.4)
    opening = frames(window, region, click, .7)
    at.named("Chat Models", "list box")
    closing = frames(window, region, close, .55)
    result = {"menuBottom": y + height, "triggerTop": trigger_y}
    try:
        result["enter"] = assert_progress(flat_progress(opening, *region[2:]),
                                          150, SMOOTH, reduced, max_rms=.045)
        result["exit"] = assert_progress(flat_progress(closing, *region[2:]),
                                         110, EASE_OUT, reduced, max_rms=.043)
    except (AssertionError, StopIteration) as error:
        result["failure"] = str(error) or "no settled frame"
    return result


def capture_components(window, at, reduced, binary, folder):
    report = {}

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
    try:
        report["versionHistory"] = review_dialog(window, at, reduced, binary, folder)
    except (AssertionError, StopIteration) as error:
        report["versionHistory"] = {"failure": str(error) or "no settled frame"}
    x11.keys("Escape")
    try:
        report["composerModelAbove"] = composer_model(window, at, reduced)
    except (AssertionError, StopIteration) as error:
        report["composerModelAbove"] = {"failure": str(error) or "no settled frame"}
    return report
