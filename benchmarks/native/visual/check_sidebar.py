"""Check sidebar geometry from the live Chromium and GPUI layouts."""
import argparse
import csv
import json
from pathlib import Path
import re

from PIL import Image, ImageDraw


def load(directory, name):
    return json.loads((directory / name).read_text())


def sidebar(rows):
    return next(row for row in rows if row["name"] == "Sidebar" and row["role"] == "landmark"
                and row["mapped"] and row["showing"])


def controls(rows, root):
    path = root["path"]
    return {row["name"]: row["box"] for row in rows
            if row["path"][:len(path)] == path and row["role"] == "button"
            and row["box"] and row["showing"] and row["mapped"]}


def measurement(name, part, reference, native, origin):
    released = [reference[0], reference[1], reference[2]]
    actual = [native[0] - origin[0], native[1] - origin[1], native[2]]
    delta = [round(gpui - chromium, 3) for chromium, gpui in zip(released, actual)]
    return {"name": name, "part": part, "reference": released, "native": actual, "delta": delta}


def foreground_pixels(image, box):
    x, y, w, h = map(round, box)
    colors = image.crop((x, y, x + w, y + h)).getcolors(w * h)
    _, background = max(colors)
    return sum(count for count, color in colors
               if max(abs(a - b) for a, b in zip(color, background)) >= 24)


