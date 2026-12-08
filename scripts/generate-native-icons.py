"""Generate native artwork from the tracked icon tables and the pinned Fluent tarball."""
import argparse
import json
from pathlib import Path
import re
import tarfile

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "web-local/src"
ASSETS = ROOT / "crates/amplefile-desktop/assets"


def save(name, rows):
    # One record per line keeps individual artwork and mapping changes reviewable.
    (ASSETS / name).write_text(
        "{\n" + ",\n".join(
            "  " + json.dumps(key) + ": " + json.dumps(val, ensure_ascii=False)
            for key, val in rows.items()
        ) + "\n}\n"
    )


def svg(view_box, body):
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view_box}">{body}</svg>'


def file_icons():
    source = (SOURCE / "file-tree-icons.ts").read_text()
    kinds = dict(re.findall(r'\b(\w+): icon\("(vs:[^"]+)"', source))
    sections = {}
    groups = [("fileNameGroups", "names"), ("extensionGroups", "extensions")]
    for group, dest in groups:
        text = source.split(f"const {group}:", 1)[1].split("];", 1)[0]
        mapping = {}
        for kind, values in re.findall(r'\["(\w+)",\s*"([^"]+)"\]', text):
            for value in values.split():
                mapping[value] = kinds[kind].removeprefix("vs:")
        sections[dest] = dict(sorted(mapping.items()))

    patterns = []
    for group, full in [("pathPatterns", True), ("fileNamePatterns", False), ("nameRules", False)]:
        text = source.split(f"const {group}:", 1)[1].split("];", 1)[0]
        for rule, kind in re.findall(r'\[/(.+)/,\s*"([^"]+)"\]', text):
            patterns.append([full, rule.replace(r"\/", "/"), kinds[kind].removeprefix("vs:")])
    sections["patterns"] = patterns
    (ASSETS / "file-icon-map.json").write_text(json.dumps(sections, ensure_ascii=False, indent=2) + "\n")

    data = (SOURCE / "file-icons-data.ts").read_text().split(" = {\n", 1)[1].rsplit("};", 1)[0]
    assets = {}
    for line in data.splitlines():
        key, value = line.strip().rstrip(",").split(": ", 1)
        # This generated TypeScript file uses JSON strings with unquoted field names.
        quote_fields = re.sub(r'(?<=[{,]) (\w+): ', r' "\1": ', value)
        artwork = json.loads(quote_fields)
        name = json.loads(key).removeprefix("vs:")
        dark = svg(artwork["viewBox"], artwork["body"])
        assets[f"{name}.svg"] = dark
        if light := artwork.get("light"):
            assets[f"{name}-light.svg"] = svg(light["viewBox"], light["body"])
    save("vscode-file-icons.json", assets)


def folder_icons(package):
    options = (SOURCE / "connected-folder-icons.ts").read_text()
    rows = re.findall(r'\boption\("([^"]+)", "[^"]+", (\w+20Filled), \w+20Regular, (\[[^\]]*\])', options)
    wanted = {entry[1] for entry in rows}
    icons = {}
    with tarfile.open(package, "r:gz") as archive:
        for member in archive:
            if not re.fullmatch(r"package/lib/atoms/svg/[^/]+\.js", member.name):
                continue
            content = archive.extractfile(member).read().decode()
            for name, paths in re.findall(r'export const (\w+20Filled) = [^\n]+?, "20", (\[[^\n]+?\])', content):
                if name in wanted:
                    icons[name] = svg("0 0 20 20", "".join(f'<path d="{path}"/>' for path in json.loads(paths)))
    if missing := wanted - icons.keys():
        raise ValueError(f"Missing Fluent symbols: {sorted(missing)}")
    asset_rows = {name: {"artwork": icons[glyph], "aliases": json.loads(aliases)} for name, glyph, aliases in rows}
    save("connected-folder-icons.json", dict(sorted(asset_rows.items())))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fluent_package", type=Path, nargs="?", help="The @fluentui/react-icons tarball from package-lock.json")
    args = parser.parse_args()
    if args.fluent_package is not None:
        folder_icons(args.fluent_package)
    file_icons()
