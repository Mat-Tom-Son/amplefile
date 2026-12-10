"""Presented pixel checks for the Info panel's Automations and tabs."""
import time

from capture import pixels, x11
from dialog_lane import (EASE, EASE_OUT, SMOOTH, assert_progress, caret_progress,
                         crop_frames, extents, frames, paint_progress)


def inspect_panels(window, at, reduced):
    tile = at.named("Customize", "button")
    heading = at.named("Automations", "button")
    switch_name = "Organize New Files"
    switch = at.named(switch_name, "toggle button")
    history = at.named("History", "page tab")
    away = (650, 720)
    x11.move(*away)
    time.sleep(.25)
    report = {}

    def check(name, verify):
        try:
            report[name] = verify()
        except (AssertionError, StopIteration) as error:
            report[name] = {"failure": str(error) or "no settled frame"}

    def hover(node, duration, inset):
        x, y, width, height = extents(at, node)
        point = (x + width - inset, y + height // 2)
        rect = (point[0] - 2, point[1] - 2, 5, 5)
        x11.move(*away)
        time.sleep(.25)
        samples = frames(window, rect, lambda: x11.move(*point))
        return assert_progress(paint_progress(samples), duration, EASE_OUT, reduced,
                               max_rms=.085)

    check("infoTileHover", lambda: hover(tile, 110, 15))
    check("segmentHover", lambda: hover(history, 120, 15))
    check("automationHeadingHover", lambda: hover(heading, 120, 25))

    def pointer_button(down):
        x11.button(x11.display, 1, down, 0)
        x11.sync(x11.display, 0)

    def tile_press():
        x, y, width, height = extents(at, tile)
        row = (x - 4, y + height // 2, width + 8, 1)
        x11.move(x + width // 2, y + height // 2)
        time.sleep(.25)
        try:
            samples = frames(window, row, lambda: pointer_button(True))
            release = frames(window, row, lambda: (x11.move(*away), pointer_button(False)))
        finally:
            pointer_button(False)

        def edges(image):
            background = image[0]
            cols = [i for i in range(row[2]) if abs(image[i * 4] - background) > 5]
            assert cols, "Info tile missing"
            return cols[-1] - cols[0] + 1

        rest, held = edges(samples[0][1]), edges(samples[-1][1])
        assert abs(held - rest * .97) < 2., (rest, held)
        for name, actual in (("infoTileDown", samples), ("infoTileUp", release)):
            first, last = edges(actual[0][1]), edges(actual[-1][1])
            assert first != last
            progress = [(round(ms, 2), round((edges(image) - first) / (last - first), 4))
                        for ms, image in actual]
            check(name, lambda: assert_progress(progress, 160, SMOOTH, reduced, max_rms=.16))
        return {"restPx": rest, "heldPx": held}

    check("infoTileScale", tile_press)

    def caret_hover():
        x, y, width, height = extents(at, heading)
        rect = (x + width - 23, y + height // 2 - 8, 20, 16)
        x11.move(*away)
        time.sleep(.25)
        samples = frames(window, rect, lambda: x11.move(x + 90, y + height // 2))

        def ink(image):
            stride = rect[2] * 4
            return sum(abs(image[i] - image[i // stride * stride])
                       for i in range(0, len(image), 4))

        first, last = samples[0][1], samples[-1][1]
        rest_ink, hover_ink = ink(first) / .7, ink(last)
        assert min(rest_ink, hover_ink) > 100, "Automation caret is missing"
        samples_with_opacity = []
        for ms, image in samples:
            # The hover fill changes the caret's contrast independently of
            # its opacity. Estimate the opaque contrast on this frame's fill.
            fill = (image[0] - first[0]) / (last[0] - first[0]) if last[0] != first[0] else 0.
            opaque = rest_ink + (hover_ink - rest_ink) * fill
            alpha = ink(image) / opaque
            samples_with_opacity.append((round(ms, 2), round((alpha - .7) / .3, 4)))
        return assert_progress(samples_with_opacity, 120, EASE, reduced, max_rms=.10)

    check("automationCaretHover", caret_hover)

    def switch_motion():
        x11.move(*away)
        time.sleep(.25)
        x, y, width, height = extents(at, switch)
        track = (x + width - 12 - 34, y + (height - 20) // 2, 34, 20)
        samples = frames(window, track, lambda: at.activate(switch), seconds=.9)
        on = at.named(switch_name, "toggle button")
        assert at.has_state(on, at.at.STATE_PRESSED), "Automation never enabled"

        middle = 10 * 34 * 4

        def knob(image):
            columns = [i for i in range(34) if min(image[middle + i * 4:middle + i * 4 + 3]) > 225]
            assert columns, "white switch knob missing"
            return (columns[0] + columns[-1]) / 2

        start, end = knob(samples[0][1]), knob(samples[-1][1])
        assert abs(end - start - 14.) <= 1., (start, end)
        positions = [(round(ms, 2), round((knob(image) - start) / (end - start), 4))
                     for ms, image in samples]
        # The top-center paint of the track is above the knob.
        top = [4 * x + c for x in range(14, 20) for c in range(3)]
        check("switchFill", lambda: assert_progress(
            paint_progress(samples, top), 200, EASE, reduced, distinguish_linear=True))
        return assert_progress(positions, 200, EASE, reduced, max_rms=.085,
                               distinguish_linear=True)

    check("switchKnob", switch_motion)

    def collapse():
        x11.move(*away)
        time.sleep(.25)
        switch_row = extents(at, at.named(switch_name, "toggle button"))
        last = max((extents(at, node)[1] + extents(at, node)[3]
                    for node in at.tree() if node.getRoleName() == "toggle button"
                    and abs(extents(at, node)[0] - switch_row[0]) <= 1),
                   default=switch_row[1] + switch_row[3])
        x, y, width, height = extents(at, heading)
        # Probe a vertical band of the card outside the switches and text.
        right = switch_row[0] + switch_row[2] - 5
        body_top = y + height + 4
        rect = (right, body_top, 3, last + 2 - body_top)
        caret = (x + width - 23, y + height // 2 - 8, 20, 16)
        left = min(right, caret[0])
        region = (left, caret[1], max(right + 3, caret[0] + caret[2]) - left,
                  last + 2 - caret[1])
        closing = frames(window, region, lambda: at.activate(heading), seconds=.55)
        check("automationCaretRotation", lambda: assert_progress(
            caret_progress(crop_frames(closing, region, caret), *caret[2:]),
            180, SMOOTH, reduced, max_rms=.10))
        samples = crop_frames(closing, region, rect)
        before, after = samples[0][1], samples[-1][1]
        assert not any(node.name == switch_name for node in at.tree())
        offsets = [i for i in range(len(before)) if i % 4 != 3 and abs(before[i] - after[i]) >= 4]
        assert len(offsets) > 12, "Automation card region is missing"
        initial_extent = offsets[-1] // 12
        assert initial_extent > 30
        # A varying threshold derived from a still-visible top strip keeps
        # bounds independent of the opacity of a departing frame.
        top = [i for i in offsets if 2 <= i // 12 <= 5]
        opacity = paint_progress(samples, top)
        heights = []
        for (ms, image), (_, fade) in zip(samples, opacity):
            alpha = max(0., 1. - fade)
            visible = [i // 12 for i in offsets if alpha > .1 and
                       abs(image[i] - after[i]) >= .50 * alpha * abs(before[i] - after[i])]
            heights.append((round(ms, 2), 1. - max(visible, default=0) / initial_extent))
        check("automationBodyOpacity", lambda: assert_progress(
            opacity, 180, EASE_OUT, reduced, distinguish_linear=True))
        return assert_progress(heights, 180, SMOOTH, reduced, max_rms=.15,
                               distinguish_linear=True)

    check("automationBodyHeight", collapse)
    check("segmentThumb", lambda: segment_thumb(window, at, reduced))
    return report



def segment_thumb(window, at, reduced):
    panel = at.named("Panel", "page tab list")
    info = at.named("Info", "page tab", panel)
    history = at.named("History", "page tab", panel)
    x11.move(650, 720)
    time.sleep(.3)

    def trace():
        x, y, width, height = extents(at, panel)
        rect = (x, y + height - 5, width, 1)
        baseline = pixels(window, *rect)
        mid = width // 4 * 4
        color = baseline[mid:mid + 3]

        def position(image):
            # Read the solid thumb strip below the titles. Its color stays
            # fixed as it moves over the trough.
            matches = [column for column in range(width)
                       if max(abs(image[column * 4 + c] - color[c]) for c in range(3)) <= 2]
            assert len(matches) >= width // 3, "segmented thumb paint is missing"
            return (matches[0] + matches[-1]) / 2

        samples = frames(window, rect, lambda: at.activate(history), seconds=.55)
        start, end = position(samples[0][1]), position(samples[-1][1])
        assert abs(end - start - (width - 4) / 2) <= 1., (width, start, end)
        progress = [(round(ms, 2), round((position(image) - start) / (end - start), 4))
                    for ms, image in samples]
        result = assert_progress(progress, 260, SMOOTH, reduced, max_rms=.095,
                                 distinguish_linear=True)
        at.activate(info)
        time.sleep(.45)
        return {"width": width, "travelPx": end - start, **result}, rect, position, start, end

    full, rect, position, start, end = trace()
    interrupted = frames(window, rect, lambda: at.activate(history), seconds=.56,
                         followup=(.11, lambda: at.activate(info)))
    reversal = [(round(ms, 2), round((position(image) - start) / (end - start), 4))
                for ms, image in interrupted]
    maximum = max(value for _, value in reversal)
    assert abs(reversal[-1][1]) < .03, reversal
    if reduced:
        assert maximum > .97 and all(min(abs(value), abs(1. - value)) < .03
                                     for _, value in reversal), reversal
    else:
        assert .25 < maximum < .97, reversal
        apex = next(i for i, (_, value) in enumerate(reversal) if value == maximum)
        assert all(right[1] - left[1] <= .02
                   for left, right in zip(reversal[apex:], reversal[apex + 1:])), reversal

    x, y, width, height = extents(at, at.named("Resize the panel", "separator"))
    handle = (x + width // 2, y + height // 2)
    x11.drag(*handle, handle[0] + 100, handle[1])
    at.eventually("narrower segmented control", lambda: extents(at, panel)[2] < full["width"])
    x11.move(650, 720)
    time.sleep(.3)
    narrow, _, _, _, _ = trace()
    return {"standard": full, "narrow": narrow, "reversal": reversal}
