"""Private Settings portal used by the X11 window journeys."""
import os

from gi.repository import Gio, GLib

BUS = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
INTERFACE = "org.freedesktop.portal.Settings"


def portal_frontend(bus=None):
    if bus is None:
        bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    request = bus.call_sync(
        "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        "RequestName", GLib.Variant("(su)", (BUS, 4)),
        None, Gio.DBusCallFlags.NONE, 2500, None,
    )
    assert request.unpack()[0] in (1, 4), "private portal name is occupied"
    return bus


class PortalSettings:
    def __init__(self, values, bus=None):
        self.values = values
        self.reads = 0
        self.bus = portal_frontend(bus)
        data = Gio.DBusNodeInfo.new_for_xml(f"""
            <node><interface name="{INTERFACE}">
              <method name="ReadAll">
                <arg type="as" direction="in"/>
                <arg type="a{{sa{{sv}}}}" direction="out"/>
              </method>
              <signal name="SettingChanged">
                <arg type="s"/><arg type="s"/><arg type="v"/>
              </signal>
            </interface></node>
        """)
        self.bus.register_object(PATH, data.interfaces[0], self.read_all, None, None)

    def restart(self, values):
        self.bus.call_sync(
            "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
            "ReleaseName", GLib.Variant("(s)", (BUS,)),
            None, Gio.DBusCallFlags.NONE, 2500, None,
        )
        fresh = Gio.DBusConnection.new_for_address_sync(
            os.environ["DBUS_SESSION_BUS_ADDRESS"],
            Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT |
            Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION, None, None,
        )
        assert fresh.get_unique_name() != self.bus.get_unique_name()
        return PortalSettings(values, fresh)

    def read_all(self, _bus, _sender, _path, _interface, _method, params, call):
        self.reads += 1
        (groups,) = params.unpack()
        values = {group: data for group, data in self.values.items() if group in groups}
        call.return_value(GLib.Variant("(a{sa{sv}})", (values,)))

    def change(self, group, key, value):
        self.values.setdefault(group, {})[key] = value
        self.bus.emit_signal(
            None, PATH, INTERFACE, "SettingChanged", GLib.Variant("(ssv)", (group, key, value)),
        )

    @staticmethod
    def dispatch():
        while GLib.MainContext.default().iteration(False):
            pass
