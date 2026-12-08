#!/usr/bin/env python3
"""Find or activate a named AT-SPI control in the pilot's private desktop session."""
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gio, GLib


def control(operation, role, label):
    session = Gio.bus_get_sync(Gio.BusType.SESSION)
    session.call_sync(
        "org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "Set",
        GLib.Variant("(ssv)", ("org.a11y.Status", "IsEnabled", GLib.Variant("b", True))),
        None, Gio.DBusCallFlags.NONE, 3000, None,
    )
    Atspi.set_timeout(1200, 1200)
    until = time.monotonic() + 10
    while time.monotonic() < until:
        stack = [Atspi.get_desktop(0)]
        while stack:
            node = stack.pop()
            if node is None:
                continue
            try:
                if node.get_role_name() == role and node.get_name() == label:
                    if operation == "--wait":
                        return
                    if operation == "--bounds":
                        bounds = node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
                        if bounds.width > 0 and bounds.height > 0:
                            print(bounds.x, bounds.y, bounds.width, bounds.height)
                            return
                    if operation == "--activate":
                        action = node.get_action_iface()
                        if action and action.do_action(0):
                            return
                stack.extend(node.get_child_at_index(i) for i in range(node.get_child_count()))
            except GLib.Error:
                continue
        time.sleep(.05)
    raise SystemExit(f"Could not {operation[2:]} {role} {label!r} in the private accessibility tree.")


if __name__ == "__main__":
    control(*sys.argv[1:])
