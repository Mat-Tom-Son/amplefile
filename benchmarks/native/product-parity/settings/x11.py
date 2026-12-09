import ctypes as C
import os
import subprocess
import sys
import time

P, I, U, W, S = C.c_void_p, C.c_int, C.c_uint, C.c_ulong, C.c_char_p
L = C.CDLL("libX11.so.6")
T = C.CDLL("libXtst.so.6")
def api(library, name, result, *args):
    f = getattr(library, name)
    f.restype, f.argtypes = result, args
    return f


class XError(C.Structure):
    _fields_ = [
        ("type", I), ("display", P), ("resource_id", W), ("serial", W),
        ("code", C.c_ubyte), ("request", C.c_ubyte), ("minor", C.c_ubyte),
    ]


ErrorHandler = C.CFUNCTYPE(I, P, C.POINTER(XError))


@ErrorHandler
def handle_x_error(_, event):
    # A window can disappear between observation and cleanup.
    if event.contents.code != 3:
        print(f"X11 error {event.contents.code} in request {event.contents.request}", file=sys.stderr)
    return 0


api(L, "XSetErrorHandler", P, ErrorHandler)(handle_x_error)
display = api(L, "XOpenDisplay", P, S)(None)
assert display and os.environ["DISPLAY"] != ":0"
root = api(L, "XDefaultRootWindow", W, P)(display)
query = api(L, "XQueryTree", I, P, W, C.POINTER(W), C.POINTER(W), C.POINTER(C.POINTER(W)), C.POINTER(U))
focus = api(L, "XSetInputFocus", I, P, W, I, W)
get_focus = api(L, "XGetInputFocus", I, P, C.POINTER(W), C.POINTER(I))
move_resize = api(L, "XMoveResizeWindow", I, P, W, I, I, U, U)
raise_ = api(L, "XRaiseWindow", I, P, W)
sync = api(L, "XSync", I, P, I)
free = api(L, "XFree", I, P)
sym = api(L, "XStringToKeysym", W, S)
code = api(L, "XKeysymToKeycode", C.c_ubyte, P, W)
key_event = api(T, "XTestFakeKeyEvent", I, P, U, I, W)
motion = api(T, "XTestFakeMotionEvent", I, P, I, I, I, W)
button = api(T, "XTestFakeButtonEvent", I, P, U, I, W)

class Attributes(C.Structure):
    _fields_ = [
        ("x", I), ("y", I), ("width", I), ("height", I), ("border", I), ("depth", I),
        ("visual", P), ("root", W), ("window_class", I), ("gravity", I), ("win_gravity", I),
        ("backing_store", I), ("planes", W), ("pixel", W), ("save_under", I), ("colormap", W),
        ("map_installed", I), ("map_state", I), ("all_masks", C.c_long), ("your_masks", C.c_long),
        ("do_not_propagate", C.c_long), ("override_redirect", I), ("screen", P)]
get_attributes = api(L, "XGetWindowAttributes", I, P, W, C.POINTER(Attributes))

def attributes(win):
    a = Attributes()
    return a if get_attributes(display, win, C.byref(a)) else None

def viewable(win):
    a = attributes(win)
    return a is not None and a.map_state == 2 and a.width > 200

def focused_window():
    window, revert = W(), I()
    get_focus(display, C.byref(window), C.byref(revert))
    return window.value

def title(win):
    return subprocess.run(["xprop", "-id", str(win), "WM_NAME"],
                          capture_output=True, text=True, check=False).stdout

def windows():
    rr, parent, children, count = W(), W(), C.POINTER(W)(), U()
    query(display, root, C.byref(rr), C.byref(parent), C.byref(children), C.byref(count))
    ids = [children[i] for i in range(count.value)]
    if children:
        free(children)
    return [(win, title(win)) for win in ids if viewable(win)]
def wait_window(name=None, pid=None):
    for _ in range(120):
        for win, prop in reversed(windows()):
            if name is not None and name not in prop:
                continue
            if pid is not None:
                owner = subprocess.check_output(["xprop", "-id", str(win), "_NET_WM_PID"],
                                                text=True)
                if owner.strip().rsplit(" = ", 1)[-1] != str(pid):
                    continue
            return win
        time.sleep(.15)
    raise RuntimeError(windows())
def front(win, resize=False):
    if resize:
        move_resize(display, win, 0, 0, 1280, 800)
    raise_(display, win)
    focus(display, win, 1, 0)
    sync(display, 0)
    time.sleep(.35)
def keys(*names, delay=.12):
    for name in names:
        items = [code(display, sym(s.encode())) for s in name.split("+")]
        assert all(items), name
        for item in items:
            key_event(display, item, 1, 0)
        for item in reversed(items):
            key_event(display, item, 0, 0)
        sync(display, 0)
        time.sleep(delay)
def click(x, y, which=1):
    motion(display, 0, x, y, 0)
    button(display, which, 1, 0)
    button(display, which, 0, 0)
    sync(display, 0)
    time.sleep(.2)
def unfocus():
    focus(display, root, 1, 0)
    sync(display, 0)


def move(x, y):
    motion(display, 0, x, y, 0)
    sync(display, 0)


def drag(x1, y1, x2, y2):
    move(x1, y1)
    button(display, 1, 1, 0)
    sync(display, 0)
    for step in range(1, 13):
        move(x1 + (x2 - x1) * step // 12, y1 + (y2 - y1) * step // 12)
        time.sleep(.02)
    button(display, 1, 0, 0)
    sync(display, 0)


def capture(_win, name):
    subprocess.run(["import", "-window", "root", sys.argv[1]+"/"+name+".png"], check=True)
