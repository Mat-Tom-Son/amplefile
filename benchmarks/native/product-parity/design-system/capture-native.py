#!/usr/bin/env python3
"""Capture the same window state in the baseline and the design-system pilot."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time

NATIVE = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(NATIVE / "accessibility"))
sys.path.insert(0, str(NATIVE / "product-parity/settings"))
import parity as at
import x11


def snapshot(path, window):
    subprocess.run(
        ["magick", "import", "-window", str(window), "-resize", "850x",
         "-strip", "+dither", "-colors", "192", str(path)],
        check=True, timeout=10,
    )


def label_pixels(path, rect, *, chat):
    x, y, width, height = rect
    ratio = 850 / 1280
    inset = 48
    # Exclude the folder icon, the trailing action, and the Chat caption.
    crop = f"{round((width - inset - 30) * ratio)}x{round((16 if chat else height - 8) * ratio)}"
    crop += f"+{round((x + inset) * ratio)}+{round((y + 4) * ratio)}"
    colors = subprocess.check_output(
        ["magick", path, "-crop", crop, "-format", "%k", "info:"], text=True, timeout=5,
    )
    assert int(colors) > 4, f"No label pixels in {path.name} at {crop}"


def executable(scratch, destination, text):
    source = scratch / "script-source"
    source.write_text(text)
    subprocess.run(["install", "-m", "0700", source, destination], check=True)


def offer_update(scratch):
    prefix = scratch / "npm"
    programs = prefix / "bin"
    installed = prefix / "lib/node_modules/@openai/codex"
    programs.mkdir(parents=True)
    installed.mkdir(parents=True)
    (installed / "package.json").write_text('{"name":"@openai/codex"}')
    executable(scratch, installed / "codex", """#!/bin/sh
if [ "$1" = --version ]; then printf 'codex-cli 0.62.0\n'; exit 0; fi
exit 1
""")
    (programs / "codex").symlink_to(installed / "codex")
    executable(scratch, programs / "npm", """#!/bin/sh
