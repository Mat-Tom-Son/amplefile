"""Drive File History through its public AT-SPI roles and actions."""
from pathlib import Path
import subprocess
import sys
import time

import pyatspi as at
from gi.repository import GLib


def descendants(parent):
    yield parent
    for child in parent:
        if child is not None:
            yield from descendants(child)


def find(role, text, *, parent=None, prefix=False, index=0):
    seen = []
    for _ in range(30):
        try:
            roots = [parent] if parent is not None else [
                app for app in at.Registry.getDesktop(0) if app is not None
                and app.name == "amplefile-desktop"
            ]
            seen = [(node, node.name, node.getRole()) for root in roots for node in descendants(root)]
        except GLib.Error:  # An app or node can disappear between AT-SPI calls.
            time.sleep(0.1)
            continue
        matches = [
            node for node, name, node_role in seen
            if node_role == role and (name.startswith(text) if prefix else name == text)
        ]
        if index < len(matches):
            return matches[index]
        time.sleep(0.1)
    raise AssertionError((text, [(name, node_role) for _, name, node_role in seen]))


def click(role, name, **kwargs):
    assert find(role, name, **kwargs).queryAction().doAction(0), name


def input_event(*args):
    subprocess.run([sys.executable, Path(__file__).with_name("xinput.py"),
                    *args], check=True)


def scroll_at(x, y):
    input_event("click", str(x), str(y), "5")


def scroll_saved_text(dialog):
    initial = find(at.ROLE_LABEL, "Keep line 1", parent=dialog)
    assert not any(node.name == "Second revision" for node in descendants(dialog))
    panel = dialog.queryComponent().getExtents(at.DESKTOP_COORDS)
    for _ in range(12):
        row = initial.queryComponent().getExtents(at.DESKTOP_COORDS)
        if panel.y + 48 < row.y < panel.y + panel.height - 100:
            break
        # Scroll above the nested lists, inside the dialog's scrollable body.
        scroll_at(panel.x + panel.width - 33, panel.y + panel.height // 4)
    else:
        raise AssertionError(f"Saved Text stayed outside the dialog viewport: row {row}, dialog {panel}")

    for expected in ("Keep line 16", "Keep line 31", "Second revision"):
        for _ in range(20):
            if any(node.getRole() == at.ROLE_LABEL and node.name == expected
                   for node in descendants(dialog)):
                break
            scroll_at(row.x + row.width // 2, row.y + row.height // 2)
        else:
            raise AssertionError(f"Saved Text did not scroll to {expected!r}")


scenario = sys.argv[1]
if scenario == "menu":
    row = find(at.ROLE_LIST_ITEM, "example.txt")
    assert row.queryComponent().grabFocus()
    for _ in range(30):
        row.clearCache()
        if row.getState().contains(at.STATE_FOCUSED):
            break
        time.sleep(.1)
    else:
        raise AssertionError("The file row did not receive keyboard focus")
    input_event("key", "Shift_L+F10")
    find(at.ROLE_MENU_ITEM, "Version History", parent=find(at.ROLE_MENU, "Context Menu"))
elif scenario == "open":
    click(at.ROLE_MENU_ITEM, "Version History", parent=find(at.ROLE_MENU, "Context Menu"))
elif scenario == "confirm":
    dialog = find(at.ROLE_DIALOG, 'Restore "example.txt" to the version from ', prefix=True)
    assert dialog.getState().contains(at.STATE_MODAL)
    click(at.ROLE_PUSH_BUTTON, "Restore", parent=dialog)
else:
    dialog = find(at.ROLE_DIALOG, "Version History")
    assert dialog.getState().contains(at.STATE_MODAL)
    if scenario == "versions":
        find(at.ROLE_PUSH_BUTTON, "Compare version from ", parent=dialog, prefix=True, index=1)
        find(at.ROLE_PUSH_BUTTON, "Restore version from ", parent=dialog, prefix=True, index=1)
        assert not any(node.name == "Compare Versions" for node in descendants(dialog))
    elif scenario == "compare":
        click(at.ROLE_PUSH_BUTTON, "Compare version from ", parent=dialog, prefix=True)
    elif scenario == "current":
        find(at.ROLE_LABEL, "Removed: Second revision", parent=dialog)
        find(at.ROLE_LABEL, "Added: Current revision", parent=dialog)
        click(at.ROLE_PUSH_BUTTON, "Compare With", parent=dialog)
        menu = find(at.ROLE_MENU, "Compare With")
        current = find(at.ROLE_RADIO_MENU_ITEM, "Current File", parent=menu)
        assert current.getState().contains(at.STATE_CHECKED)
    elif scenario == "saved":
        menu = find(at.ROLE_MENU, "Compare With")
        radio = [node for node in descendants(menu) if node.getRole() == at.ROLE_RADIO_MENU_ITEM]
        assert len(radio) == 2
        selected = [node.name for node in radio if node.getState().contains(at.STATE_CHECKED)]
        assert selected == ["Current File"], selected
        saved = next(node for node in radio if node.name != "Current File")
        assert saved.queryAction().doAction(0)
        find(at.ROLE_LABEL, "Added: First revision", parent=dialog)
    elif scenario == "technical":
        # Inspect the Current File target so the observation timestamp is present.
        technical = next(node for node in descendants(dialog) if node.name == "Technical Details")
        assert technical.queryAction().doAction(0)
        find(at.ROLE_LABEL, "example.txt", parent=dialog)
        find(at.ROLE_LABEL, "Saved ", parent=dialog, prefix=True)
        read = find(at.ROLE_LABEL, "Read ", parent=dialog, prefix=True)
        assert read.name.endswith("; the file can change afterward.")
        limits = find(at.ROLE_LABEL, "Text reads:", parent=dialog, prefix=True)
        assert "200,000 lines" in limits.name
        raw = next(node for node in descendants(dialog) if node.name == "Saved Text")
        assert raw.queryAction().doAction(0)
        scroll_saved_text(dialog)
    elif scenario == "restore":
        click(at.ROLE_PUSH_BUTTON, "Restore version from ", parent=dialog, prefix=True)
    elif scenario == "undo":
        click(at.ROLE_PUSH_BUTTON, "Undo", parent=dialog)
    elif scenario == "undone":
        find(at.ROLE_STATUS_BAR, "Undo complete", parent=dialog, prefix=True)
        assert not any(node.name == "Undo" for node in descendants(dialog))
        click(at.ROLE_PUSH_BUTTON, "Close Version History", parent=dialog)
    else:
        raise ValueError(scenario)
print(scenario)
