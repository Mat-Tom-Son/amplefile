#!/usr/bin/python3
"""AmpleFile's Linux FileChooser backend. One isolated browser view per portal request."""
import json
import mimetypes
import os
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import unquote, urlsplit

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("WebKit", "6.0")
gi.require_version("JavaScriptCore", "6.0")
from gi.repository import Gio, GLib

from model import Selection, listing, places

BUS_NAME = "org.freedesktop.impl.portal.desktop.amplefile"
FRONTEND = "org.freedesktop.portal.Desktop"
OBJECT = "/org/freedesktop/portal/desktop"
CHOOSER = "org.freedesktop.impl.portal.FileChooser"
REQUEST = "org.freedesktop.impl.portal.Request"
PAGE = "amplefile-picker://app/file-picker.html"
UI = Path(__file__).resolve().parent / "ui"
workers = ThreadPoolExecutor(max_workers=4)


def interface(name):
    if name == REQUEST:
        methods = '<method name="Close"/>'
    else:
        arguments = "".join(f'<arg type="{kind}" direction="in"/>' for kind in ("o", "s", "s", "s", "a{sv}"))
        arguments += '<arg type="u" direction="out"/><arg type="a{sv}" direction="out"/>'
        methods = "".join(f'<method name="{method}">{arguments}</method>' for method in ("OpenFile", "SaveFile", "SaveFiles"))
    return Gio.DBusNodeInfo.new_for_xml(f'<node><interface name="{name}">{methods}</interface></node>').interfaces[0]


def serve_asset(request):
    parts = urlsplit(request.get_uri())
    filename = unquote(parts.path).lstrip("/")
    target = (UI / filename).resolve()
    if parts.netloc != "app" or not target.is_relative_to(UI) or not target.is_file():
        request.finish_error(GLib.Error.new_literal(Gio.io_error_quark(), "Unknown picker asset", Gio.IOErrorEnum.NOT_FOUND))
        return
    content = GLib.Bytes.new(target.read_bytes())
    request.finish(Gio.MemoryInputStream.new_from_bytes(content), content.get_size(),
                   mimetypes.guess_type(str(target))[0] or "application/octet-stream")


def attach_parent(window, parent):
    if parent.startswith("wayland:"):
        gi.require_version("GdkWayland", "4.0")
        from gi.repository import GdkWayland
        window.realize()
        surface = window.get_surface()
        if isinstance(surface, GdkWayland.WaylandToplevel):
            surface.set_transient_for_exported(parent.removeprefix("wayland:"))
    elif parent.startswith("x11:"):
        # GTK4 exposes the surface XID, but has no wrapper for setting an X11
        # transient parent owned by another process.
        import ctypes
        import re
        if not re.fullmatch(r"x11:(?:0x)?[0-9a-fA-F]{1,8}", parent):
            return
        gi.require_version("GdkX11", "4.0")
        from gi.repository import GdkX11
        window.realize()
        surface = window.get_surface()
        if isinstance(surface, GdkX11.X11Surface):
            surface.get_display().sync()
            xlib = ctypes.CDLL("libX11.so.6")
            xlib.XOpenDisplay.argtypes = [ctypes.c_char_p]
            xlib.XOpenDisplay.restype = ctypes.c_void_p
            xlib.XSetTransientForHint.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong]
            xlib.XCloseDisplay.argtypes = [ctypes.c_void_p]
            display = xlib.XOpenDisplay(None)
            if display:
                try:
                    xlib.XSetTransientForHint(display, surface.get_xid(), int(parent[4:], 16))
                finally:
                    xlib.XCloseDisplay(display)


