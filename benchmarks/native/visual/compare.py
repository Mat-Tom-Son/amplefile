"""Compare captured screen images and AT-SPI geometry."""
from collections import defaultdict
import csv
from fnmatch import fnmatchcase
import grp
import hashlib
import json
import os
import pwd
import re
import shutil
import subprocess
import unicodedata

from PIL import Image, ImageChops, ImageDraw

from atspi import on_screen
from fixture import HERE, write_json


def label(node):
    text = node["name"]
    if not text and node["role"] in ("static", "text", "label", "paragraph"):
        text = node["text"]
    return unicodedata.normalize("NFC", " ".join(text.split()))


def key(node):
    return node["role"], label(node)


def dimensions(lhs, rhs):
    return tuple(b - a for a, b in zip(lhs, rhs))


def assignment(cost):
    """Minimum-cost rectangular assignment using shortest augmenting paths."""
    n, m = len(cost), len(cost[0])
    row_dual, col_dual = [0] * (n + 1), [0] * (m + 1)
    column_match, predecessor = [0] * (m + 1), [0] * (m + 1)
    for row in range(1, n + 1):
        col = 0
        column_match[0] = row
        distance = [float("inf")] * (m + 1)
        used = [False] * (m + 1)
        while True:
            used[col] = True
            current_row = column_match[col]
            step, next_col = float("inf"), 0
            for candidate in range(1, m + 1):
                if used[candidate]:
                    continue
                reduced_cost = cost[current_row - 1][candidate - 1] - row_dual[current_row] - col_dual[candidate]
                if reduced_cost < distance[candidate]:
                    distance[candidate], predecessor[candidate] = reduced_cost, col
                if distance[candidate] < step:
                    step, next_col = distance[candidate], candidate
            for index in range(m + 1):
                if used[index]:
                    row_dual[column_match[index]] += step
                    col_dual[index] -= step
                else:
                    distance[index] -= step
            col = next_col
            if not column_match[col]:
                break
        while col:
            previous = predecessor[col]
            column_match[col] = column_match[previous]
            col = previous
    return [(row - 1, col - 1) for col, row in enumerate(column_match) if col and row]


def pair_groups(first, second):
    if not first or not second:
        return []
    if len(first) > len(second):
        return [(right, left) for left, right in pair_groups(second, first)]
    return assignment([[sum(map(abs, dimensions(a["box"], b["box"]))) for b in second] for a in first])


def font_sizes(node):
    sizes = set()
    for run in node.get("font_runs") or []:
        if not run["size"]:
            continue
        match = re.fullmatch(r"(\d+(?:\.\d+)?)\s*(pt|px)?", run["size"])
        if match:
            sizes.add(float(match[1]) * (0.75 if match[2] == "px" else 1))
    return sorted(sizes)


def visible(node):
    return node["showing"] and node["mapped"] and on_screen(node["box"])


def compare_elements(reference, rust, selected, tolerance):
    # A breadcrumb must never pair with a rail button bearing the same name.
    landmarks = [
        {label(node): node["path"] for node in nodes if visible(node)
         and node["role"] == "landmark" and label(node) in {"Sidebar", "Path"}}
        for nodes in (reference, rust)
    ]
    common = sorted(landmarks[0].keys() & landmarks[1].keys())
    groups = []
    for nodes, anchors in zip((reference, rust), landmarks):
        grouped = defaultdict(list)
        for node in filter(visible, nodes):
            region = next((name for name in common if
                           node["path"][:len(anchors[name])] == anchors[name]), "")
            grouped[(*key(node), region)].append(node)
        groups.append(grouped)
    rows = []
    for role, name, region in sorted(groups[0].keys() | groups[1].keys()):
        lhs, rhs = [group.get((role, name, region), []) for group in groups]
        # Anonymous structural boxes have no identity across toolkits.
        pairs = pair_groups(lhs, rhs) if name else []
        seen_left, seen_right = {i for i, _ in pairs}, {j for _, j in pairs}
        for i, j in pairs:
            reference_node, rust_node = lhs[i], rhs[j]
            delta = dimensions(reference_node["box"], rust_node["box"])
            ref_size, rust_size = map(font_sizes, (reference_node, rust_node))
            font_delta = None
            if ref_size and rust_size:
                font_delta = max(abs(a - b) for a, b in zip(ref_size, rust_size)) if len(
                    ref_size) == len(rust_size) else float("inf")
            passes = (max(map(abs, delta[:2])) <= tolerance["position_px"] and
                      max(map(abs, delta[2:])) <= tolerance["size_px"] and
                      (font_delta is None or font_delta <= tolerance["font_size_pt"]))
            rows.append({"status": "within" if passes else "outside", "role": role, "name": name, "region": region,
                         "reference": reference_node, "rust": rust_node, "delta": delta,
                         "max_px": max(map(abs, delta)), "ref_size": ref_size, "rust_size": rust_size,
                         "gated": selected(role, name)})
        for build, side, seen in (("reference", lhs, seen_left), ("rust", rhs, seen_right)):
            for i, node in enumerate(side):
                if i not in seen:
                    rows.append({"status": build + " only", "role": role, "name": name, "region": region, build: node,
                                 "gated": bool(name) and selected(role, name)})
    rows.sort(key=lambda row: ("max_px" not in row, -row.get("max_px", 0), row["role"], row["name"]))
    return rows


