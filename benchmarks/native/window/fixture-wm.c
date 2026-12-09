/* Minimal EWMH window manager for disposable Xvfb journey displays. */
#include <X11/Xatom.h>
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <stdio.h>

static Display *display;
static Window root, previous;
static Atom active, state, net_state, focused, clients, stacking;

static void publish_clients(void) {
    Window root_return, parent, *children;
    unsigned count;
    if (!XQueryTree(display, root, &root_return, &parent, &children, &count))
        return;
    unsigned used = 0;
    for (unsigned i = 0; i < count; ++i) {
        XWindowAttributes attrs;
        if (XGetWindowAttributes(display, children[i], &attrs) &&
            attrs.map_state == IsViewable && !attrs.override_redirect)
            children[used++] = children[i];
    }
    XChangeProperty(display, root, clients, XA_WINDOW, 32, PropModeReplace,
                    (unsigned char *)children, used);
    XChangeProperty(display, root, stacking, XA_WINDOW, 32, PropModeReplace,
                    (unsigned char *)children, used);
    XFree(children);
}

static void set_focused(Window window, Bool on) {
    Atom type;
    int format;
    unsigned long count, remaining;
    unsigned char *data;
    if (!window || XGetWindowProperty(display, window, net_state, 0, 32, False,
                                      XA_ATOM, &type, &format, &count, &remaining,
                                      &data) != Success)
        return;
    Atom flags[33];
    unsigned long used = 0;
    if (format == 32) {
        const Atom *current = (const Atom *)data;
        for (unsigned long i = 0; i < count; ++i)
            if (current[i] != focused)
                flags[used++] = current[i];
    }
    XFree(data);
    if (on)
        flags[used++] = focused;
    XChangeProperty(display, window, net_state, XA_ATOM, 32, PropModeReplace,
                    (unsigned char *)flags, used);
}

static void focus(Window window) {
    if (previous != window) {
        set_focused(previous, False);
        set_focused(window, True);
        previous = window;
    }
    XRaiseWindow(display, window);
    XSetInputFocus(display, window, RevertToPointerRoot, CurrentTime);
    XChangeProperty(display, root, active, XA_WINDOW, 32, PropModeReplace,
                    (unsigned char *)&window, 1);
    // Give clients that wait for an expose event an initial draw.
    XClearArea(display, window, 0, 0, 0, 0, True);
}

static int handle_error(Display *connection, XErrorEvent *event) {
    // A client can close while its X requests are still in the queue.
    if (event->error_code != BadWindow && event->error_code != BadMatch) {
        char message[256];
        XGetErrorText(connection, event->error_code, message, sizeof message);
        fprintf(stderr, "Fixture window manager: %s\n", message);
    }
    return 0;
}

int main(void) {
    display = XOpenDisplay(NULL);
    if (!display) {
        fputs("Fixture window manager could not open DISPLAY\n", stderr);
        return 1;
    }
    root = DefaultRootWindow(display);
    // The default X error handler exits if another manager already owns it.
    XSelectInput(display, root, SubstructureRedirectMask | SubstructureNotifyMask);
    XSync(display, False);
    XSetErrorHandler(handle_error);
    Window support = XCreateSimpleWindow(display, root, -1, -1, 1, 1, 0, 0, 0);
    Atom check = XInternAtom(display, "_NET_SUPPORTING_WM_CHECK", False);
    active = XInternAtom(display, "_NET_ACTIVE_WINDOW", False);
    state = XInternAtom(display, "WM_STATE", False);
    net_state = XInternAtom(display, "_NET_WM_STATE", False);
    focused = XInternAtom(display, "_NET_WM_STATE_FOCUSED", False);
    clients = XInternAtom(display, "_NET_CLIENT_LIST", False);
    stacking = XInternAtom(display, "_NET_CLIENT_LIST_STACKING", False);
    Atom supported = XInternAtom(display, "_NET_SUPPORTED", False);
    Atom supported_atoms[] = {check, active, net_state, focused, clients, stacking};
    XChangeProperty(display, root, supported, XA_ATOM, 32, PropModeReplace,
                    (unsigned char *)supported_atoms,
                    sizeof supported_atoms / sizeof supported_atoms[0]);
    XChangeProperty(display, support, check, XA_WINDOW, 32, PropModeReplace,
                    (unsigned char *)&support, 1);
    const unsigned char name[] = "AmpleFile Fixture WM";
    XChangeProperty(display, support, XInternAtom(display, "_NET_WM_NAME", False),
                    XInternAtom(display, "UTF8_STRING", False), 8, PropModeReplace,
                    name, sizeof name - 1);
    publish_clients();
    XChangeProperty(display, root, check, XA_WINDOW, 32, PropModeReplace,
                    (unsigned char *)&support, 1);

    for (;;) {
        XEvent event;
        XNextEvent(display, &event);
        switch (event.type) {
        case MapRequest: {
            Window window = event.xmaprequest.window;
            unsigned long values[] = {NormalState, None};
            XChangeProperty(display, window, state, state, 32, PropModeReplace,
                            (unsigned char *)values, 2);
            XMapWindow(display, window);
            focus(window);
            break;
        }
        case ConfigureRequest: {
            XConfigureRequestEvent request = event.xconfigurerequest;
            XWindowChanges values = {
                .x = request.x, .y = request.y, .width = request.width,
                .height = request.height, .border_width = request.border_width,
                .sibling = request.above, .stack_mode = request.detail,
            };
            XConfigureWindow(display, request.window, request.value_mask, &values);
            break;
        }
        case ClientMessage:
            if (event.xclient.message_type == active)
                focus(event.xclient.window);
            break;
        case ConfigureNotify:
        case MapNotify:
        case UnmapNotify:
        case DestroyNotify:
            publish_clients();
            break;
        }
        XFlush(display);
    }
}
