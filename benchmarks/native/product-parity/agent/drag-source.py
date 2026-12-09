#!/usr/bin/env python3
"""Own the clipboard and export one real URI-list drag on the private X display."""
from pathlib import Path
import sys

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gtk

window = Gtk.Window(title="Agent Drop Fixture")
window.set_default_size(180, 70)
window.move(20, 120)
source = Gtk.EventBox()
source.add(Gtk.Label(label="Drag the fixture reference"))
window.add(source)
source.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, [], Gdk.DragAction.COPY)
source.drag_source_add_uri_targets()
source.connect("drag-data-get", lambda _, drag, selection, tag, timestamp:
               selection.set_uris([Path(path).resolve().as_uri() for path in sys.argv[1:]]))
window.connect("destroy", Gtk.main_quit)
window.show_all()
Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).set_text("https://example.test/agent-reference", -1)
Gtk.main()