if [ "$1" != outdated ]; then exit 2; fi
printf '{"@openai/codex":{"latest":"0.63.0"}}\n'
exit 1
""")
    os.environ["PATH"] = f"{programs}:/usr/bin:/bin"


def bounds(node):
    return list(node.queryComponent().getExtents(at.at.DESKTOP_COORDS))


def report(scope):
    labels = {
        "Standard Folders", "Connected Folders", "Chats", "Home projects",
        "Bathroom remodel", "Add a Folder to the Sidebar", "Add a Connected Folder",
        "New Chat", "Back", "Forward", "Icons", "List", "Action", "Hide Panel", "Show or hide the panel",
        "Customize", "Search", "Info", "Update Codex", "Hide Codex Update",
        "Message the Worker", "Message Worker", "Work in Home projects", "Work in Bathroom remodel", "Send Message", "Send",
    }
    prefixes = (
        "Search ", "Smart Search:", "Draft a reply to the contractor", "Turn On Smart Search",
        "What’s in here?", "Organize this folder",
    )
    seen = {}
    for node in at.tree(scope):
        if node.name in labels or node.name.startswith(prefixes):
            try:
                seen[f"{node.getRoleName()} {node.name}"] = bounds(node)
            except NotImplementedError:
                continue
    return seen


def capture_desktop(exe, output, mode, theme, size):
    state = Path(os.environ["AMPLEFILE_DESKTOP_STATE_DIR"])
    folder = Path(os.environ["HOME"]) / "Home projects"
    at.seed(folder, state)
    child = folder / "Bathroom remodel"
    child.mkdir()
    identity = state / "connected-folder-registry.json"
    registry = json.loads(identity.read_text())
    nested = dict(registry["connectedFolders"][0], id="space-0000000000000002",
                  name=child.name, connectedFolderRoot=str(child))
    registry["connectedFolders"].append(nested)
    identity.write_text(json.dumps(registry))
    (child / ".amplefile").mkdir()
    (child / ".amplefile/connected-folder.json").write_text(json.dumps({
        key: value for key, value in nested.items() if key not in ("connectedFolderRoot", "location")
    }))
    chat = folder / ".amplefile/conversations/conversation-planning.jsonl"
    chat.write_text(chat.read_text().replace('"Planning"', '"Draft a reply to the contractor"'))
    (state / "native-window/appearance.json").write_text(json.dumps({
        "version": 1, "mode": theme, "textSize": size, "motion": "reduce",
    }))
    (state / "native-window/windows.json").write_text(json.dumps({
        "windows": [{"id": "primary", "bounds": [0, 0, 1280, 800], "maximized": False}],
        "front": "primary",
    }))
    offer_update(state.parent)
    scale = "1.2" if size == "large" else "1"
    prefix = f"{theme}-{scale}"
    states = {}
    with at.private_accessibility(at.portal_frontend()), (output / f"{prefix}.log").open("w") as log:
        with at.process(exe, folder, stdout=log, stderr=subprocess.STDOUT) as desktop:
            try:
                window = x11.wait_window(pid=desktop.pid)
                x11.front(window, resize=True)
                sidebar = at.named("Sidebar", "landmark")
                at.named("Update Codex", "button", sidebar)
                at.named("Add a Connected Folder", "button", sidebar)
                controls = [(node, node.name, node.getRoleName()) for node in at.tree()]
                if not any(label == "Info" and role == "page tab" for _, label, role in controls):
                    panel = next(node for node, label, role in controls
                                 if label in {"Show Panel", "Show or hide the panel"} and role == "toggle button")
                    at.activate(panel)
                at.named("Customize", "button")
                at.named("Turn On Smart Search", "button")
                disclosure = at.eventually("folder disclosure", lambda: next(
                    (node for node in at.tree(sidebar) if node.name.startswith(("Show Connected Folders inside Home projects",
                                                                              "Hide Connected Folders inside Home projects"))), None))
                if disclosure.name.startswith("Show"):
                    at.activate(disclosure)
                nested_row = at.named("Bathroom remodel", "button", sidebar)
                for view in ("info", "nested", "chat"):
                    if view == "nested":
                        at.activate(nested_row)
                        at.eventually("nested folder selected", lambda:
                                      at.has_state(at.named("Bathroom remodel", "button", sidebar), at.at.STATE_SELECTED))
                    if view == "chat":
                        at.activate(at.named("Home projects", "button", sidebar))
                        at.activate(at.named("Draft a reply to the contractor — Home projects", "button", sidebar))
                        at.named("Message Worker", "entry")
                    time.sleep(0.35)
                    states[view] = report(None) | report(sidebar)
                    snapshot(output / f"{prefix}-{view}.png", window)
                if mode == "pilot":
                    info = states["info"]
                    assert info["button Add a Connected Folder"][2:] == [20, 20]
                    assert info["button New Chat"][2:] == [24, 24]
                    assert info["button Back"][2:] == [28, 26]
                    assert info["button Update Codex"][3] == round(28 * float(scale))
                    assert abs(info["button Customize"][3] - 34 * float(scale)) < 1
                    assert info["button Home projects"][2] == info["panel Connected Folders"][2], info
                    assert info["button Draft a reply to the contractor — Home projects"][2] == info["panel Chats"][2], info
                    label_pixels(output / f"{prefix}-info.png", info["button Home projects"], chat=False)
                    label_pixels(output / f"{prefix}-info.png",
                                 info["button Draft a reply to the contractor — Home projects"], chat=True)
            finally:
                subprocess.run([exe, "--quit"], timeout=8, check=False)
    (output / f"{prefix}.json").write_text(json.dumps(states, indent=2) + "\n")


def main():
    exe, destination, mode, theme, size = sys.argv[1:]
    output = Path(destination)
    if mode == "gallery":
        arguments = (["--dark"] if theme == "dark" else []) + (["--large"] if size == "large" else [])
        with at.process(exe, *arguments) as gallery:
            window = x11.wait_window("AmpleFile Component Gallery", gallery.pid)
            x11.front(window)
            path = output / f"{theme}-{'1.2' if size == 'large' else '1'}.png"
            def painted():
                snapshot(path, window)
                colors = subprocess.check_output(["magick", "identify", "-format", "%k", path], text=True)
                return int(colors) > 16
            at.eventually("gallery painted", painted)
    else:
        capture_desktop(Path(exe), output, mode, theme, size)


if __name__ == "__main__":
    main()
