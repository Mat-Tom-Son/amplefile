#!/usr/bin/python3
"""Export a real Wayland toplevel for the portal chooser journey."""
import gi
gi.require_version("Gtk", "4.0")
gi.require_version("GdkWayland", "4.0")
from gi.repository import GdkWayland, Gtk, GLib

Gtk.init()
window = Gtk.Window(title="Portal Parent Fixture")
window.set_default_size(350, 280)
window.present()
surface = window.get_surface()
assert isinstance(surface, GdkWayland.WaylandToplevel)
assert surface.export_handle(
    lambda _top, token, *_args: print(f"wayland:{token}", flush=True)
), "the compositor does not expose xdg-foreign"
GLib.MainLoop().run()
