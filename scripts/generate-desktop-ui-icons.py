#!/usr/bin/env python3
"""Bundle Fluent and inline icon drawings from the Linux 0.4.1 renderer."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile

ASSETS = Path(__file__).resolve().parents[1] / "crates/amplefile-desktop/assets/fluent"
SHA256 = "5e2b66658efed7583d84dd83930f99ee347590364b71f786f71380f336d5d1f8"
ICONS = {
    "agent-new-chat": "Compose16Regular",
    "appearance": "PaintBrush20Regular",
    "arrow-down": "ArrowDown16Regular",
    "arrow-up": "ArrowUp16Regular",
    "automations": "Flash20Regular",
    "back": "ChevronLeft16Regular",
    "back-20": "ChevronLeft20Regular",
    "chat": "Chat16Regular",
    "chat-archive": "Archive16Regular",
    "check": "Checkmark16Regular",
    "check-20": "Checkmark20Regular",
    "checkbox-checked": "CheckboxChecked16Regular",
    "checkbox-unchecked": "CheckboxUnchecked16Regular",
    "check-circle": "CheckmarkCircle16Filled",
    "chevron": "ChevronRight16Regular",
    "chevron-down": "ChevronDown16Regular",
    "chevron-up": "ChevronUp16Regular",
    "clock": "Clock16Filled",
    "close": "Dismiss16Regular",
    "close-12": "Dismiss12Regular",
    "close-20": "Dismiss20Regular",
    "connect": "PlugConnected20Regular",
    "copy": "Copy20Regular",
    "desktop": "Desktop20Regular",
    "dismiss-circle": "DismissCircle16Filled",
    "documents": "Document16Regular",
    "downloads": "ArrowDownload16Regular",
    "drive": "HardDrive16Regular",
    "folder": "Folder16Regular",
    "folder-open": "FolderOpen20Regular",
    "forward": "ChevronRight16Regular",
    "go-to-folder": "FolderArrowRight16Regular",
    "grid": "Grid20Regular",
    "history": "History16Regular",
    "home": "Home16Regular",
    "info": "Info20Regular",
    "keyboard": "Keyboard20Regular",
    "list": "TextBulletListLtr20Regular",
    "model-arrows": "ChevronUpDown16Regular",
    "models": "Sparkle20Regular",
    "more": "MoreHorizontal20Regular",
    "more-16": "MoreHorizontal16Regular",
    "notice-error": "ErrorCircle16Filled",
    "notice-info": "Info16Filled",
    "notice-success": "CheckmarkCircle16Filled",
    "open": "Open16Regular",
    "options": "Options16Regular",
    "panel": "PanelRight20Regular",
    "pause-circle": "PauseCircle16Filled",
    "pictures": "Image16Regular",
    "plus": "Add16Regular",
    "providers": "PlugConnected20Regular",
    "refresh": "ArrowClockwise20Regular",
    "search": "Search16Regular",
    "search-20": "Search20Regular",
    "send": "ArrowUp16Regular",
    "settings": "Settings16Regular",
    "sparkle": "Sparkle16Regular",
    "stop": "Square16Regular",
    "spinner": "SpinnerIos16Regular",
    "sync-16": "ArrowSync16Regular",
    "subtract-circle": "SubtractCircle16Filled",
    "terminal": "WindowConsole20Regular",
    "trash": "Delete20Regular",
    "warning": "Warning16Filled",
    "book-open": "BookOpen16Regular",
    "branch-fork": "BranchFork16Regular",
    "wrench": "Wrench16Regular",
}

RELEASE = "linux-0.4.1"
FILES = "web-local/src/components/file-manager"
HAND_DRAWN = {
    "place-desktop": ("file-manager-glyphs.tsx", 'if (id === "desktop")'),
    "place-documents": ("file-manager-glyphs.tsx", 'if (id === "documents")'),
    "place-downloads": ("file-manager-glyphs.tsx", 'if (id === "downloads")'),
    "place-pictures": ("file-manager-glyphs.tsx", 'if (id === "pictures")'),
    "place-home": ("file-manager-glyphs.tsx", 'if (id === "home")'),
    "place-icloud": ("file-manager-glyphs.tsx", 'if (id === "icloud")'),
    "place-folder": ("file-manager-glyphs.tsx", '<path d="M1.75 4.25a'),
    "place-recents": ("file-manager-glyphs.tsx", "function RecentsGlyph"),
    "place-trash": ("file-manager-glyphs.tsx", "function TrashGlyph"),
    "place-settings": ("file-manager-glyphs.tsx", "function SettingsGlyph"),
    "place-drive": ("file-manager-glyphs.tsx", "function DriveGlyph", 1),
    "place-removable-drive": ("file-manager-glyphs.tsx", "function DriveGlyph"),
    "eject": ("file-manager-glyphs.tsx", "function EjectGlyph"),
    "caret-right": ("FileManagerSidebar.tsx", "is-open"),
    "file-link": ("FileEntries.tsx", 'className="fm-link-badge"'),
    "suggest-chat": ("FileManagerPanel.tsx", 'strokeWidth="1.4" strokeLinejoin="round"'),
    "update-hide": ("../panes/HarnessUpdate.tsx", 'width="10" height="10" viewBox='),
    "window-close": ("../chrome/DesktopTitleBar.tsx", "function WindowButtonIcon", 1),
    "window-minimize": ("../chrome/DesktopTitleBar.tsx", "function WindowButtonIcon"),
    "window-restore": ("../chrome/DesktopTitleBar.tsx", "function WindowButtonIcon", 2),
    "window-maximize": ("../chrome/DesktopTitleBar.tsx", "function WindowButtonIcon", 3),
    "message-send": ("FileManagerPanel.tsx", 'strokeWidth="1.8" strokeLinecap="round"'),
}


def release_artwork():
    source = {}
    for key, (filename, marker, *which) in HAND_DRAWN.items():
        if filename not in source:
            base = PurePosixPath(FILES)
            path = base.parent / filename[3:] if filename.startswith("../") else base / filename
            source[filename] = subprocess.check_output(
                ["git", "show", f"{RELEASE}:{path}"], text=True,
            )
        text = source[filename]
        start = text.index(marker)
        if marker.startswith(("<path", "strokeWidth", "className=", "width=")):
            start = text.rindex("<svg", 0, start)
        svg = re.findall(r"<svg\b.*?</svg>", text[start:], re.S)[which[0] if which else 0]
        svg = re.sub(r"\{\.\.\.(?:common|lineGlyph)\}",
                     'viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" '
                     'strokeLinecap="round" strokeLinejoin="round"', svg)
        if key == "file-link":
            # The native badge owns the surrounding rect and its theme fill.
            path = re.search(r"<path\b[^>]+/>", svg)[0]
            svg = ('<svg viewBox="2 2 8 8" fill="none" stroke="currentColor" strokeWidth="1.2" '
                   'strokeLinecap="round" strokeLinejoin="round">' + path + "</svg>")
        if key.startswith("window-"):
            svg = svg.replace("<svg ", '<svg fill="none" stroke="currentColor" strokeWidth="1.5" '
                              'strokeLinecap="round" strokeLinejoin="round" ', 1)
        svg = svg.replace("<svg ", '<svg xmlns="http://www.w3.org/2000/svg" ', 1)
        svg = re.sub(r' aria-hidden="true"', "", svg)
        for name in ("strokeWidth", "strokeLinecap", "strokeLinejoin"):
            svg = svg.replace(name, "stroke-" + name[6:].lower())
        yield key, svg


def release_drawings(archive_path):
    with archive_path.open("rb") as source:
        digest = hashlib.file_digest(source, "sha256").hexdigest()
    if digest != SHA256:
        raise ValueError("expected the pinned @fluentui/react-icons 2.0.333 archive")
    wanted = set(ICONS.values())
    icons = {}
    definitions = re.compile(r'createFluentIcon\(\'(\w+)\', "(\d+)", (\[.*?\])(?:, \{[^\n]*\})?\)\)')
    with tarfile.open(archive_path) as archive:
        for entry in archive:
            if not entry.name.startswith("package/lib/atoms/svg/") or not entry.name.endswith(".js"):
                continue
            for name, size, paths in definitions.findall(archive.extractfile(entry).read().decode()):
                if name in wanted:
                    icons[name] = (size, json.loads(paths))
    if missing := wanted - icons.keys():
        raise ValueError(f"unavailable glyphs: {', '.join(sorted(missing))}")
    drawings = dict(release_artwork())
    for key, name in ICONS.items():
        size, paths = icons[name]
        svg = "".join(f'<path d="{path}"/>' for path in paths)
        drawings[key] = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}">{svg}</svg>'
    return drawings


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--check", action="store_true", help="Check the bundled SVGs against the release")
    args = parser.parse_args()
    try:
        drawings = release_drawings(args.archive)
    except ValueError as error:
        parser.error(str(error))
    if not args.check:
        ASSETS.mkdir(parents=True, exist_ok=True)
    for key, svg in drawings.items():
        path = ASSETS / f"{key}.svg"
        if args.check:
            if not path.is_file() or path.read_text() != svg + "\n":
                parser.error(f"{path.name} differs from the released drawing")
        else:
            path.write_text(svg + "\n")
    if args.check:
        registry_path = ASSETS.parent.parent / "src" / "ui" / "icons.rs"
        registry = dict(re.findall(
            r'"([^"]+)" => include_bytes!\("\.\./\.\./assets/fluent/([^"]+)\.svg"\)',
            registry_path.read_text(),
        ))
        if registry != {key: key for key in drawings}:
            parser.error("ui/icons.rs does not register the complete drawing catalog")
        print(f"{len(drawings)} bundled glyphs match their release drawing.")


if __name__ == "__main__":
    main()
