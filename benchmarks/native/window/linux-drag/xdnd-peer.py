#!/usr/bin/python3
"""A receiver that withholds XdndStatus to test source flow control."""

import ctypes as C
from pathlib import Path
import sys
import time


class ClientMessage(C.Structure):
    _fields_ = [("type", C.c_int), ("serial", C.c_ulong), ("send_event", C.c_int),
                ("display", C.c_void_p), ("window", C.c_ulong), ("message_type", C.c_ulong),
                ("format", C.c_int), ("data", C.c_long * 5)]


class Event(C.Union):
    _fields_ = [("type", C.c_int), ("client", ClientMessage), ("padding", C.c_long * 24)]


def main():
    evidence = Path(sys.argv[1])
    x = C.CDLL("libX11.so.6")
    display, window, integer = C.c_void_p, C.c_ulong, C.c_int
    x.XOpenDisplay.argtypes, x.XOpenDisplay.restype = [C.c_char_p], display
    x.XDefaultRootWindow.argtypes, x.XDefaultRootWindow.restype = [display], window
    x.XCreateSimpleWindow.argtypes = [display, window, integer, integer, C.c_uint,
                                     C.c_uint, C.c_uint, C.c_ulong, C.c_ulong]
    x.XCreateSimpleWindow.restype = window
    x.XInternAtom.argtypes, x.XInternAtom.restype = [display, C.c_char_p, integer], window
    x.XChangeProperty.argtypes = [display, window, window, window, integer, integer,
                                  C.POINTER(C.c_ulong), integer]
    x.XMapWindow.argtypes = [display, window]
    x.XSync.argtypes = [display, integer]
    x.XPending.argtypes = [display]
    x.XNextEvent.argtypes = [display, C.POINTER(Event)]
    x.XSendEvent.argtypes = [display, window, integer, C.c_long, C.POINTER(Event)]
    connection = x.XOpenDisplay(None)
    assert connection
    root = x.XDefaultRootWindow(connection)
    target = x.XCreateSimpleWindow(connection, root, 1150, 120, 260, 300, 0, 0, 0xe5e5e5)
    atoms = {name: x.XInternAtom(connection, name.encode(), 0) for name in
             ("ATOM", "XdndAware", "XdndPosition", "XdndStatus", "XdndActionCopy")}
    version = C.c_ulong(5)
    x.XChangeProperty(connection, target, atoms["XdndAware"], atoms["ATOM"],
                      32, 0, C.byref(version), 1)
    x.XMapWindow(connection, target)
    x.XSync(connection, 0)
    print("ready", flush=True)

    source = None
    replied = False
    while True:
        while x.XPending(connection):
            event = Event()
            x.XNextEvent(connection, C.byref(event))
            if event.type == 33 and event.client.message_type == atoms["XdndPosition"]:
                source, _, coordinates, _, _ = event.client.data
                with (evidence / "positions").open("a") as log:
                    log.write(f"{coordinates >> 16},{coordinates & 0xffff}\n")
        if source and not replied and (evidence / "allow-status").exists():
            status = Event()
            status.client = ClientMessage(33, 0, 0, connection, source, atoms["XdndStatus"], 32,
                                          (C.c_long * 5)(target, 3, 0, 0, atoms["XdndActionCopy"]))
            x.XSendEvent(connection, source, 0, 0, C.byref(status))
            x.XSync(connection, 0)
            replied = True
        time.sleep(.01)


if __name__ == "__main__":
    main()
