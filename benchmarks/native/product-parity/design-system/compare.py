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
    for theme in ("light", "dark"):
        for scale in ("1", "1.2"):
            for feature, (state, crop) in strips.items():
                prefix = f"{theme}-{scale}"
                command = ["magick", "-font", "DejaVu-Sans", "-pointsize", "14",
                           "-background", "white", "-fill", "black", "-gravity", "center"]
                for base, label in [(args.reference, "0.4.1"), (args.before, "Before"), (args.after, "After")]:
                    command.extend([
                        "(", str(base / f"{prefix}-{state}.png"), "-crop", crop,
                        "+repage", "-set", "label", label, "-bordercolor", "white", "-border", "3", ")",
                    ])
                command.extend(["-append" if feature == "toolbar" else "+append", "-strip",
                                "+dither", "-colors", "192", str(args.out / f"{prefix}-{feature}.png")])
                # Build each labeled strip explicitly. A label property alone is
                # metadata, so paint a 24-pixel header above each crop.
                for separator in reversed([i for i, arg in enumerate(command) if arg == "-set"]):
                    label = command[separator + 2]
                    command[separator:separator + 3] = [
                        "(", "-size", f"{crop.split('x')[0]}x24", f"label:{label}", ")", "+swap", "-append",
                    ]
                subprocess.run(command, check=True, timeout=20)


if __name__ == "__main__":
    main()
