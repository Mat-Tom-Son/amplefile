#!/usr/bin/env python3
"""Compare like window states from the three isolated captures."""
import argparse
from pathlib import Path
import subprocess


def triptych(columns, output, vertical=False):
    font = Path(__file__).resolve().parents[4] / "crates/amplefile-desktop/assets/InterVariable.ttf"
    command = ["magick", "-respect-parentheses", "-font", str(font), "-pointsize", "14",
               "-background", "white", "-fill", "black", "-gravity", "center"]
    for label, source, crop in columns:
        width = crop.split("x", 1)[0]
        command.extend([
            "(", "(", "-size", f"{width}x24", f"label:{label}", ")",
            "(", str(source), "-gravity", "northwest", "-crop", crop, "+repage", ")",
            "-append", "-bordercolor", "white", "-border", "3", ")",
        ])
    command.extend(["-append" if vertical else "+append", "-strip", "-depth", "8",
                    "+dither", "-colors", "192", str(output)])
    subprocess.run(command, check=True, timeout=20)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference", "before", "after", "out"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--shared-suggestions", nargs=2, type=Path, metavar=("BEFORE_PAIR", "AFTER_PAIR"),
                        help="also crop the visual harness pairs for the shared suggestion fixture")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    # The drivers both capture a 1280 × 800 window and save it at 850 px wide.
    strips = {
        "sidebar": ("info", "152x505+0+26"),
        "selected-folder": ("nested", "152x505+0+26"),
        "chat-title": ("chat", "152x505+0+26"),
        "toolbar": ("info", "486x46+152+25"),
        "info-composer": ("info", "212x505+638+26"),
        "chat-composer": ("chat", "212x505+638+26"),
    }
    for theme in ("light", "dark"):
        for scale in ("1", "1.2"):
            for feature, (state, crop) in strips.items():
                prefix = f"{theme}-{scale}"
                triptych([
                    (label, base / f"{prefix}-{state}.png", crop)
                    for label, base in [("0.4.1", args.reference), ("Before", args.before), ("After", args.after)]
                ], args.out / f"{prefix}-{feature}.png", vertical=feature == "toolbar")
    if args.shared_suggestions:
        before, after = args.shared_suggestions
        triptych([
            ("0.4.1", after, "320x870+1120+30"),
            ("Before", before, "320x870+2560+30"),
            ("After", after, "320x870+2560+30"),
        ], args.out / "light-1-shared-suggestions.png")


if __name__ == "__main__":
    main()
