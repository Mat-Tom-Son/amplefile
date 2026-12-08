import os
from pathlib import Path
from gi.repository import Gio, GLib

# A private portal peer lets the window use the normal chooser request API
# while the test selects a disposable destination.
iface = Gio.DBusNodeInfo.new_for_xml("""
<node>
  <interface name="org.freedesktop.portal.FileChooser">
    <method name="SaveFile">
      <arg type="s" direction="in"/>
      <arg type="s" direction="in"/>
      <arg type="a{sv}" direction="in"/>
      <arg type="o" direction="out"/>
    </method>
    <method name="OpenFile">
      <arg type="s" direction="in"/>
      <arg type="s" direction="in"/>
      <arg type="a{sv}" direction="in"/>
      <arg type="o" direction="out"/>
    </method>
    <property name="version" type="u" access="read"/>
  </interface>
</node>
""").interfaces[0]
base = Path(os.environ["PANEL_TEST_RUN"])
conn = Gio.bus_get_sync(Gio.BusType.SESSION, None)
conn.call_sync(
    "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
    GLib.Variant("(su)", ("org.freedesktop.portal.Desktop", 4)), GLib.VariantType("(u)"),
    Gio.DBusCallFlags.NONE, -1, None,
)

def choose(conn, sender, path, interface, method, parameters, call):
    destination = base / (
        "field-notes-appearance.connected-folder.json" if method == "SaveFile"
        else "field-notes-appearance.proposal"
    )
    _, _, options = parameters.unpack()
    if method == "OpenFile":
        assert options["filters"] == [("JSON Files", [(0, "*.json")])], options
        with (base / "open-tokens").open("a") as log:
            print(options["handle_token"], file=log)
    name = sender.lstrip(":").replace(".", "_")
    handle = f"/org/freedesktop/portal/desktop/request/{name}/{options['handle_token']}"
    call.return_value(GLib.Variant("(o)", (handle,)))
    (base / ("chosen-" + method)).write_text(str(options.get("current_name", "")))
    def respond():
        conn.emit_signal(
            None, handle, "org.freedesktop.portal.Request", "Response",
            GLib.Variant("(ua{sv})", (0, {"uris": GLib.Variant("as", [destination.as_uri()])})),
        )
        return False
    GLib.timeout_add(150, respond)

conn.register_object(
    "/org/freedesktop/portal/desktop", iface, choose,
    lambda *args: GLib.Variant("u", 4), None,
)
(base / "chooser-ready").touch()
GLib.MainLoop().run()
