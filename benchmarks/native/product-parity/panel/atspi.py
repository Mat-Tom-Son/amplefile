import sys
import time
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
    assert named("Connected Folder color presets", at.ROLE_PANEL)
elif scenario == "selected-icon-page":
    assert named("Use Smile Icon", at.ROLE_TOGGLE_BUTTON).getState().contains(at.STATE_PRESSED)
    assert not any(node.name == "Use Folder Icon" for node in tree)
elif scenario == "bad-role":
    assert not any(node.name == "Role Purpose" for node in tree)
    retry = named("Try Again", at.ROLE_PUSH_BUTTON)
    assert retry.queryAction().doAction(0)
elif scenario == "recovered-role":
    named("Role Purpose", at.ROLE_ENTRY)
elif scenario == "open-customize":
    assert named("Customize", at.ROLE_PUSH_BUTTON).queryAction().doAction(0)
elif scenario == "open-place":
    assert named(sys.argv[2], at.ROLE_PUSH_BUTTON).queryAction().doAction(0)
elif scenario == "worker-instructions":
    field = named("Instructions", at.ROLE_ENTRY)
    assert field.queryComponent().grabFocus()
    assert field.queryEditableText().setTextContents(sys.argv[2])
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        field.clearCache()
        if (field.getState().contains(at.STATE_FOCUSED)
                and field.queryText().getText(0, -1) == sys.argv[2]):
            break
        time.sleep(.05)
    else:
        raise AssertionError("Worker Instructions did not receive the focused edit")
elif scenario == "close-customize":
    assert named("Close Customize Connected Folder", at.ROLE_PUSH_BUTTON).queryAction().doAction(0)
elif scenario == "root":
    assert not any(node.name == "Connect This Folder" for node in tree)
    assert named("Set Up AI…", at.ROLE_PUSH_BUTTON)
elif scenario == "unconnected":
    assert named("Connect This Folder", at.ROLE_PUSH_BUTTON)
    assert named("Set Up AI…", at.ROLE_PUSH_BUTTON)
print(scenario)
