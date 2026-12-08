import ctypes as c
import sys
import time

x = c.CDLL("libX11.so.6")
xt = c.CDLL("libXtst.so.6")
x.XOpenDisplay.restype = c.c_void_p
x.XStringToKeysym.restype = c.c_ulong
x.XKeysymToKeycode.argtypes = [c.c_void_p, c.c_ulong]
x.XFlush.argtypes = [c.c_void_p]
x.XSetInputFocus.argtypes = [c.c_void_p, c.c_ulong, c.c_int, c.c_ulong]
xt.XTestFakeMotionEvent.argtypes = [c.c_void_p, c.c_int, c.c_int, c.c_int, c.c_ulong]
xt.XTestFakeButtonEvent.argtypes = [c.c_void_p, c.c_uint, c.c_int, c.c_ulong]
xt.XTestFakeKeyEvent.argtypes = [c.c_void_p, c.c_uint, c.c_int, c.c_ulong]
display = x.XOpenDisplay(None)
assert display
cmd, *args = sys.argv[1:]
class WindowAttributes(c.Structure):
    _fields_ = [
        *[(key, c.c_int) for key in ("x", "y", "width", "height", "border_width", "depth")],
        ("visual", c.c_void_p), ("root", c.c_ulong),
        *[(key, c.c_int) for key in ("class", "bit_gravity", "win_gravity", "backing_store")],
        ("backing_planes", c.c_ulong), ("backing_pixel", c.c_ulong),
        ("save_under", c.c_int), ("colormap", c.c_ulong),
        ("map_installed", c.c_int), ("map_state", c.c_int),
        *[(key, c.c_long) for key in ("all_event_masks", "your_event_mask", "do_not_propagate_mask")],
        ("override_redirect", c.c_int), ("screen", c.c_void_p),
    ]

if cmd == "window":
    x.XDefaultRootWindow.argtypes = [c.c_void_p]
    x.XDefaultRootWindow.restype = c.c_ulong
    x.XQueryTree.argtypes = [c.c_void_p, c.c_ulong, c.POINTER(c.c_ulong), c.POINTER(c.c_ulong), c.POINTER(c.POINTER(c.c_ulong)), c.POINTER(c.c_uint)]
    x.XFetchName.argtypes = [c.c_void_p, c.c_ulong, c.POINTER(c.c_char_p)]
    x.XMoveResizeWindow.argtypes = [c.c_void_p, c.c_ulong, c.c_int, c.c_int, c.c_uint, c.c_uint]
    parent, root, wins, n = c.c_ulong(), c.c_ulong(), c.POINTER(c.c_ulong)(), c.c_uint()
    x.XQueryTree(display, x.XDefaultRootWindow(display), c.byref(root), c.byref(parent), c.byref(wins), c.byref(n))
    x.XGetWindowAttributes.argtypes = [c.c_void_p, c.c_ulong, c.POINTER(WindowAttributes)]
    for win in reversed(list(wins[:n.value])):
        attributes = WindowAttributes()
        if not x.XGetWindowAttributes(display, win, c.byref(attributes)) or attributes.map_state != 2:
            continue
        name = c.c_char_p()
        matched = x.XFetchName(display, win, c.byref(name)) and args[0] in name.value.decode(errors="ignore")
        if args[0] == "largest":
            matched = attributes.width > 600 and attributes.height > 500
        if matched:
            if len(args) == 5:
                x.XMoveResizeWindow(display, win, *map(int, args[1:]))
            print(hex(win))
            break
    else:
        sys.exit(1)
elif cmd == "focus":
    x.XSetInputFocus(display, int(args[0], 0), 1, 0)
elif cmd == "click":
    a, b, *button = map(int, args)
    xt.XTestFakeMotionEvent(display, 0, a, b, 0)
    for state in [1, 0]:
        xt.XTestFakeButtonEvent(display, button[0] if button else 1, state, 0)
elif cmd in {"key", "type"}:
    if cmd == "type":
        for char in args[0]:
            keys = {" ": "space", "-": "minus", "#": "Shift_L+3"}.get(char, char)
            if char.isupper():
                keys = "Shift_L+" + char.lower()
            codes = [x.XKeysymToKeycode(display, x.XStringToKeysym(key.encode())) for key in keys.split("+")]
            assert all(codes), keys
            for code in codes:
                xt.XTestFakeKeyEvent(display, code, 1, 0)
            for code in reversed(codes):
                xt.XTestFakeKeyEvent(display, code, 0, 0)
    else:
        codes = [x.XKeysymToKeycode(display, x.XStringToKeysym(key.encode())) for key in args[0].split("+")]
        assert all(codes), args
        for code in codes:
            xt.XTestFakeKeyEvent(display, code, 1, 0)
        for code in reversed(codes):
            xt.XTestFakeKeyEvent(display, code, 0, 0)
x.XFlush(display)
time.sleep(0.12)
