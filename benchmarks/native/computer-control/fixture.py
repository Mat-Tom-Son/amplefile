"""A disposable GTK application exercised by the private-display Rust test."""
import os
import gi
gi.require_version("Gtk", "3.0")
from gi.repository import GLib, Gtk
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
def revert_text(widget):
    if widget.get_text() == "revert fixture":
        GLib.timeout_add(30, lambda: (widget.set_text("Winter report"), False)[1])
entry.connect("changed", revert_text)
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
if os.environ.get("AMPLEFILE_TEST_CARET_X11") == "1":
    entry.connect("activate", save)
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
if os.environ.get("AMPLEFILE_TEST_SPARSE_X11") == "1":
    sparse = Gtk.Window(title="Sparse controls fixture")
    sparse.move(470, 70)
    sparse.set_default_size(240, 380)
    controls = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    sparse.add(controls)
    buttons = [Gtk.Button() for _ in range(10)]
    buttons[0].set_label("Trigger sparse update")
    for blank_button in buttons:
        controls.pack_start(blank_button, True, True, 0)
        blank_button.connect("clicked", lambda *_: buttons[-1].set_label("Action delivered"))
    sparse.show_all()
    close_window = Gtk.Window(title="Close target fixture")
    close_window.move(720, 500)
    close_button = Gtk.Button(label="Close this fixture")
    close_button.connect("clicked", lambda *_: close_window.destroy())
    close_window.add(close_button)
    close_window.show_all()
if os.environ.get("AMPLEFILE_TEST_EXPANSION_X11") == "1":
    large = Gtk.Window(title="Truncated accessibility fixture")
    large.set_default_size(320, 240)
    scroll = Gtk.ScrolledWindow()
    large.add(scroll)
    rows = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    scroll.add(rows)
    scope = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    scope.get_accessible().set_name("Expansion scope")
    rows.add(scope)
    for index in range(132):
        row = Gtk.Entry()
        row.get_accessible().set_name(f"Scoped row {index}")
        row.set_text(f"scope value {index}")
        scope.add(row)
    for _ in range(520):
        rows.add(Gtk.Label(label="Other branch"))
    large.show_all()
Gtk.main()
