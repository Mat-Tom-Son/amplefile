#!/usr/bin/env python3
"""Compare like window states from the three isolated captures."""
import argparse
from pathlib import Path
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference", "before", "after", "out"):
        parser.add_argument(name, type=Path)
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
    font = Path(__file__).resolve().parents[4] / "crates/amplefile-desktop/assets/InterVariable.ttf"
    for theme in ("light", "dark"):
        for scale in ("1", "1.2"):
            for feature, (state, crop) in strips.items():
                prefix = f"{theme}-{scale}"
                command = ["magick", "-font", str(font), "-pointsize", "14",
                           "-background", "white", "-fill", "black", "-gravity", "center"]
                width = crop.split("x", 1)[0]
                for base, label in [(args.reference, "0.4.1"), (args.before, "Before"), (args.after, "After")]:
                    command.extend([
                        "(", "(", "-size", f"{width}x24", f"label:{label}", ")",
                        "(", str(base / f"{prefix}-{state}.png"), "-gravity", "northwest", "-crop", crop, "+repage", ")",
                        "-append", "-bordercolor", "white", "-border", "3", ")",
                    ])
                command.extend(["-append" if feature == "toolbar" else "+append", "-strip",
                                "+dither", "-colors", "192", str(args.out / f"{prefix}-{feature}.png")])
                subprocess.run(command, check=True, timeout=20)


if __name__ == "__main__":
    main()