def markdown(text):
    return str(text).replace("|", "\\|").replace("\n", " ")


USER = pwd.getpwuid(os.getuid()).pw_name
GROUP = grp.getgrgid(os.getgid()).gr_name
ACCOUNT_FIELDS = {f"Owner, {USER}": "Owner, [account]", f"Group, {GROUP}": "Group, [group]"}


def public_text(value):
    if value in (USER, GROUP):
        return "[account]"
    for original, replacement in ACCOUNT_FIELDS.items():
        value = value.replace(original, replacement)
    return value.replace(f"/home/{USER}/", "/home/[account]/")


def privacy_boxes(nodes):
    trash = next((node for node in nodes if visible(node)
                  and key(node) == ("list box", "Trash contents")), None)
    location = next((node for node in nodes if visible(node)
                     and key(node) == ("column header", "Original Location")), None)
    drive_lists = [node["path"] for node in nodes if visible(node)
                   and node["name"] == "Drives" and node["role"] in ("list", "panel")]
    candidates = []
    drives = [node["path"] for node in nodes if visible(node) and key(node) in
              {("list", "Drives"), ("panel", "Drives")}]
    for node in nodes:
        if not node["showing"] or not node["mapped"] or not on_screen(node["box"]):
            continue
        x, y, width, height = node["box"]
        if height > 72:
            continue
        text = f"{node['name']} {node['text']}"
        device = (node["role"] == "button" and node["name"] != "File System"
                  and any(node["path"][:len(path)] == path for path in drives))
        if device or public_text(text) != text or node["name"] in (USER, GROUP):
            candidates.append((node["path"], (x, y, width, height)))
        elif trash and location and node["path"][:-1] == trash["path"]:
            description = node.get("description", "")
            if public_text(description) != description:
                left, _, column_width, _ = location["box"]
                candidates.append((node["path"], (left, y, column_width, height)))
        elif (node["role"] == "button" and node["name"] != "File System"
              and not node["name"].startswith("Eject ") and any(
                  node["path"][:len(path)] == path for path in drive_lists)):
            candidates.append((node["path"], (x, y, width, height)))
    boxes = [box for path, box in candidates if not any(
        other[:len(path)] == path and len(other) > len(path) for other, _ in candidates)]
    return boxes


def completion_wells(nodes):
    """Protect paths the path sheet paints beyond the accessible item label."""
    if not any(visible(node) and key(node) == ("combo box", "Folder or file path") for node in nodes):
        return []
    return [tuple(node["box"]) for node in nodes if visible(node)
            and key(node) == ("list box", "Completions")]


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def provenance(work, settings):
    repo = HERE.parents[2]
    def rev(ref):
        return subprocess.check_output(["git", "rev-parse", ref], cwd=repo, text=True).strip()
    build_dir = settings["VISUAL_RUST"].parent
    paths = {"0.4.1 executable": settings["VISUAL_RELEASE"], "Rust desktop": settings["VISUAL_RUST"]}
    asar = settings["VISUAL_RELEASE"].parent / "resources/app.asar"
    if asar.is_file():
        paths["0.4.1 app.asar"] = asar
    for name in ("amplefile-engine", "amplefile"):
        if (build_dir / name).is_file():
            paths[f"Rust {name}"] = build_dir / name
    recorded = {"reference_source": rev("linux-0.4.1^{commit}"), "rust_worktree": rev("HEAD"),
                  "text_size": settings.get("VISUAL_TEXT_SIZE", "standard"),
                  "executables_sha256": {label: sha256(path) for label, path in paths.items()}}
    write_json(work / "provenance.json", recorded)
    return recorded


