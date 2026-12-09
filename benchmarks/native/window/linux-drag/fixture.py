#!/usr/bin/python3
"""An independent GTK drag-and-drop peer for the real desktop window."""

import argparse
import os
from pathlib import Path

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gtk

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("receipt", type=Path)
parser.add_argument("mode", choices=["receive", "text", "uris", "file", "mixed", "plain-file"])
parser.add_argument("--maximize", action="store_true")
parser.add_argument("--width", type=int, default=260)
args = parser.parse_args()

window = Gtk.Window(title="External Drag Fixture")
window.set_default_size(args.width, 300)
window.move(1150, 120)
window.connect("destroy", Gtk.main_quit)
pane = Gtk.EventBox()
pane.add(Gtk.Label(label="External Drag Fixture"))
window.add(pane)

if args.mode == "receive":
    targets = [
        Gtk.TargetEntry.new("text/uri-list", 0, 0),
        Gtk.TargetEntry.new("x-special/gnome-copied-files", 0, 1),
    ]
    actions = Gdk.DragAction.COPY
    if os.environ.get("GDK_BACKEND") != "wayland":
        actions |= Gdk.DragAction.MOVE | Gdk.DragAction.LINK
    pane.drag_dest_set(Gtk.DestDefaults.ALL, targets, actions)

    def receive(widget, context, x, y, selection, info, timestamp):
        del widget, x, y
        data = selection.get_data()
        suffix = {Gdk.DragAction.COPY: "copy", Gdk.DragAction.MOVE: "move",
                  Gdk.DragAction.LINK: "link"}[context.get_selected_action()]
        (args.receipt / suffix).write_bytes(data)
        Gtk.drag_finish(context, True, False, timestamp)

    pane.connect("drag-data-received", receive)
else:
    mime = "text/plain" if args.mode in ("text", "plain-file") else "text/uri-list"
    pane.drag_source_set(Gdk.ModifierType.BUTTON1_MASK,
                         [Gtk.TargetEntry.new(mime, 0, 0)], Gdk.DragAction.COPY)

    def send(widget, context, selection, info, timestamp):
        del widget, context, info, timestamp
        file_uri = (args.receipt.parent / "Dropped Reference #1.txt").as_uri()
        data = {
            "text": b"https://example.org/plain\n",
            "uris": b"# browser link\r\nhttps://example.org/uri?id=1\r\n",
            "file": f"{file_uri}\r\n".encode(),
            "mixed": (f"{(args.receipt.parent / 'Mixed Reference.txt').as_uri()}\r\n"
                      "https://example.org/mixed\r\n").encode(),
            "plain-file": (args.receipt.parent / "Plain URI Reference.txt").as_uri().encode(),
        }[args.mode]
        selection.set(selection.get_target(), 8, data)

    pane.connect("drag-data-get", send)

if args.maximize:
    window.maximize()
window.show_all()
print("ready", flush=True)
Gtk.main()
