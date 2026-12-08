"""A disposable GTK application exercised by the private-display Rust test."""
import os
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk
w = Gtk.Window(title="AmpleFile accessibility qualification")
inactive_test = os.environ.get("AMPLEFILE_TEST_INACTIVE_X11") == "1"
if inactive_test:
    w.move(30, 30)
    w.set_default_size(380, 240)
save_count = 0
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
w.add(box)
entry = Gtk.Entry()
entry.get_accessible().set_name("Document title")
box.add(entry)
password = Gtk.Entry()
password.set_visibility(False)
password.get_accessible().set_name("Private field")
password.set_text("fixture protected value")
box.add(password)
button = Gtk.Button(label="Save document")
def save(_button):
    global save_count
    save_count += 1
    suffix = f" ({save_count})" if inactive_test else ""
    outcome.set_text("Saved " + entry.get_text() + suffix)
button.connect("clicked", save)
box.add(button)
outcome = Gtk.Label(label="Waiting for Save")
box.add(outcome)
w.connect("destroy", Gtk.main_quit)
w.show_all()
if inactive_test:
    other = Gtk.Window(title="Another foreground window")
    other.add(Gtk.Label(label="Foreground fixture"))
    other.set_default_size(320, 200)
    other.move(650, 40)
    other.show_all()
Gtk.main()