def images(a, b, output, evidence, reference_nodes, rust_nodes, underlays):
    with Image.open(a) as left, Image.open(b) as right:
        left, right = left.convert("RGB"), right.convert("RGB")
    delta = ImageChops.difference(left, right)
    mask = ImageChops.lighter(*delta.split()[:2])
    mask = ImageChops.lighter(mask, delta.getchannel("B"))
    count = left.width * left.height
    same = 100 * mask.histogram()[0] / count
    pair = Image.new("RGB", (left.width + right.width, left.height))
    pair.paste(left, (0, 0))
    pair.paste(right, (left.width, 0))
    muted = Image.blend(left.convert("L").convert("RGB"), Image.new("RGB", left.size, "#24252a"), 0.52)
    overlay = Image.composite(Image.new("RGB", left.size, "#ff408c"), muted,
                              mask.point(lambda level: min(255, level * 4 + 32) if level else 0))
    reference_boxes, rust_boxes = map(privacy_boxes, (reference_nodes, rust_nodes))
    # AccessKit can replace the tree with the modal even when the screenshot
    # still shows Info behind it. Mask the measured value positions there too.
    for nodes, boxes, fields in zip((reference_nodes, rust_nodes), (reference_boxes, rust_boxes), underlays):
        shown = [node for node in nodes if visible(node)]
        if any(node["role"] == "dialog" for node in shown) and not any(
                key(node) == ("landmark", "Sidebar") for node in shown):
            boxes.extend(fields)
    protected_pair = reference_boxes + [(x + left.width, y, w, h) for x, y, w, h in rust_boxes]
    reference_wells = completion_wells(reference_nodes)
    rust_wells = completion_wells(rust_nodes)
    pair_wells = reference_wells + [(x + left.width, y, w, h) for x, y, w, h in rust_wells]
    for suffix, image, protected, wells in (
        ("pair", pair, protected_pair, pair_wells),
        ("overlay", overlay, reference_boxes + rust_boxes, reference_wells + rust_wells),
    ):
        path = output.with_name(output.name + f"-{suffix}.png")
        image.save(path, optimize=True)
        if evidence:
            draw = ImageDraw.Draw(image)
            # Sample the list's own padding before any redaction. Its recessed
            # fill is different from the window visible just outside the sheet.
            well_fills = [
                ((x, y, x + width - 1, y + height - 1), image.getpixel((x + 2, y + 2)))
                for x, y, width, height in wells
                if 0 <= x < image.width - 2 and 0 <= y < image.height - 2
            ]
            for x, y, width, height in protected:
                if 0 <= x < image.width and 0 <= y < image.height:
                    background = image.getpixel((max(0, x - 2), y))
                    draw.rectangle((x, y, x + width, y + height), fill=background)
            for box, fill in well_fills:
                draw.rectangle(box, fill=fill)
            small = image.resize((image.width * 2 // 3, image.height * 2 // 3), Image.Resampling.LANCZOS)
            small.quantize(colors=192, dither=Image.Dither.NONE).save(evidence / path.name, optimize=True)
    return same


def vector(values):
    return ", ".join(str(n) for n in values) if values else ""


def geometry_table(path, rows, public=False):
    with path.open("w", newline="", encoding="utf-8") as stream:
        tsv = csv.writer(stream, delimiter="\t", lineterminator="\n")
        tsv.writerow(["Status", "Role", "Name", "Region", "0.4.1 box", "Rust box", "Δ x", "Δ y", "Δ w", "Δ h",
                      "Max px", "0.4.1 font pt", "Rust font pt", "0.4.1 tree path", "Rust tree path"])
        for row in rows:
            left, right = row.get("reference", {}), row.get("rust", {})
            name = public_text(row["name"]) if public else row["name"]
            tsv.writerow([
                row["status"], row["role"], name, row["region"], vector(left.get("box")),
                vector(right.get("box")), *row.get("delta", ("", "", "", "")),
                row.get("max_px", ""), vector(row.get("ref_size", font_sizes(left))),
                vector(row.get("rust_size", font_sizes(right))),
                ".".join(map(str, left.get("path", []))) or "—",
                ".".join(map(str, right.get("path", []))) or "—",
            ])


def underlay_boxes(capture, fallback):
    path = capture.with_name(f"{capture.name}-underlay.json")
    return privacy_boxes(json.loads(path.read_text())) if path.is_file() else fallback


def inspector_fields(work, theme, build):
    boxes = set()
    for state in ("info-standard", "info-folder", "info-file"):
        path = work / "raw" / theme / build / f"{state}.json"
        if path.is_file():
            for node in json.loads(path.read_text()):
                if visible(node) and node["name"].startswith(("Owner, ", "Group, ", "Where, ")):
                    x, y, width, height = node["box"]
                    if x >= 1100:
                        boxes.add((x, y - 3, width, height + 6))
    if not boxes:
        return []
    # When the modal hides the tree, the Info fields can move between the
    # measured rows. Use their whole value column as the redaction region.
    x = min(box[0] for box in boxes)
    y = min(box[1] for box in boxes)
    right = max(box[0] + box[2] for box in boxes)
    bottom = max(box[1] + box[3] for box in boxes)
    return [(x, y, right - x, bottom - y)]


def compile_report(work, themes, only, tolerance_path, publish, settings, driver_failed, evidence_dir=None):
    from journey import STATES

    tolerance = json.loads(tolerance_path.read_text())
    if not tolerance["elements"] or any(tolerance[k] < 0 for k in ("position_px", "size_px", "font_size_pt")):
        raise ValueError("Specify at least one selector and non-negative tolerances")
    evidence = work / "published-evidence" if publish else evidence_dir
    output = work / "comparisons"
    provenance_path = work / "provenance.json"
    meta = json.loads(provenance_path.read_text()) if provenance_path.is_file() else provenance(work, settings)
    scale_path = work / "text-scale.json"
    scale = json.loads(scale_path.read_text()) if scale_path.is_file() else {}
    text_scale = float(scale.get("text_scale", scale.get("scale", 1.0)))
    lines = [
        "# Linux visual comparison", "",
        "0.4.1 is on the left. Rust is on the right. Both main windows use 1440 × 900 root pixels "
        f"at 96 DPI and {text_scale:g}× Text Size. The overlay marks pixel changes in pink over a muted 0.4.1 image.", "",
        f"Release source `{meta['reference_source'][:12]}`. Rust worktree `{meta['rust_worktree'][:12]}`.", "",
        "Match score = named on-screen AT-SPI pairs within tolerance divided by all named matched or "
        "one-sided rows. Pairing keeps controls within shared Sidebar and Path landmarks. A label without a name "
        "uses its AT-SPI Text. Anonymous boxes remain in the table. "
        "Font size is tested only when both nodes expose it. Pixel equality is exact RGB equality.", "",
        "Compressed evidence masks local account names, paths that contain them, and mounted volume labels. Raw captures and scoring "
        "use the original pixels.", "",
        f"Tolerance is ±{tolerance['position_px']} px position, ±{tolerance['size_px']} px size and "
        f"±{tolerance['font_size_pt']} pt font size.", "",
        "| Theme | State | Match | In / Out / 0.4.1 only / Rust only | Same pixels | Largest measured deltas | Evidence |",
        "| --- | --- | ---: | ---: | ---: | --- | --- |",
    ]
    worst = []
    details = []
    tracked = {
        "first-launch": {("dialog", "AmpleFile"), ("button", "Start Tour")},
        "sidebar": {("button", "Add a Folder to the Sidebar"), ("button", "Add a Connected Folder"),
                    ("button", "Update Pi")},
        "folder-tabs": {("page tab", "Project Notes"), ("button", "New Tab"), ("landmark", "Sidebar")},
        "worker-chat": {("button", "Review the Field Notes and Prepare a Long Summary for the Planning Meeting")},
        "message-suggestions": {("button", "Compare the north and south plots"), ("toggle button", "Weekly Tidy-Up")},
    }
    rules = tolerance["elements"]
    if any(not rule or set(rule) - {"theme", "state", "role", "name"} for rule in rules):
        raise ValueError("Element selectors accept theme, state, role and name")
    rule_hits = set()
    applicable = set()
    failed = driver_failed
    violations = 0
    for theme in themes:
        destination = output / theme
        destination.mkdir(parents=True, exist_ok=True)
        published = evidence / theme if evidence else None
        if published:
            published.mkdir(parents=True, exist_ok=True)
        reference_fields, rust_fields = [inspector_fields(work, theme, build)
                                         for build in ("release", "rust")]
        for state in STATES:
            if only and state not in only:
                continue
            applicable.update(i for i, rule in enumerate(rules)
                              if fnmatchcase(theme, rule.get("theme", "*"))
                              and fnmatchcase(state, rule.get("state", "*")))
            a, b = [work / "raw" / theme / build / state for build in ("release", "rust")]
            absent = []
            for title, path in (("0.4.1", a), ("Rust", b)):
                if not path.with_suffix(".json").is_file():
                    error = path.with_suffix(".error.json")
                    reason = json.loads(error.read_text())["error"] if error.is_file() else "capture unavailable"
                    absent.append(f"{title} {reason}")
            if absent:
                failed = True
                lines.append(f"| {theme} | {state} | — | — | — | {markdown('; '.join(absent))} | — |")
                continue
            def selected(role, name):
                values = {"theme": theme, "state": state, "role": role, "name": name}
                matching = {i for i, rule in enumerate(rules)
                            if all(fnmatchcase(values[k], v) for k, v in rule.items())}
                rule_hits.update(matching)
                return bool(matching)
            reference_nodes, rust_nodes = (json.loads(p.with_suffix(".json").read_text()) for p in (a, b))
            rows = compare_elements(reference_nodes, rust_nodes, selected, tolerance)
            counts = [sum(row["status"] == status and bool(row["name"]) for row in rows)
                      for status in ("within", "outside", "reference only", "rust only")]
            total = sum(counts)
            score = f"{100 * counts[0] / total:.1f}%" if total else "—"
            violations += sum(row["gated"] and row["status"] != "within" for row in rows)
            geometry = destination / f"{state}.tsv"
            geometry_table(geometry, rows)
            if published:
                geometry_table(published / geometry.name, rows, public=True)
            underlays = [underlay_boxes(a, reference_fields), underlay_boxes(b, rust_fields)]
            same = images(a.with_suffix(".png"), b.with_suffix(".png"), destination / state, published,
                          reference_nodes, rust_nodes, underlays)
            outliers = [row for row in rows if row["status"] == "outside"]
            worst.extend((theme, state, row) for row in outliers)
            largest = " · ".join(f"{markdown(public_text(row['name']))} ({row['max_px']} px)"
                                 for row in outliers[:3]) or "—"
            details.extend((theme, state, row) for row in rows
                           if "delta" in row and (row["role"], row["name"]) in tracked.get(state, ()))
            link = f"{'evidence' if publish else 'comparisons'}/{theme}/{state}"
            lines.append(f"| {theme} | {state} | {score} | {' / '.join(map(str, counts))} | "
                         f"{same:.1f}% | {largest} | [Pair]({link}-pair.png) · [Overlay]({link}-overlay.png) · "
                         f"[Geometry]({link}.tsv) |")
    lines.extend(["", "## The 30 largest paired geometry differences", "",
                  "Deltas are Rust minus 0.4.1 in pixels. Rank is the largest absolute x, y, width or height delta. "
                  "The Go to Folder dialog role spans the full overlay in 0.4.1 and the inner sheet in Rust. "
                  "Its delta describes the accessibility extents.", "",
                  "| Theme | State | Role | Name | Δ x | Δ y | Δ width | Δ height | Max |",
                  "| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |"])
    for theme, state, row in sorted(worst, key=lambda item: -item[2]["max_px"])[:30]:
        fields = [theme, state, row["role"], public_text(row["name"]), *row["delta"], row["max_px"]]
        lines.append("| " + " | ".join(map(markdown, fields)) + " |")
    retries = work / "capture-retries.json"
    if retries.is_file():
        lines.extend(["", "## Capture retries", ""])
        lines.extend(f"- {public_text(note)}" for note in json.loads(retries.read_text()))
    lines.extend(["", "## Controls raised in the visual review", "",
                  "Boxes are x, y, width, height in root pixels.", "",
                  "| Theme | State | Control | 0.4.1 box | Rust box |",
                  "| --- | --- | --- | --- | --- |"])
    for theme, state, row in details:
        fields = [theme, state, row["name"], vector(row["reference"]["box"]), vector(row["rust"]["box"])]
        lines.append("| " + " | ".join(map(markdown, fields)) + " |")
    absent_rules = applicable - rule_hits if not failed else set()
    violations += len(absent_rules)
    lines.extend(["", f"**Tolerance violations on selected elements: {violations}.**", ""])
    for i in sorted(absent_rules):
        lines.append(f"- Selector {i + 1} matched no named elements.")
    lines.extend(["",
                  "## Suggestion cache on return to Info", ""])
    for theme in themes:
        for build in ("release", "rust"):
            timing = work / "raw" / theme / build / "warm-suggestions.json"
            error = timing.with_suffix(".error.json")
            if error.is_file():
                failed = True
                lines.append(f"- {theme}, {build}, {markdown(json.loads(error.read_text())['error'])}.")
            if not timing.is_file():
                continue
            samples = json.loads(timing.read_text())
            generated = next((s for s in samples if s["generated_request"]), None)
            fallback = next((s for s in samples if s["fallback_request"]), None)
            values = f"written request at {generated['elapsed_ms']} ms" if generated else "written request unobserved"
            if fallback:
                values += f", generic request at {fallback['elapsed_ms']} ms"
                if fallback["fallback_automation"]:
                    values += " alongside the generic Automation list"
            lines.append(f"- {theme}, {build}, {values}.")
            if timing.with_name("suggestion-refresh.json").is_file():
                lines.append(f"- {theme}, {build}, a folder change replaced the cached request and Automation.")
    suggestion_link = "suggestions.md" if publish else os.path.relpath(HERE / "suggestions.md", work)
    lines.extend(["", f"[Suggestion-loading investigation]({suggestion_link})", "", "## Worker question answers", ""])
    for theme in themes:
        for build in ("release", "rust"):
            result = work / "raw" / theme / build / "worker-question.json"
            error = result.with_suffix(".error.json")
            if error.is_file():
                failed = True
                lines.append(f"- {theme}, {build}, {markdown(json.loads(error.read_text())['error'])}.")
            elif result.is_file():
                lines.append(f"- {theme}, {build}, one typed answer and one offered choice reached Pi. "
                             "The continued turn settled in the original Chat.")
    for name, heading, passed in (
        ("clear-search", "Clear Search", "cleared the query, kept focus, and accepted a new query"),
        ("step-retention", "Recently Deleted retention", "saved 31 days after incrementing the spinner"),
    ):
        lines.extend(["", f"## {heading}", ""])
        for theme in themes:
            for build in ("release", "rust"):
                result = work / "raw" / theme / build / f"{name}.json"
                error = result.with_suffix(".error.json")
                if error.is_file():
                    failed = True
                    lines.append(f"- {theme}, {build}, {markdown(json.loads(error.read_text())['error'])}.")
                elif result.is_file():
                    lines.append(f"- {theme}, {build}, {passed}.")
    lines.extend(["", "## Executables", ""])
    lines.extend(f"- {name} SHA-256 `{digest}`" for name, digest in meta["executables_sha256"].items())
    lines.append("")
    report = "\n".join(lines)
    (work / "report.md").write_text(report)
    if publish and not failed:
        shutil.copytree(evidence, HERE / "evidence", dirs_exist_ok=True)
        (HERE / "report.md").write_text(report)
    elif publish:
        print("The capture matrix is incomplete. See the run report for failed states.")
    print(f"{work / 'report.md'} ({violations} selected element violations)")
    return 2 if failed else int(bool(violations))
