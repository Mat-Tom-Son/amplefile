#!/usr/bin/env python3
"""Extract monochrome Fluent glyphs from the React Icons archive pinned by 0.4.1."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import tarfile

ASSETS = Path(__file__).resolve().parents[1] / "crates/amplefile-desktop/assets/fluent"
SHA256 = "5e2b66658efed7583d84dd83930f99ee347590364b71f786f71380f336d5d1f8"
ICONS = {
    "agent-new-chat": "ChatAdd20Regular",
    "appearance": "PaintBrush20Regular",
    "arrow-down": "ArrowDown20Regular",
    "arrow-up": "ArrowUp16Regular",
    "automations": "Flash20Regular",
    "back": "ChevronLeft20Regular",
    "book-open": "BookOpen16Regular",
    "branch-fork": "BranchFork16Regular",
    "caret-right": "CaretRight12Filled",
    "chat": "Chat16Regular",
    "chat-archive": "Archive16Regular",
    "check": "Checkmark16Regular",
    "checkbox-checked": "CheckboxChecked16Regular",
    "checkbox-unchecked": "CheckboxUnchecked16Regular",
    "check-circle": "CheckmarkCircle16Filled",
    "chevron": "ChevronRight16Regular",
    "chevron-down": "ChevronDown16Regular",
    "chevron-up": "ChevronUp16Regular",
    "clock": "Clock16Filled",
    "close": "Dismiss16Regular",
    "connect": "PlugConnected20Regular",
    "copy": "Copy20Regular",
    "desktop": "Desktop20Regular",
    "dismiss-circle": "DismissCircle16Filled",
    "documents": "Document16Regular",
    "downloads": "ArrowDownload16Regular",
    "drive": "HardDrive16Regular",
    "eject": "ArrowEject20Regular",
    "folder": "Folder16Regular",
    "folder-open": "FolderOpen16Regular",
    "forward": "ChevronRight20Regular",
    "grid": "Grid20Regular",
    "history": "History16Regular",
    "home": "Home16Regular",
    "info": "Info20Regular",
    "keyboard": "Keyboard20Regular",
    "list": "TextBulletListLtr20Regular",
    "model-arrows": "ChevronUpDown16Regular",
    "models": "Sparkle20Regular",
    "more": "MoreHorizontal20Regular",
    "notice-error": "ErrorCircle16Regular",
    "notice-info": "Info16Regular",
    "notice-success": "CheckmarkCircle16Regular",
    "open": "Open16Regular",
    "options": "Options16Regular",
    "panel": "PanelRight20Regular",
    "pause-circle": "PauseCircle16Filled",
    "pictures": "Image16Regular",
    "plus": "Add16Regular",
    "providers": "PlugConnected20Regular",
    "refresh": "ArrowClockwise20Regular",
    "search": "Search20Regular",
    "send": "ArrowUp16Regular",
    "settings": "Settings16Regular",
    "sparkle": "Sparkle16Regular",
    "stop": "Stop16Filled",
    "subtract-circle": "SubtractCircle16Filled",
    "terminal": "WindowConsole20Regular",
    "trash": "Delete20Regular",
    "warning": "Warning16Filled",
    "window-maximize": "Square16Regular",
    "window-minimize": "Subtract16Regular",
    "window-restore": "SquareMultiple16Regular",
    "wrench": "Wrench16Regular",
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    with args.archive.open("rb") as source:
        digest = hashlib.file_digest(source, "sha256").hexdigest()
    if digest != SHA256:
        parser.error("expected the pinned @fluentui/react-icons 2.0.333 archive")
    wanted = set(ICONS.values())
    icons = {}
    definitions = re.compile(r'createFluentIcon\(\'(\w+)\', "(\d+)", (\[.*?\])(?:, \{[^\n]*\})?\)\)')
    with tarfile.open(args.archive) as archive:
        for entry in archive:
            if not entry.name.startswith("package/lib/atoms/svg/") or not entry.name.endswith(".js"):
                continue
            for name, size, paths in definitions.findall(archive.extractfile(entry).read().decode()):
                if name in wanted:
                    icons[name] = (size, json.loads(paths))
    if missing := wanted - icons.keys():
        parser.error(f"unavailable glyphs: {', '.join(sorted(missing))}")
    ASSETS.mkdir(parents=True, exist_ok=True)
    for key, name in ICONS.items():
        size, paths = icons[name]
        svg = "".join(f'<path d="{path}"/>' for path in paths)
        (ASSETS / f"{key}.svg").write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}">{svg}</svg>\n'
        )


if __name__ == "__main__":
    main()
