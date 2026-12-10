"""Check the changed pixels and controls in isolated visual-driver captures."""
import argparse
from collections import Counter
from itertools import groupby
import json
from pathlib import Path

from PIL import Image


class Capture:
    def __init__(self, folder, state):
        self.rows = json.loads((folder / f"{state}.json").read_text())
        with Image.open(folder / f"{state}.png") as image:
            self.image = image.convert("RGB")

    def box(self, name, roles=(), *, after_x=0):
        for row in self.rows:
            if (row["showing"] and row["mapped"] and row["box"] and row["box"][0] >= after_x
                    and row["name"].startswith(name) and (not roles or row["role"] in roles)):
                return row["box"]
        raise AssertionError(f"Missing visible control {name!r} with roles {roles}")

    def pixels(self, box):
        x, y, w, h = box
        return (self.image.getpixel((left, top)) for top in range(y, y + h)
                for left in range(x, x + w))


def ink(capture, box, background):
    return sum(max(abs(ink - fill) for ink, fill in zip(pixel, background))
               for pixel in capture.pixels(box))


def assert_ellipsis(capture, box):
    x, y, w, h = box
    background = capture.image.getpixel((x, y))
    color = capture.image
    occupied = (any(
        max(abs(ink - fill) for ink, fill in zip(color.getpixel((left, top)), background)) > 75
        for top in range(y, y + h)
    ) for left in range(x, x + w))
    bands = [(occupied, len(list(columns))) for occupied, columns in groupby(occupied)]
    widths = [width for occupied, width in bands if occupied]
    assert len(widths) >= 6 and max(widths[-3:]) <= 4, (box, bands)
    assert bands[0][0] is False and bands[-1][0] is False, (box, bands)


def check_brand(folder):
    reference = Capture(folder / "release", "first-launch")
    rust = Capture(folder / "rust", "first-launch")
    file_window = Capture(folder / "rust", "list-selection")
    x, _, width, _ = file_window.box("AmpleFile", ("label", "static"))
    menu_x, *_ = file_window.box("File", ("menu item", "button"))
    assert 24 < width and x + width <= menu_x
    old_x, _, old_width, _ = reference.box("AmpleFile", ("static",))
    ref_bg = reference.image.getpixel((600, 5))
    rust_bg = rust.image.getpixel((600, 5))
    assert ref_bg == rust_bg, (ref_bg, rust_bg)
    assert max(rust.image.getpixel((600, 43))) < max(rust_bg), "Welcome backdrop was absent below the menu"
    ref_ink = ink(reference, (old_x, 4, old_width, 30), ref_bg)
    rust_ink = ink(rust, (x + 32, 4, width - 36, 30), rust_bg)
    assert 0.85 <= rust_ink / ref_ink <= 1.2, (rust_ink, ref_ink)


def check_panel(folder):
    panel = Capture(folder / "rust", "info-connected")
    reference = Capture(folder / "release", "info-connected")
    for label, centered in (("Research Atlas", True), ("Automations", False)):
        counts = []
        for app in (reference, panel):
            x, y, w, h = app.box(label, ("heading", "button"), after_x=1100)
            start = x + w // 2 - 85 if centered else x
            background = app.image.getpixel((x + w - 24, y + 4))
            counts.append(ink(app, (start, y, 170 if centered else 120, h), background))
        assert 0.84 <= counts[1] / counts[0] <= 1.22, (label, counts)
    fills = []
    for app in (reference, panel):
        x, y, w, _ = app.box("History", ("page tab", "button"), after_x=1100)
        fills.append(app.image.getpixel((x + w - 10, y + 4)))
    assert max(abs(a - b) for a, b in zip(*fills)) <= 2, fills


def check_completion_fill(folder, theme):
    fills = []
    for side in ("release", "rust"):
        app = Capture(folder / side, "go-to-folder")
        x, y, _, _ = app.box("Completions", ("list box",))
        fills.append(app.image.getpixel((x + 2, y + 2)))
    expected = (25, 25, 28) if theme == "dark" else (245, 245, 247)
    assert fills == [expected, expected], (theme, fills)


def check_color(folder):
    sample = Capture(folder / "rust", "custom-color")
    reference = Capture(folder / "release", "custom-color")
    label = "Choose Connected Folder Color"
    x, y, w, h = sample.box(label, ("button", "color chooser"))
    old_x, old_y, old_w, old_h = reference.box(label, ("button", "color chooser"))
    assert abs(x + w - (old_x + old_w)) <= 3 and abs(y - old_y) <= 4 and abs(h - old_h) <= 2
    assert Counter(sample.pixels((x + 3, y + 4, 22, h - 8)))[(14, 116, 144)] > 15


def check_ready(folder):
    app = Capture(folder / "rust", "settings-ai-providers")
    status = app.box("Pi, Ready", ("label",))
    assert sum(b - r > 70 and g > r + 40 for r, g, b in app.pixels(status)) > 15


def check_outline(folder, state, control):
    app = Capture(folder / "rust", state)
    x, y, w, h = app.box(control, ("button", "toggle button"))
    edge = app.image.getpixel((x + w // 2, y + h))
    surface = app.image.getpixel((x + w // 2, y + h + 5))
    assert 3 <= surface[0] - edge[0] <= 48, (state, edge, surface)


def check_run(run):
    scale = json.loads((run / "text-scale.json").read_text())["text_scale"]
    results = []
    for folder in sorted((run / "raw").iterdir()):
        theme = folder.name
        check_brand(folder)
        check_completion_fill(folder, theme)
        check_color(folder)
        check_ready(folder)
        Capture(folder / "rust", "history").box("Undo Before the field visit")
        if theme == "light":
            check_panel(folder)
            check_outline(folder, "trash", "Empty Trash")
            if scale == 1.2:
                check_outline(folder, "settings-file-manager", "Choose Files in Other Apps")
        for state in ("list-selection", "icons-selection"):
            app = Capture(folder / "rust", state)
            x, y, w, h = app.box("Summary of observations", ("table cell", "list item"))
            if state == "list-selection":
                assert_ellipsis(app, (x + 25, y + 2, w - 27, h - 4))
            else:
                assert_ellipsis(app, (x + 4, y + 101, w - 8, 16))
        results.append((scale, theme))
        print(f"{theme} {scale:.1f} passed")
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", type=Path, nargs="+")
    args = parser.parse_args()
    checked = {mode for run in args.runs for mode in check_run(run)}
    assert checked == {(scale, theme) for scale in (1.0, 1.2) for theme in ("light", "dark")}, checked


if __name__ == "__main__":
    main()
