"""Send the EWMH maximize request to the private window manager."""
import ctypes as c


class ClientMessage(c.Structure):
    _fields_ = [("type", c.c_int), ("serial", c.c_ulong), ("send_event", c.c_int),
                ("display", c.c_void_p), ("window", c.c_ulong), ("message_type", c.c_ulong),
                ("format", c.c_int), ("data", c.c_long * 5)]


class Event(c.Union):
    _fields_ = [("client", ClientMessage), ("padding", c.c_long * 24)]


def maximize(window):
    xlib = c.CDLL("libX11.so.6")
    xlib.XOpenDisplay.argtypes = [c.c_char_p]
    xlib.XOpenDisplay.restype = c.c_void_p
    xlib.XDefaultRootWindow.argtypes = [c.c_void_p]
    xlib.XDefaultRootWindow.restype = c.c_ulong
    xlib.XInternAtom.argtypes = [c.c_void_p, c.c_char_p, c.c_int]
    xlib.XInternAtom.restype = c.c_ulong
    xlib.XSendEvent.argtypes = [c.c_void_p, c.c_ulong, c.c_int, c.c_long, c.POINTER(Event)]
    xlib.XCloseDisplay.argtypes = [c.c_void_p]

    display = xlib.XOpenDisplay(None)
    if not display:
        raise RuntimeError("Cannot open the private X11 display")
    try:
        state, horizontal, vertical = (
            xlib.XInternAtom(display, name, False) for name in
            (b"_NET_WM_STATE", b"_NET_WM_STATE_MAXIMIZED_HORZ", b"_NET_WM_STATE_MAXIMIZED_VERT")
        )
        event = Event()
        event.client = ClientMessage(33, 0, True, display, window, state, 32,
                                     (c.c_long * 5)(1, horizontal, vertical, 2, 0))
        mask = (1 << 20) | (1 << 19)  # SubstructureRedirect | SubstructureNotify
        if not xlib.XSendEvent(display, xlib.XDefaultRootWindow(display), False, mask, c.byref(event)):
            raise RuntimeError("Cannot send the X11 maximize request")
    finally:
        xlib.XCloseDisplay(display)


def expose(window):
    xlib = c.CDLL("libX11.so.6")
    xlib.XOpenDisplay.argtypes = [c.c_char_p]
    xlib.XOpenDisplay.restype = c.c_void_p
    xlib.XClearArea.argtypes = [c.c_void_p, c.c_ulong, c.c_int, c.c_int, c.c_uint, c.c_uint, c.c_int]
    xlib.XCloseDisplay.argtypes = [c.c_void_p]
    display = xlib.XOpenDisplay(None)
    if not display:
        raise RuntimeError("Cannot open the private X11 display")
    try:
        xlib.XClearArea(display, window, 0, 0, 0, 0, True)
    finally:
        xlib.XCloseDisplay(display)