def chat_actions_visible(image, box):
    x, y, w, h = box
    dots = (x + 5, y + h // 2 - 2, w - 10, 4)
    return foreground_pixels(image.convert("RGB"), dots) >= 6


def check_chat_actions(path, box):
    for shot, visible in (("sidebar.png", False), ("sidebar-hover.png", True)):
        with Image.open(path / shot) as image:
            if chat_actions_visible(image, box) != visible:
                raise ValueError(f"{path.name} Chat Actions visibility differs in {shot}")


def ink_bottom(image, box):
    x, y, w, h = map(round, box)
    rows = [line for line in range(y, y + h)
            if foreground_pixels(image, (x, line, w, 1))]
    return max(rows)


def heading_sample(name, released, native, release_image, rust_image, old_origin, origin):
    weight, *rgb = native["style"]
    expected_rgb = list(map(int, re.findall(r"\d+", released["color"])))
    if weight != int(released["fontWeight"]) or rgb != expected_rgb:
        raise ValueError(f"{name} expected {released['fontWeight']}/{expected_rgb}, got {weight}/{rgb}")
    old_box = released["box"]
    frame_box = [old_box[0] + old_origin[0], old_box[1] + old_origin[1], *old_box[2:]]
    old_y = ink_bottom(release_image, frame_box) - old_origin[1]
    new_y = ink_bottom(rust_image, native["heading-title"]) - origin[1]
    return [measurement(name, "heading ink bottom", [0, old_y, 0, 0],
                        [origin[0], new_y + origin[1], 0, 0], origin)]


def check(root, scale):
    release, rust = root / "release", root / "rust"
    reference, native = (load(path, "sidebar-layout.json") for path in (release, rust))
    if float(reference["scale"]) != scale:
        raise ValueError(f"Expected scale {scale}, got {reference['scale']!r}")
    old_root, new_root = (sidebar(load(path, "sidebar.json")) for path in (release, rust))
    origin = new_root["box"]
    live = controls(load(rust, "sidebar.json"), new_root)
    output = [measurement("Sidebar", "box", [0, 0, reference["width"], 0], origin, origin)]
    with Image.open(rust / "sidebar.png") as capture:
        image = capture.convert("RGB")
    with Image.open(release / "sidebar.png") as capture:
        release_image = capture.convert("RGB")
    by_id = {row["id"]: row for row in native}
    used = set()
    for released in reference["controls"]:
        classes = set(released["classes"].split())
        name = released["name"]
        if (part := released.get("part")) or "fm-sidebar-heading" in classes:
            part = part or "heading"
            output.append(measurement(name, part, released["box"],
                                      by_id[f'Name("{name}")'][part], origin))
            if part == "heading-title":
                output.extend(heading_sample(name, released, by_id[f'Name("{name}")'],
                                             release_image, image, old_root["box"], origin))
            continue
        if not classes.intersection({"fm-sidebar-item", "fm-sidebar-caret", "fm-chats-disclosure",
                                     "fm-heading-add", "fm-update-button", "fm-update-hide",
                                     "fm-eject", "fm-chats-limit"}):
            continue
        actual_name = "Hide Chats" if "fm-chats-disclosure" in classes else name
        actual = live.get(actual_name)
        if actual is None or actual_name in used:
            raise ValueError(f"Expected exactly one Rust sidebar control for {name}")
        used.add(actual_name)
        output.append(measurement(name, "box", released["box"], actual, origin))
        if "fm-chats-disclosure" in classes:
            output.append(measurement(name, "heading-chevron", released["glyph"],
                                      by_id['Name("Chats")']["heading-chevron"], origin))
            chat = by_id['Name("Chats")']
            before, after = released["box"].copy(), actual.copy()
            before[0] += 4
            after[0] += 4
            before[2] = released["glyph"][0] - before[0] - 4
            after[2] = chat["heading-chevron"][0] - after[0] - 4
            output.extend(heading_sample(name, {**released, "box": before},
                                         {**chat, "heading-title": after},
                                         release_image, image, old_root["box"], origin))
        if "icon" not in released:
            continue
        y, bottom = actual[1], actual[1] + actual[3]
        matching = [row for row in native if "icon" in row
                    and y <= row["icon"][1] + row["icon"][3] / 2 < bottom]
        if len(matching) != 1:
            raise ValueError(f"Expected one painted Rust row for {name}, got {len(matching)}")
        for part in ("icon", "glyph", "title"):
            output.append(measurement(name, part, released[part], matching[0][part], origin))
        if foreground_pixels(image, matching[0]["title"]) < 6:
            raise ValueError(f"The Rust label for {name} produced no visible text")
    if extras := live.keys() - used - {"Filter Chats"}:
        raise ValueError(f"Unexpected Rust controls: {', '.join(sorted(extras))}")
    for path in (release, rust):
        load(path, "sidebar-actions.json")
    first_action = next(row["name"] for row in reference["controls"]
                        if "fm-chat-more" in row["classes"].split())
    check_chat_actions(release, controls(load(release, "sidebar.json"), old_root)[first_action])
    check_chat_actions(rust, live[first_action])
    output.extend(surfaces(reference, load(rust, "sidebar.json"), origin))
    if reference.get("info"):
        output.extend(composer_controls(load(release, "sidebar.json"), load(rust, "sidebar.json"),
                                        old_root["box"], origin))
    surface_offset = origin[1] - old_root["box"][1]
    for row in output:
        row["screen_y_delta"] = round(row["delta"][1] + surface_offset, 3)
    return output, old_root["box"], origin


def surfaces(reference, nodes, origin):
    # Measure shared controls in their normal flow with the released Browser
    # capsule projected out. Its button, padding and gap occupy a live 44 px.
    candidates = [node for node in nodes if node["box"] and node["showing"] and node["mapped"]]
    rows = []
    for surface in ("toolbar", "info"):
        for released in reference.get(surface, ()):
            classes = released["classes"].split()
            name = released["name"]
            if name == "Browser" or "fm-title-text" in classes or "fm-pv" in classes:
                continue
            if not name:
                if "fm-search" in classes:
                    name = "Search"
                else:
                    continue
            native_names = (name,)
            if name == "Search":
                folder = next(item["name"] for item in reference["toolbar"] if item["classes"] == "fm-title")
                native_names = (name, "Search " + folder)
            matches = [node["box"] for node in candidates if node["name"] in native_names
                       and (228 <= node["box"][0] < 1120 and 40 <= node["box"][1] < 96
                            if surface == "toolbar" else node["box"][0] >= 1120 and node["box"][1] >= 39)]
            if len(matches) != 1:
                raise ValueError(f"{surface}: expected one control for {name}, got {matches}")
            part = surface
            if "fm-suggest" in classes or "fm-send" in classes:
                part = "Info composer"
            rows.append(measurement(name, part, released["box"], matches[0], origin))
            if surface == "toolbar" and name in ("Icons", "List", "Action"):
                box = released["box"].copy()
                box[0] += reference["browserSlot"]
                rows.append(measurement(name, "toolbar projected", box, matches[0], origin))
    return rows


def composer_controls(release, native, old_origin, origin):
    rows = []
    for label in ("Message the Worker", "Change the model saved for "):
        old, new = (next(row["box"] for row in nodes
                         if row["mapped"] and row["showing"] and row["box"]
                         and row["box"][0] >= 1120 and row["name"].startswith(label))
                    for nodes in (release, native))
        box = [old[0] - old_origin[0], old[1] - old_origin[1], *old[2:]]
        rows.append(measurement(label.strip(), "Info composer", box, new, origin))
    return rows


def pair(path, release_box, rust_box, output, shot):
    crops = []
    for build, box in (("release", release_box), ("rust", rust_box)):
        left, top, width, height = box
        with Image.open(path / build / shot) as image:
            crops.append(image.crop((left, top, left + width, top + height)).convert("RGB"))
    gap, header = 10, 24
    combined = Image.new("RGB", (crops[0].width + crops[1].width + gap,
                                max(crop.height for crop in crops) + header), "#191c20")
    labels = ImageDraw.Draw(combined)
    left = 0
    for caption, crop in zip(("Linux 0.4.1", "Rust sidebar"), crops):
        labels.text((left + 10, 6), caption, fill="white")
        combined.paste(crop, (left, header))
        left += crop.width + gap
    combined.save(output, optimize=True)


def report(name, measurements):
    raw = [row for row in measurements if row["part"] != "toolbar projected"]
    projected = [row for row in measurements if row["part"] == "toolbar projected"]
    violations = [row for row in raw if any(abs(d) > 2 for d in row["delta"])]
    screen_violations = [row for row in raw if abs(row["screen_y_delta"]) > 2 and row not in violations]
    print(f"{name}: {len(raw) - len(violations)}/{len(raw)} within 2 px from the surface edge, "
          f"{len(raw) - len(violations) - len(screen_violations)}/{len(raw)} with screen y included")
    for row in violations:
        print(f"  {row['name']} {row['part']}: {row['delta']}")
    for row in projected:
        print(f"  {row['name']} {row['part']}: {row['delta']}")
    for row in screen_violations:
        print(f"  {row['name']} {row['part']} screen y: {row['screen_y_delta']}")
    return len(violations) + len(screen_violations)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("standard", type=Path)
    parser.add_argument("large", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    results = {}
    for scale, run in ((1, args.standard), (1.2, args.large)):
        for theme in ("light", "dark"):
            name = f"{theme}-{scale}"
            root = run / "raw" / theme
            results[name], left, right = check(root, scale)
            pair(root, left, right, args.output / f"{name}.png", "sidebar.png")
            pair(root, left, right, args.output / f"{name}-hover.png", "sidebar-hover.png")
    with (args.output / "geometry.tsv").open("w", encoding="utf-8", newline="") as table:
        writer = csv.writer(table, delimiter="\t", lineterminator="\n")
        writer.writerow(("variant", "element", "part", "release x", "release y", "release width",
                         "Rust x", "Rust y", "Rust width", "x delta", "y delta", "width delta",
                         "screen y delta"))
        for name, rows in results.items():
            for row in rows:
                writer.writerow((name, row["name"], row["part"], *row["reference"],
                                 *row["native"], *row["delta"], row["screen_y_delta"]))
    return int(bool(sum(report(name, rows) for name, rows in results.items())))


if __name__ == "__main__":
    raise SystemExit(main())
