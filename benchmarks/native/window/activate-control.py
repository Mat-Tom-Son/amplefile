#!/usr/bin/env python3
"""Find or activate a named AT-SPI control in the pilot's private desktop session."""
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gio, GLib

ROLES = {
    "check box": Atspi.Role.CHECK_BOX,
    "combo box": Atspi.Role.COMBO_BOX,
    "entry": Atspi.Role.ENTRY,
    "heading": Atspi.Role.HEADING,
    "list box": Atspi.Role.LIST_BOX,
    "list item": Atspi.Role.LIST_ITEM,
    "menu item": Atspi.Role.MENU_ITEM,
    "notification": Atspi.Role.NOTIFICATION,
    "page tab": Atspi.Role.PAGE_TAB,
    "page tab list": Atspi.Role.PAGE_TAB_LIST,
    "progress bar": Atspi.Role.PROGRESS_BAR,
    "push button": Atspi.Role.PUSH_BUTTON,
    "radio button": Atspi.Role.RADIO_BUTTON,
    "radio menu item": Atspi.Role.RADIO_MENU_ITEM,
    "status": Atspi.Role.STATUS_BAR,
    "table": Atspi.Role.TABLE,
    "table row": Atspi.Role.TABLE_ROW,
}


def control(operation, role, label, *args):
    expected_role = ROLES[role]
    session = Gio.bus_get_sync(Gio.BusType.SESSION)
    session.call_sync(
        "org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "Set",
        GLib.Variant("(ssv)", ("org.a11y.Status", "IsEnabled", GLib.Variant("b", True))),
        None, Gio.DBusCallFlags.NONE, 3000, None,
    )
    Atspi.set_timeout(1200, 1200)
    until = time.monotonic() + 10
    focused = []
    controls = []
    while time.monotonic() < until:
        focused.clear()
        controls.clear()
        stack = [Atspi.get_desktop(0)]
        while stack:
            node = stack.pop()
            if node is None:
                continue
            try:
                if operation == "--focused" and node.get_state_set().contains(Atspi.StateType.FOCUSED):
                    focused.append((node.get_role_name(), node.get_name()))
                name = node.get_name() if node.get_role() == expected_role else None
                if name and operation == "--activate":
                    controls.append(name)
                if name == label:
                    node.clear_cache_single()
                    if operation == "--wait":
                        return
                    if operation == "--focused" and node.get_state_set().contains(Atspi.StateType.FOCUSED):
                        return
                    if operation == "--selected" and node.get_state_set().contains(Atspi.StateType.SELECTED):
                        return
                    if operation == "--text":
                        text = node.get_text_iface()
                        if text is not None:
                            sys.stdout.write(Atspi.Text.get_text(text, 0, Atspi.Text.get_character_count(text)))
                            return
                    if operation == "--set-text":
                        editable = node.get_editable_text_iface()
                        if editable is not None and Atspi.EditableText.set_text_contents(editable, args[0]):
                            return
                    if operation == "--bounds":
                        bounds = node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
                        if bounds.width > 0 and bounds.height > 0:
                            print(bounds.x, bounds.y, bounds.width, bounds.height)
                            return
                    if operation == "--focus":
                        component = node.get_component_iface()
                        if component and component.grab_focus():
                            return
                    if operation == "--activate":
                        action = node.get_action_iface()
                        if action and action.do_action(0):
                            return
                stack.extend(node.get_child_at_index(i) for i in range(node.get_child_count()))
            except GLib.Error:
                continue
        time.sleep(.05)
    message = f"Could not {operation[2:]} {role} {label!r} in the private accessibility tree."
    if operation == "--focused":
        message += f" Focused controls: {focused!r}."
    elif operation == "--activate":
        message += f" Controls with this role: {controls!r}."
    raise SystemExit(message)


if __name__ == "__main__":
    control(*sys.argv[1:])
