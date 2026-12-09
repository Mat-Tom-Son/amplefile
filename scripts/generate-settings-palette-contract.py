#!/usr/bin/env python3
"""Resolve the palette fixture from the tagged CSS and application grounds."""
import argparse
import json
from decimal import Decimal, ROUND_HALF_UP
from pathlib import Path
import re
import subprocess

TAG = "linux-0.4.1"
TOKENS = "web-local/src/components/file-manager/file-manager-tokens.css"
INDEX = "web-local/src/components/file-manager/file-manager-index.css"
GROUNDS = "src/shared/application-appearance.ts"
FIXTURE = "crates/amplefile-desktop/tests/fixtures/linux-0.4.1-palettes.json"

ROLES = {
    "window": "window",
    "sidebar": "side-solid",
    "panel": "panel",
    "card": "card",
    "field": "field",
    "text": "text",
    "textMuted": "text2",
    "textSubtle": "text3",
    "button": "btn",
    "buttonHover": "btn-hover",
    "stripe": "stripe",
}
GROUND_TOKENS = {
    "canvas": "canvas",
    "surface": "surface",
    "surface-subtle": "subtle",
    "surface-hover": "hover",
    "border": "border",
    "border-strong": "strong",
    "text": "text",
    "text-muted": "muted",
    "text-subtle": "muted",
}


def read_tagged(repo, path):
    return subprocess.check_output(["git", "-C", repo, "show", f"{TAG}:{path}"], text=True)


def rgb(hex_color):
    if not re.fullmatch(r"#[\da-f]{6}", hex_color):
        raise ValueError(f"Unexpected color {hex_color}")
    return tuple(int(hex_color[i:i + 2], 16) for i in (1, 3, 5))


def mix(foreground, background, weight):
    channels = [Decimal(f) * weight + Decimal(b) * (1 - weight)
                for f, b in zip(foreground, background)]
    return "#" + "".join(f"{int(c.to_integral_value(rounding=ROUND_HALF_UP)):02x}"
                         for c in channels)


def resolve(key, tokens, background):
    value = tokens[key]
    if ref := re.fullmatch(r"var\((--[\w-]+)\)", value):
        return resolve(ref[1], tokens, background)
    if alpha := re.fullmatch(r"rgba\((\d+), (\d+), (\d+), ([\d.]+)\)", value):
        return mix(tuple(map(int, alpha.groups()[:3])), background, Decimal(alpha[4]))
    if blend := re.fullmatch(r"color-mix\(in srgb, (var\(--[\w-]+\)) ([\d.]+)%, (var\(--[\w-]+\)|transparent)\)", value):
        first = rgb(resolve(blend[1][4:-1], tokens, background))
        second = background if blend[3] == "transparent" else rgb(resolve(blend[3][4:-1], tokens, background))
        return mix(first, second, Decimal(blend[2]) / 100)
    rgb(value)
    return value


def fixture(repo):
    css = re.sub(r"/\*.*?\*/", "", read_tagged(repo, TOKENS), flags=re.S)
    rules = []
    for selector, declarations in re.findall(r"([^{}]+)\{([^{}]*)\}", css):
        selector = selector.strip()
        if not selector.endswith(":is(.app-shell.layout-file-manager, .popover)"):
            continue
        prefix = selector.removesuffix(":is(.app-shell.layout-file-manager, .popover)").strip()
        if prefix not in ("", ':root[data-theme="dark"]', ':root:not([data-appearance-palette="original"])',
                          ':root[data-theme="dark"]:not([data-appearance-palette="original"])'):
            continue
        rules.append((prefix, dict(re.findall(r"(--fm-[\w-]+):\s*([^;]+);", declarations))))

    source = read_tagged(repo, GROUNDS).split("export const applicationPalettes:", 1)[1].split(
        "export const builtInAppearancePresets", 1)[0]
    palettes = re.findall(r'(\w+): \{ name: "[^"]+", accent: "#[\da-f]+",\s*'
                          r'light: \{([^}]+)\},\s*dark: \{([^}]+)\}', source)
    if len(palettes) != 5:
        raise ValueError("The release must supply five palette pairs")
    index_css = read_tagged(repo, INDEX)
    index_rules = {
        mode: dict(re.findall(r"(--fm-index-[\w-]+): (#[\da-f]{6});", declarations))
        for mode, declarations in zip(
            ("light", "dark"),
            re.findall(r"\.fm-index-mark \{([^{}]+)\}", index_css),
            strict=True,
        )
    }
    result = {}
    for name, *modes in palettes:
        result[name] = {}
        for mode, original in zip(("light", "dark"), modes):
            ground = dict(re.findall(r'(\w+): "(#[\da-f]+)"', original))
            tokens = {f"--ui-{token}": ground[key] for token, key in GROUND_TOKENS.items()}
            for selector, values in rules:
                if ('data-theme=' in selector and mode != "dark"
                        or ':not(' in selector and name == "original"):
                    continue
                tokens.update(values)
            tokens.update(index_rules[mode])
            window = rgb(resolve("--fm-window", tokens, None))
            result[name][mode] = {
                **{key: resolve(f"--fm-{token}", tokens, window) for key, token in ROLES.items()},
                "chrome": ground["surface"],
                "chromeBorder": ground["border"],
                **{key: resolve(f"--fm-{token}", tokens, window) for key, token in {
                    "indexReady": "index-ready",
                    "indexBusy": "index-busy",
                    "indexProblem": "index-problem",
                }.items()},
            }
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference")
    parser.add_argument("--check", action="store_true", help="verify the fixture without writing it")
    args = parser.parse_args()
    output = Path(__file__).resolve().parent.parent / FIXTURE
    expected = (json.dumps(fixture(args.reference), indent=2) + "\n").encode("utf-8")
    if args.check:
        try:
            actual = output.read_bytes()
        except FileNotFoundError:
            actual = None
        if actual != expected:
            parser.exit(1, f"{FIXTURE} differs from {TAG}. Regenerate with {Path(__file__).name}.\n")
        print(f"Palette fixture matches {TAG}.")
    else:
        output.write_bytes(expected)
