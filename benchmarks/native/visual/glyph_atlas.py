"""Render the release source and bundled assets at 2x for every icon ID."""
import argparse
import importlib.util
from pathlib import Path

import cairo
import gi
from PIL import Image, ImageDraw

gi.require_version("Rsvg", "2.0")
from gi.repository import Rsvg

ROOT = Path(__file__).resolve().parents[3]
SIZE = 32


def raster(svg, color):
    surface = cairo.ImageSurface(cairo.FORMAT_A8, SIZE, SIZE)
    handle = Rsvg.Handle.new_from_data(svg.encode())
    viewport = Rsvg.Rectangle()
    viewport.width = viewport.height = SIZE
    handle.render_document(cairo.Context(surface), viewport)
    surface.flush()
    alpha = Image.frombytes("L", (SIZE, SIZE), bytes(surface.get_data()))
    glyph = Image.new("RGBA", (SIZE, SIZE), color)
    glyph.putalpha(alpha)
    return glyph


def atlas(drawings, assets, path, background, foreground):
    column_width, row_height, columns = 240, 43, 3
    rows = (len(drawings) + columns - 1) // columns
    image = Image.new("RGB", (columns * column_width, rows * row_height + 36), background)
    labels = ImageDraw.Draw(image)
    labels.text((10, 8), "Source and bundled artwork at 2x", fill=foreground)
    for index, (name, source) in enumerate(sorted(drawings.items())):
        x, y = index // rows * column_width, 36 + index % rows * row_height
        labels.text((x + 10, y + 14), name, fill=foreground)
        original = raster(source, foreground)
        bundled = raster((assets / f"{name}.svg").read_text(), foreground)
        assert original.tobytes() == bundled.tobytes(), name
        for offset, glyph in ((150, original), (192, bundled)):
            image.paste(glyph, (x + offset, y + 4), glyph)
    image.save(path, optimize=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    spec = importlib.util.spec_from_file_location(
        "release_drawings", ROOT / "scripts/generate-desktop-ui-icons.py",
    )
    generator = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(generator)
    drawings = generator.release_drawings(args.archive)
    args.output.mkdir(parents=True, exist_ok=True)
    for theme, background, foreground in (
        ("light", "#f1f1f4", "#1d1d1f"),
        ("dark", "#28282c", "#f1f1f4"),
    ):
        atlas(drawings, generator.ASSETS, args.output / f"{theme}-atlas.png", background, foreground)


if __name__ == "__main__":
    main()
