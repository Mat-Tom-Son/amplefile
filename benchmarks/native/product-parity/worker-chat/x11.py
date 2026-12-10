"""Small XTest input driver for the private Xvfb display."""
import ctypes as C
import time


class WindowAttributes(C.Structure):
    _fields_ = [
        *((name, C.c_int) for name in ("x", "y", "width", "height", "border_width", "depth")),
        ("visual", C.c_void_p), ("root", C.c_ulong),
        *((name, C.c_int) for name in ("window_class", "bit_gravity", "win_gravity", "backing_store")),
        ("backing_planes", C.c_ulong), ("backing_pixel", C.c_ulong), ("save_under", C.c_int),
        ("colormap", C.c_ulong), ("map_installed", C.c_int), ("map_state", C.c_int),
        *((name, C.c_long) for name in ("all_events", "your_events", "do_not_propagate")),
        ("override_redirect", C.c_int), ("screen", C.c_void_p),
    ]


class Display:
    def __init__(self):
        xlib = C.CDLL("libX11.so.6")
        xtest = C.CDLL("libXtst.so.6")

        def bind(library, name, result, *arguments):
            function = getattr(library, name)
            function.restype = result
            function.argtypes = arguments
            return function

        pointer, window, integer, unsigned = C.c_void_p, C.c_ulong, C.c_int, C.c_uint
        window_ref = C.POINTER(window)
        unsigned_ref = C.POINTER(unsigned)
        self.display = bind(xlib, "XOpenDisplay", pointer, C.c_char_p)(None)
        assert self.display, "Xvfb display is required"
        self.root = bind(xlib, "XDefaultRootWindow", window, pointer)(self.display)
        self.tree = bind(xlib, "XQueryTree", integer, pointer, window, window_ref,
                         window_ref, C.POINTER(window_ref), unsigned_ref)
        self.attributes = bind(xlib, "XGetWindowAttributes", integer, pointer, window, C.POINTER(WindowAttributes))
        self.name = bind(xlib, "XFetchName", integer, pointer, window, C.POINTER(C.c_char_p))
        self.free = bind(xlib, "XFree", integer, pointer)
        self.set_focus = bind(xlib, "XSetInputFocus", integer, pointer, window, integer, window)
        self.raise_window = bind(xlib, "XRaiseWindow", integer, pointer, window)
        self.move_resize_window = bind(
            xlib, "XMoveResizeWindow", integer, pointer, window, integer, integer, unsigned, unsigned
        )
        self.sync = bind(xlib, "XSync", integer, pointer, integer)
        self.clear = bind(xlib, "XClearArea", integer, pointer, window,
                          integer, integer, unsigned, unsigned, integer)
        self.motion = bind(xtest, "XTestFakeMotionEvent", integer, pointer, integer, integer, integer, window)
        self.mouse = bind(xtest, "XTestFakeButtonEvent", integer, pointer, unsigned, integer, window)
        self.event = bind(xtest, "XTestFakeKeyEvent", integer, pointer, unsigned, integer, window)
        self.symbol = bind(xlib, "XStringToKeysym", window, C.c_char_p)
        self.code = bind(xlib, "XKeysymToKeycode", C.c_ubyte, pointer, window)

    def client(self, title, minimum=(1278, 798), exclude=None):
        parent, root, count = C.c_ulong(), C.c_ulong(), C.c_uint()
        children = C.POINTER(C.c_ulong)()
        self.tree(self.display, self.root, C.byref(root), C.byref(parent),
                  C.byref(children), C.byref(count))
        try:
            for client in reversed(children[:count.value]):
                if client == exclude:
                    continue
                if title:
                    name = C.c_char_p()
                    self.name(self.display, client, C.byref(name))
                    if name.value is None:
                        continue
                    try:
                        if title not in name.value.decode(errors="replace"):
                            continue
                    finally:
                        self.free(name)
                attributes = WindowAttributes()
                self.attributes(self.display, client, C.byref(attributes))
                if (attributes.map_state == 2 and attributes.width >= minimum[0] and attributes.height >= minimum[1]):
                    return client
        finally:
            if children:
                self.free(children)
        return None

    def focus(self, client):
        self.raise_window(self.display, client)
        self.set_focus(self.display, client, 1, 0)
        self.sync(self.display, 0)

    def size_fixture_window(self, client, width, height):
        self.move_resize_window(self.display, client, 0, 0, width, height)
        self.sync(self.display, 0)

    def move(self, x, y):
        self.motion(self.display, -1, x, y, 0)
        self.sync(self.display, 0)

    def click(self, x, y, button=1):
        self.motion(self.display, -1, x, y, 0)
        self.mouse(self.display, button, 1, 0)
        self.mouse(self.display, button, 0, 0)
        self.sync(self.display, 0)
        time.sleep(.25)

    def expose(self, client):
        self.clear(self.display, client, 0, 0, 0, 0, 1)
        self.sync(self.display, 0)

    def drag(self, start, end):
        self.move(*start)
        self.mouse(self.display, 1, 1, 0)
        for step in range(1, 9):
            self.move(*(a + (b - a) * step // 8 for a, b in zip(start, end)))
            time.sleep(.04)
        self.mouse(self.display, 1, 0, 0)
        self.sync(self.display, 0)

    def key(self, *chords):
        for chord in chords:
            keys = [self.code(self.display, self.symbol(key.encode())) for key in chord.split("+")]
            assert all(keys), chord
            for key in keys:
                self.event(self.display, key, 1, 0)
            for key in reversed(keys):
                self.event(self.display, key, 0, 0)
            self.sync(self.display, 0)
            time.sleep(.035)

    def type(self, text):
        punctuation = {" ": "space", "/": "slash", "@": "Shift_L+2", "-": "minus",
                       "~": "Shift_L+grave"}
        for letter in text:
            self.key(f"Shift_L+{letter.lower()}" if letter.isupper()
                     else punctuation.get(letter, letter))
