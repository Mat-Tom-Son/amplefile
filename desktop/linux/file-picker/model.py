"""Local filesystem operations for an AmpleFile chooser request. Selection never writes a file."""
import datetime
import fnmatch
import json
import os
import stat
from pathlib import Path

from gi.repository import Gio, GLib


def portal_path(raw):
    value = os.fsdecode(bytes(raw or [])).removesuffix("\0")
    return Path(value) if value.startswith("/") and "\0" not in value else None


def filename(name):
    if not isinstance(name, str) or not name or name in (".", "..") or "/" in name or "\0" in name:
        raise ValueError("Enter a file name without a slash.")
    return name


def places():
    home = Path.home()
    shortcuts = [{"label": "Home", "path": str(home)}]
    for label in ("Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"):
        enum = getattr(GLib.UserDirectory, "DIRECTORY_" + ("DOWNLOAD" if label == "Downloads" else label.upper()))
        path = GLib.get_user_special_dir(enum)
        if path and Path(path) != home and Path(path).is_dir():
            shortcuts.append({"label": label, "path": path})
    shortcuts.append({"label": "Computer", "path": "/"})
    state = Path(os.environ.get("AMPLEFILE_STATE_DIR") or Path(GLib.get_user_config_dir()) / "AmpleFile")
    try:
        registry = json.loads((state / "connected-folder-registry.json").read_text())
        removing = {item.get("connectedFolderId") for item in registry.get("pendingRemovals", [])}
        for item in sorted(registry["connectedFolders"], key=lambda record: record.get("updatedAt", ""), reverse=True):
            root = item["connectedFolderRoot"]
            if item.get("id") not in removing and os.path.isabs(root) and os.path.isdir(root):
                shortcuts.append({"label": item["name"], "path": root, "connected": True})
    except (OSError, ValueError, KeyError, TypeError):
        pass
    return shortcuts


def matches_filter(name, rules):
    content_type = None
    for kind, pattern in rules:
        if kind == 0 and fnmatch.fnmatchcase(name, pattern):
            return True
        if kind == 1:
            content_type = content_type or Gio.content_type_guess(name, None)[0]
            mime = Gio.content_type_get_mime_type(content_type)
            if Gio.content_type_is_a(content_type, pattern) or GLib.pattern_match_simple(pattern, mime):
                return True
    return not rules


def listing(location, hidden, directories_only, rules):
    folder = Path(location).expanduser()
    if not folder.is_absolute():
        raise ValueError("Enter an absolute folder path.")
    folder = folder.resolve(strict=True)
    focus = None
    if folder.is_file() and not directories_only:
        folder, focus = folder.parent, folder.name
    entries = []
    with os.scandir(folder) as items:
        for item in items:
            if item.name in (".amplefile", ".pi") or (not hidden and item.name.startswith(".")):
                continue
            try:
                info = item.stat()
                directory = stat.S_ISDIR(info.st_mode)
                if not directory and (directories_only or not stat.S_ISREG(info.st_mode) or not matches_filter(item.name, rules)):
                    continue
                # WebKit and the renderer exchange Unicode paths. Unrepresentable names
                # cannot round-trip through JSON as filesystem selections.
                item.name.encode("utf-8")
                date = datetime.datetime.fromtimestamp(info.st_mtime, datetime.timezone.utc).isoformat()
                entries.append(dict(name=item.name, path=item.name, kind="folder" if directory else "file",
                                    sizeBytes=info.st_size, updatedAt=date))
            except (OSError, UnicodeError, OverflowError, ValueError):
                continue
    return {"path": str(folder), "entries": entries, "focus": focus}


class Selection:
    def __init__(self, method, options):
        self.method = method
        self.options = options
        self.directory = method == "SaveFiles" or (method == "OpenFile" and options.get("directory", False))
        self.multiple = method == "OpenFile" and options.get("multiple", False)
        current = portal_path(options.get("current_file")) if method == "SaveFile" else None
        self.folder = current.parent if current else portal_path(options.get("current_folder"))
        if not self.folder or not self.folder.is_dir():
            self.folder = Path.home()
        self.name = options.get("current_name") or (current.name if current else "")
        self.files = [filename(os.fsdecode(bytes(raw)).removesuffix("\0")) for raw in options.get("files", [])]
        self.filters = list(options.get("filters", []))
        current_filter = options.get("current_filter")
        if current_filter and current_filter not in self.filters:
            self.filters.append(current_filter)
        self.filter_index = self.filters.index(current_filter) if current_filter else 0

    def chosen_paths(self, location, selected, name):
        folder = Path(location)
        if not folder.is_absolute() or not folder.is_dir():
            raise ValueError("Choose an existing folder.")
        if self.method == "SaveFile":
            target = folder / filename(name)
            if target.is_dir():
                raise ValueError("A folder already has that name.")
            if os.path.lexists(target) and not target.is_file():
                raise ValueError("Choose a regular file or a new name.")
            return [target]
        if not isinstance(selected, list) or (not self.multiple and len(selected) > 1):
            raise ValueError("Choose one item.")
        paths = [folder / filename(item) for item in selected]
        if self.directory and not paths:
            paths = [folder]
        if not paths or not all(p.is_dir() if self.directory else p.is_file() for p in paths):
            raise ValueError("The selection has changed. Choose an existing item.")
        if self.method != "SaveFiles":
            return paths
        # Preserve order and every proposed extension. The caller writes the files.
        destinations = []
        for name in self.files:
            target = paths[0] / name
            suffix, stem = target.suffix, target.stem
            index = 1
            while os.path.lexists(target) or target in destinations:
                target = paths[0] / f"{stem} ({index}){suffix}"
                index += 1
            destinations.append(target)
        return destinations
