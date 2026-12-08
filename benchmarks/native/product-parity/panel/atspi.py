import sys
import time
from gi.repository import GLib
import pyatspi as at

def descendants(parent):
    yield parent
    for child in parent:
        if child is not None:
            yield from descendants(child)

tree = list(descendants(at.Registry.getDesktop(0)))
def named(text, role):
    matches = [node for node in tree if node.name == text and node.getRole() == role]
    assert len(matches) == 1, [(node.name, node.getRoleName()) for node in tree[:40]]
    return matches[0]

def edit_instructions(expected):
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        try:
            field = next(node for node in descendants(at.Registry.getDesktop(0))
                         if node.name == "Instructions" and node.getRole() == at.ROLE_ENTRY)
            assert field.queryComponent().grabFocus()
            assert field.queryEditableText().setTextContents(expected)
            break
        except (GLib.Error, StopIteration):
            time.sleep(.05)
    else:
        raise AssertionError("Worker Instructions did not become editable")
    while time.monotonic() < deadline:
        field.clearCache()
        if (field.getState().contains(at.STATE_FOCUSED)
                and field.queryText().getText(0, -1) == expected):
            return
        time.sleep(.05)
    raise AssertionError("Worker Instructions did not receive the focused edit")

scenario = sys.argv[1]
if scenario in {"Info", "History"}:
    group = named("Panel", at.ROLE_PAGE_TAB_LIST)
    tab = named(scenario, at.ROLE_PAGE_TAB)
    assert tab.parent == group
    assert tab.getState().contains(at.STATE_SELECTED)
    assert tab.getState().contains(at.STATE_FOCUSABLE)
    assert named("Hide Panel", at.ROLE_TOGGLE_BUTTON).getState().contains(at.STATE_PRESSED)
elif scenario in {"select-icon", "select-color"}:
    _, kind = scenario.split("-")
    node = named(f"Use {sys.argv[2]} {kind.title()}", at.ROLE_TOGGLE_BUTTON)
    assert node.queryAction().doAction(0)
elif scenario == "color":
    assert named("Use Rose Color", at.ROLE_TOGGLE_BUTTON).getState().contains(at.STATE_PRESSED)
elif scenario == "selected-icon-page":
    assert named("Use Smile Icon", at.ROLE_TOGGLE_BUTTON).getState().contains(at.STATE_PRESSED)
    assert not any(node.name == "Use Folder Icon" for node in tree)
elif scenario == "bad-role":
    assert not any(node.name == "Role Purpose" for node in tree)
    retry = named("Try Again", at.ROLE_PUSH_BUTTON)
    assert retry.queryAction().doAction(0)
elif scenario == "recovered-role":
    named("About Role", at.ROLE_PUSH_BUTTON)
    named("About Instructions", at.ROLE_PUSH_BUTTON)
    assert named("Edit Role", at.ROLE_PUSH_BUTTON).queryAction().doAction(0)
elif scenario == "add-role-entry":
    named("Purpose", at.ROLE_ENTRY)
    assert named("Add Ask It For entry", at.ROLE_PUSH_BUTTON).queryAction().doAction(0)
elif scenario == "fill-role-entry":
    assert named("Ask It For, entry 1", at.ROLE_ENTRY).queryEditableText().setTextContents("A timeline")
elif scenario == "save-role":
    assert named("Save", at.ROLE_PUSH_BUTTON).queryAction().doAction(0)
elif scenario == "edit-role-purpose":
    purpose = named("Purpose", at.ROLE_ENTRY)
    assert purpose.queryComponent().grabFocus()
    assert purpose.queryEditableText().setTextContents("Discard this Role edit")
elif scenario == "role-edit-cancelled":
    assert not any(node.name == "Purpose" and node.getRole() == at.ROLE_ENTRY for node in tree)
    named("Edit Role", at.ROLE_PUSH_BUTTON)
    named("Close Customize Connected Folder", at.ROLE_PUSH_BUTTON)
