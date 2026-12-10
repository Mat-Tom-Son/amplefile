"""Build 2× crops from paired sidebar-state screenshots."""
import argparse
from collections import Counter
import csv
from pathlib import Path

from PIL import Image, ImageDraw

from check_sidebar import controls, load, sidebar


def center(box):
    x, y, width, height = box
    return x + width / 2, y + height / 2


def crops(root, output, name):
    release, rust = root / "release", root / "rust"
    reference = load(release, "sidebar-layout.json")
    native = load(rust, "sidebar-layout.json")
    nodes = load(rust, "sidebar.json")
    live = controls(nodes, sidebar(nodes))
    offset = reference["origin"]
    pairs = []

    def add(label, released, actual, shot="sidebar.png"):
        x, y, w, h = released
        pairs.append((label, (x + offset[0], y + offset[1], w, h), actual, shot))

    for row in reference["controls"]:
        classes = row["classes"].split()
        label = row["name"]
        if "fm-chat-more" in classes and not any(pair[0] == "Chat Actions on hover" for pair in pairs):
            add("Chat Actions on hover", centered(row["box"], 14), centered(live[label], 14), "sidebar-hover.png")
        if "fm-heading-add" in classes and "fm-chat-more" not in classes:
            add(label, centered(row["box"], 14), centered(live[label], 14))
        if "fm-chats-disclosure" in classes:
            actual = next(item["heading-chevron"] for item in native if "heading-chevron" in item)
            add("Chats chevron", row["glyph"], actual)
        if "icon" not in row or "glyph" not in row:
            continue
        bounds = live[label]
        actual = next(item for item in native if "icon" in item
                      and bounds[1] <= center(item["icon"])[1] < bounds[1] + bounds[3])
        add(label, row["glyph"], actual["glyph"])
    caret = next(row for row in reference["controls"] if "fm-sidebar-caret" in row["classes"])
    add("Connected Folder caret", centered(caret["box"], 11), centered(live[caret["name"]], 11))
    for row in reference["toolbar"]:
        if "glyph" not in row or row["name"] == "Browser":
            continue
        label = row["name"] or "Search"
        box = window_control(nodes, label, toolbar=True)
        add(label, row["glyph"], centered(box, row["glyph"][2]))
    for row in reference["info"]:
        if "glyph" not in row or not row["name"]:
            continue
        label = row["name"]
        actual = window_control(nodes, label, toolbar=False)
        # Icon offsets are measured from each control's own left edge.
        delta = row["glyph"][0] - row["box"][0]
        glyph = [actual[0] + delta, centered(actual, row["glyph"][3])[1], *row["glyph"][2:]]
        add(label, row["glyph"], glyph)
    return render(pairs, release, rust, output, name)


def window_control(nodes, label, toolbar):
    return next(node["box"] for node in nodes if node["showing"] and node["mapped"] and node["box"]
                and (228 <= node["box"][0] < 1120 and 40 <= node["box"][1] < 96
                     if toolbar else node["box"][0] >= 1120 and node["box"][1] >= 39)
                and (node["name"] == label or label == "Search" and node["name"].startswith("Search ")))


def centered(box, size):
    x, y = center(box)
    return [x - size / 2, y - size / 2, size, size]


def foreground(image):
    pixels = list(image.get_flattened_data() if hasattr(image, "get_flattened_data") else image.getdata())
    background = Counter(pixels).most_common(1)[0][0]
    strength = [max(abs(a - b) for a, b in zip(pixel, background)) for pixel in pixels]
    peak = max(strength)
    points = [(i % image.width, i // image.width) for i, value in enumerate(strength)
              if peak and value >= max(8, peak * 0.25)]
    if not points:
        return 0, 0, 0.0
    x, y = zip(*points)
    return max(x) - min(x) + 1, max(y) - min(y) + 1, round(sum(strength) / peak, 2)


def render(pairs, release, rust, output, name):
    images = {}
    for shot in ("sidebar.png", "sidebar-hover.png"):
        images[shot] = []
        for root in (release, rust):
            with Image.open(root / shot) as image:
                images[shot].append(image.convert("RGB"))
    grid = Image.new("RGB", (370, 26 + len(pairs) * 49), "#24272b")
    draw = ImageDraw.Draw(grid)
    draw.text((12, 6), "Icon at 2x", fill="white")
    draw.text((237, 6), "0.4.1", fill="white")
    draw.text((307, 6), "Rust", fill="white")
    measurements = []
    for i, (label, old, new, shot) in enumerate(pairs):
        top = 26 + 49 * i
        sample = [name, label]
        draw.text((12, top + 16), label[:34], fill="white")
        for image, box, left in zip(images[shot], (old, new), (226, 298)):
            x, y, w, h = box
            measured = image.crop((round(x), round(y), round(x + w), round(y + h)))
            sample.extend(foreground(measured))
            cx, cy = center(box)
            sample.append("#%02x%02x%02x" % image.getpixel((round(cx), round(cy))))
            zoom = image.crop((round(cx) - 12, round(cy) - 12,
                               round(cx) + 12, round(cy) + 12))
            grid.paste(zoom.resize((48, 48), Image.Resampling.NEAREST), (left, top))
        measurements.append(sample)
    grid.save(output / (name + "-glyphs.png"), optimize=True)
    pair_surfaces(images["sidebar.png"], release, rust, output, name)
    return measurements


def pair_surfaces(images, release, rust, output, name):
    windows = [sidebar(load(build, "sidebar.json"))["box"] for build in (release, rust)]
    for surface, left, width in (("toolbar", 228, 892), ("info", 1120, 320)):
        height = 56 if surface == "toolbar" else min(box[3] for box in windows)
        canvas = Image.new("RGB", (2 * width + 10, 24 + height), "#24272b")
        draw = ImageDraw.Draw(canvas)
        for index, (image, box, title) in enumerate(zip(images, windows, ("Linux 0.4.1", "Rust"))):
            x = index * (width + 10)
            top = box[1]
            draw.text((x + 10, 6), title, fill="white")
            canvas.paste(image.crop((left, top, left + width, top + height)), (x, 24))
        canvas.save(output / f"{name}-{surface}.png", optimize=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("standard", type=Path)
    parser.add_argument("large", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    with (args.output / "ink.tsv").open("w", newline="", encoding="utf-8") as table:
        writer = csv.writer(table, delimiter="\t", lineterminator="\n")
        writer.writerow(("variant", "control", "release ink width", "release ink height",
                         "release area", "release center", "Rust ink width", "Rust ink height",
                         "Rust area", "Rust center"))
        for size, run in ((1, args.standard), (1.2, args.large)):
            for theme in ("light", "dark"):
                writer.writerows(crops(run / "raw" / theme, args.output, f"{theme}-{size}"))


if __name__ == "__main__":
    main()