class Picker:
    def __init__(self, backend, handle, call, method, parent, title, options):
        self.backend, self.handle, self.call = backend, handle, call
        self.selection = Selection(method, options)
        self.window = Gtk.Window(title=(title + " — AmpleFile" if title else "AmpleFile"))
        self.window.set_icon_name("amplefile-desktop")
        self.window.set_default_size(850, 550)
        self.window.set_modal(options.get("modal", True))
        self.window.connect("close-request", lambda *_: self.finish(1))
        manager = WebKit.UserContentManager()
        manager.register_script_message_handler_with_reply("picker", None)
        manager.connect("script-message-with-reply-received::picker", self.message)
        self.web = WebKit.WebView(web_context=backend.web_context, network_session=backend.network,
                                  user_content_manager=manager)
        self.web.connect("decide-policy", self.policy)
        self.web.connect("web-process-terminated", lambda *_: self.finish(2))
        self.web.connect("load-failed", self.load_failed)
        self.web.connect("context-menu", lambda *_: True)
        self.window.set_child(self.web)
        self.title = title
        attach_parent(self.window, parent)
        self.registration = backend.bus.register_object(handle, backend.request_info, self.close_request)

    def present(self):
        self.web.load_uri(PAGE)
        self.window.present()

    def load_failed(self, view, event, uri, error):
        print(f"AmpleFile picker load failed: {error.message}", file=sys.stderr)
        self.finish(2)
        return True

    def policy(self, web, decision, kind):
        if kind == WebKit.PolicyDecisionType.NEW_WINDOW_ACTION:
            decision.ignore()
            return True
        if kind == WebKit.PolicyDecisionType.NAVIGATION_ACTION and decision.get_navigation_action().get_request().get_uri() != PAGE:
            decision.ignore()
            return True
        return False

    def close_request(self, bus, sender, path, iface, method, params, call):
        if sender != self.call.get_sender():
            call.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "Different request owner")
            return
        call.return_value(None)
        self.finish(1)

    def finish(self, code, result=None):
        if self.call is not None:
            call, self.call = self.call, None
            self.backend.requests.pop(self.handle, None)
            self.backend.bus.unregister_object(self.registration)
            call.return_value(GLib.Variant("(ua{sv})", (code, result or {})))
            self.window.destroy()
            self.window = self.web = None
            self.backend.release_when_idle()
        return True

    def message(self, manager, value, reply):
        if self.call is None or self.web.get_uri() != PAGE:
            reply.return_error_message("Closed request")
            return True
        context = value.get_context()
        def send(data):
            if self.call:
                reply.return_value(JavaScriptCore.Value.new_string(context, json.dumps(data)))
        try:
            action = json.loads(value.to_string())
            s = self.selection
            if action["op"] == "init":
                send(dict(method=s.method, folder=str(s.folder), name=s.name, files=s.files,
                          directory=s.directory, multiple=s.multiple, title=self.title, places=places(),
                          acceptLabel=s.options.get("accept_label", "").replace("_", ""),
                          filters=[f[0] for f in s.filters], filter=s.filter_index,
                          choices=s.options.get("choices", [])))
            elif action["op"] == "list":
                rules = s.filters[action["filter"]][1] if s.filters else []
                future = workers.submit(listing, action["folder"], action["hidden"], s.directory, rules)
                def deliver():
                    if self.call:
                        try:
                            send(future.result())
                        except Exception as error:
                            reply.return_error_message(str(error))
                    return False
                future.add_done_callback(lambda _: GLib.idle_add(deliver))
            elif action["op"] == "cancel":
                send(None)
                self.finish(1)
            elif action["op"] == "accept":
                paths = s.chosen_paths(action["folder"], action["selected"], action["name"])
                result = {"uris": GLib.Variant("as", [p.as_uri() for p in paths])}
                if s.filters:
                    result["current_filter"] = GLib.Variant("(sa(us))", s.filters[action["filter"]])
                if s.options.get("choices"):
                    choices = [(key, action["choices"][key]) for key, *_ in s.options["choices"]]
                    result["choices"] = GLib.Variant("a(ss)", choices)
                if s.method == "SaveFile" and os.path.lexists(paths[0]):
                    confirm = Gtk.MessageDialog(transient_for=self.window, modal=True,
                        text=f'Replace “{paths[0].name}”?', secondary_text="Saving will replace the existing file.")
                    confirm.add_button("Cancel", Gtk.ResponseType.CANCEL)
                    confirm.add_button("Replace", Gtk.ResponseType.ACCEPT)
                    confirm.set_default_response(Gtk.ResponseType.CANCEL)
                    confirm.set_destroy_with_parent(True)
                    def answered(dialog, response):
                        dialog.destroy()
                        send(None)
                        if response == Gtk.ResponseType.ACCEPT:
                            self.finish(0, result)
                    confirm.connect("response", answered)
                    confirm.present()
                else:
                    send(None)
                    self.finish(0, result)
            else:
                reply.return_error_message("Unknown picker action")
        except Exception as error:
            reply.return_error_message(str(error))
        return True