elif scenario == "two-folder-tabs":
    group = named("Folder Tabs", at.ROLE_PAGE_TAB_LIST)
    assert sum(node.getRole() == at.ROLE_PAGE_TAB for node in descendants(group)) == 2
elif scenario == "focus-customize-card":
    assert named("Customize Connected Folder", at.ROLE_DIALOG).queryComponent().grabFocus()
elif scenario == "contrast-warning":
    assert any(node.name == "Choose a higher-contrast accent." for node in tree)
elif scenario == "appearance-ready":
    for _ in range(30):
        try:
            options = next(node for node in descendants(at.Registry.getDesktop(0))
                           if node.name == "Appearance Options")
            if options.getState().contains(at.STATE_ENABLED):
                break
        except (GLib.Error, StopIteration):
            pass
        time.sleep(.1)
    else:
        raise AssertionError("Appearance Options stayed disabled after saving")
elif scenario in {"appearance-command", "appearance-menu-item"}:
    if scenario == "appearance-command":
        options = named("Appearance Options", at.ROLE_PUSH_BUTTON)
        assert options.queryAction().doAction(0)
    for attempt in range(50):
        try:
            matches = [node for node in descendants(at.Registry.getDesktop(0))
                       if node.getRole() == at.ROLE_MENU_ITEM and node.name == sys.argv[2]
                       and node.parent.name == "Appearance Options"]
            if len(matches) == 1:
                assert matches[0].queryAction().doAction(0)
                break
        except GLib.Error:
            pass
        time.sleep(.1)
    else:
        raise AssertionError(f"No {sys.argv[2]} command in Appearance Options")
elif scenario == "focus-instructions":
    assert named("Instructions", at.ROLE_ENTRY).queryComponent().grabFocus()
elif scenario == "worker-instructions":
    edit_instructions(sys.argv[2])
elif scenario == "close-customize":
    assert named("Close Customize Connected Folder", at.ROLE_PUSH_BUTTON).queryAction().doAction(0)
elif scenario == "customize-closed":
    for _ in range(30):
        try:
            apps = [app for app in at.Registry.getDesktop(0) if app.name == "amplefile-desktop"]
            if apps and not any(node.name == "Close Customize Connected Folder"
                                for app in apps for node in descendants(app)):
                break
        except GLib.Error:
            pass
        time.sleep(.1)
    else:
        raise AssertionError("Customize stayed open in the file window")
elif scenario == "absent":
    assert any(app.name == "amplefile-desktop" for app in at.Registry.getDesktop(0))
    assert not any(node.name == sys.argv[2] for node in tree), sys.argv[2]
elif scenario in {"find", "find-prefix", "act", "open-chat", "disabled", "open-place"}:
    label = f"{sys.argv[2]} — Test Folder" if scenario == "open-chat" else sys.argv[2]
    for _ in range(50):
        try:
            matches = [node for node in descendants(at.Registry.getDesktop(0))
                       if (node.name.startswith(label) if scenario in {"open-chat", "find-prefix"} else node.name == label)
                        and (scenario != "open-place" or node.getRole() == at.ROLE_PUSH_BUTTON)]
            if len(matches) == 1:
                if scenario == "disabled":
                    assert not matches[0].getState().contains(at.STATE_ENABLED)
                elif scenario in {"act", "open-chat", "open-place"}:
                    assert matches[0].queryAction().doAction(0)
                break
        except GLib.Error:
            pass
        time.sleep(.1)
    else:
        raise AssertionError(label)
elif scenario == "root":
    assert not any(node.name == "Connect This Folder" for node in tree)
    assert named("Set Up AI…", at.ROLE_PUSH_BUTTON)
elif scenario == "unconnected":
    assert named("Connect This Folder", at.ROLE_PUSH_BUTTON)
    assert named("Set Up AI…", at.ROLE_PUSH_BUTTON)
print(scenario)
