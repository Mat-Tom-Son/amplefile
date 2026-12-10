"""Read the File Manager controls and sample the selected rail's border."""
import argparse
import json
from pathlib import Path

from PIL import Image

INTRO = ('Let other apps use AmpleFile as your file manager. '
         'Each choice changes only your own settings and turns off here.')
CONTROLS = ('Turn On', 'Open Folders with AmpleFile', 'Choose Files in Other Apps')


def check(folder, side):
    nodes = json.loads((folder / 'settings-file-manager.json').read_text())
    visible = [node for node in nodes if node['showing'] and node['mapped'] and node['box']]
    area = [node for node in visible if node['box'][0] >= 495 and 149 < node['box'][1] < 620]
    words = {' '.join(node[key].split()) for node in area for key in ('name', 'text')}
    assert INTRO in words, (side, 'Missing released introduction')
    assert all('this preview' not in text.lower() for text in words), (side, 'Preview copy')
    tab, = [node for node in visible if node['role'] == 'page tab' and node['name'] == 'File Manager']
    assert tab['selected'], (side, 'File Manager tab was not selected')
    controls = [node for node in area if node['role'] in ('button', 'toggle button')
                and node['box'][0] > 900 and (node['name'] == 'Turn On'
                or side == 'rust' and node['name'] in CONTROLS[1:])]
    assert len(controls) == 3, (side, 'Expected three displayed Turn On controls', controls)
    assert all(node['sensitive'] for node in controls), (side, 'A Turn On control is disabled', controls)
    x, y, width, height = tab['box']
    points = [(col, row) for col in range(x + 36, x + width - 6)
              for row in (*range(y, y + 3), *range(y + height - 3, y + height))]
    with Image.open(folder / 'settings-file-manager.png') as frame:
        image = frame.convert('RGB')
        color = image.getpixel((x + width - 20, y + height // 2))
        blue = 0
        for point in points:
            r, g, b = image.getpixel(point)
            blue += b >= r + 38 and g >= r + 17
        assert max(color) - min(color) < 18 and blue == 0, (side, color, blue)
    return {
        'intro': INTRO,
        'sensitiveControls': [{key: node[key] for key in ('role', 'name', 'box')}
                              for node in sorted(controls, key=lambda node: node['box'][1])],
        'selectedRail': {'box': tab['box'], 'fillSample': color, 'blueBorderPixels': blue},
    }



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("standard", type=Path, help="Standard Text Size run directory")
    parser.add_argument("large", type=Path, help="Large Text Size run directory")
    args = parser.parse_args()
    record = {}
    for scale, run in (("1.0", args.standard), ("1.2", args.large)):
        for theme in ("dark", "light"):
            key = f"{theme}-{scale}"
            captures = {side: check(run / "raw" / theme / side, side)
                        for side in ("release", "rust")}
            deltas = [
                [rx - lx for lx, rx in zip(left["box"], right["box"], strict=True)]
                for left, right in zip(captures["release"]["sensitiveControls"],
                                       captures["rust"]["sensitiveControls"], strict=True)
            ]
            assert max(abs(delta) for row in deltas for delta in row) <= 2, (key, deltas)
            record[key] = {**captures, "controlDeltasPx": deltas}
    print(json.dumps(record, indent=2))


if __name__ == "__main__":
    main()