class Backend:
    def __init__(self, quit_idle=None):
        self.quit_idle = quit_idle
        self.idle_timer = 0
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.requests = {}
        self.request_info = interface(REQUEST)
        self.web_context = None
        self.bus.register_object(OBJECT, interface(CHOOSER), self.choose)
        self.bus.signal_subscribe("org.freedesktop.DBus", "org.freedesktop.DBus", "NameOwnerChanged",
                                  "/org/freedesktop/DBus", FRONTEND, Gio.DBusSignalFlags.NONE, self.owner_changed)

    def release_when_idle(self):
        if self.requests or self.quit_idle is None or self.idle_timer:
            return
        def release():
            self.idle_timer = 0
            if not self.requests:
                self.quit_idle()
            return False
        # D-Bus activates a fresh backend for the next request.
        self.idle_timer = GLib.timeout_add_seconds(30, release)

    def start_browser(self):
        # The frontend waits for our bus name during startup. GTK and WebKit
        # may ask that same frontend for settings, so initialize them only on
        # the first chooser request, when it is ready to answer.
        global Gtk, JavaScriptCore, WebKit
        if self.web_context is not None:
            return
        from gi.repository import Gtk, JavaScriptCore, WebKit
        Gtk.init()
        self.web_context = WebKit.WebContext.new()
        self.web_context.register_uri_scheme("amplefile-picker", serve_asset)
        security = self.web_context.get_security_manager()
        security.register_uri_scheme_as_secure("amplefile-picker")
        security.register_uri_scheme_as_cors_enabled("amplefile-picker")
        self.network = WebKit.NetworkSession.new_ephemeral()

    def owner_changed(self, bus, sender, path, iface, signal, params):
        old = params.unpack()[1]
        for request in list(self.requests.values()):
            if request.call.get_sender() == old:
                request.finish(1)

    def choose(self, bus, sender, path, iface, method, params, call):
        try:
            owner = bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                "GetNameOwner", GLib.Variant("(s)", (FRONTEND,)), GLib.VariantType.new("(s)"),
                Gio.DBusCallFlags.NONE, 2000, None).unpack()[0]
            if sender != owner:
                call.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "Use the desktop portal")
                return
            handle, app_id, parent, title, options = params.unpack()
            if handle in self.requests:
                raise ValueError("Duplicate file chooser request")
            if self.idle_timer:
                GLib.source_remove(self.idle_timer)
                self.idle_timer = 0
            self.start_browser()
            picker = Picker(self, handle, call, method, parent, title, options)
            self.requests[handle] = picker
            try:
                picker.present()
            except Exception:
                picker.finish(2)
                return
        except Exception as error:
            print(f"AmpleFile chooser: {error}", file=sys.stderr)
            call.return_value(GLib.Variant("(ua{sv})", (2, {})))


if __name__ == "__main__":
    GLib.set_prgname("amplefile-desktop")
    GLib.set_application_name("AmpleFile")
    loop = GLib.MainLoop()
    backend = Backend(loop.quit)
    Gio.bus_own_name_on_connection(backend.bus, BUS_NAME, Gio.BusNameOwnerFlags.NONE,
                                   None, lambda *_: loop.quit())
    loop.run()
