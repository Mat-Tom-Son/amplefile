// Quartz counts events posted at the HID tap, including our own moves.
// While a gesture is in flight, distinguish those events by source instead.
// Only mouse events enter this listen-only tap. We keep no event data.
#import <CoreGraphics/CoreGraphics.h>
#import <unistd.h>
#import <time.h>

typedef struct {
    CFMachPortRef tap;
    CFRunLoopSourceRef source;
    uint64_t marker;
    uint64_t posted;
    uint64_t observed;
    bool interrupted;
} PointerWatch;

static CFStringRef const gestureMode = CFSTR("AmpleFilePointerGesture");

static CGEventRef inspect(CGEventTapProxy proxy, CGEventType type, CGEventRef event, void *ctx) {
    (void)proxy;
    PointerWatch *watch = ctx;
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput ||
        !event || CGEventGetIntegerValueField(event, kCGEventSourceUnixProcessID) != getpid()) {
        watch->interrupted = true;
        return event;
    }
    uint64_t tag = (uint64_t)CGEventGetIntegerValueField(event, kCGEventSourceUserData);
    uint64_t sequence = tag - watch->marker;
    if (sequence == 0 || sequence > watch->posted) {
        watch->interrupted = true;
    } else if (sequence > watch->observed) {
        watch->observed = sequence;
    }
    return event;
}

void af_pointer_end(PointerWatch *watch) {
    if (watch->tap) {
        CGEventTapEnable(watch->tap, false);
        CFMachPortInvalidate(watch->tap);
        CFRelease(watch->tap);
    }
    if (watch->source) {
        CFRunLoopRemoveSource(CFRunLoopGetCurrent(), watch->source, gestureMode);
        CFRelease(watch->source);
    }
    free(watch);
}

PointerWatch *af_pointer_begin(int64_t marker) {
    CGEventMask mask = CGEventMaskBit(kCGEventMouseMoved) | CGEventMaskBit(kCGEventScrollWheel) |
        CGEventMaskBit(kCGEventLeftMouseDragged) | CGEventMaskBit(kCGEventRightMouseDragged) |
        CGEventMaskBit(kCGEventOtherMouseDragged) | CGEventMaskBit(kCGEventLeftMouseDown) |
        CGEventMaskBit(kCGEventRightMouseDown) | CGEventMaskBit(kCGEventOtherMouseDown) |
        CGEventMaskBit(kCGEventLeftMouseUp) | CGEventMaskBit(kCGEventRightMouseUp) |
        CGEventMaskBit(kCGEventOtherMouseUp);
    PointerWatch *watch = calloc(1, sizeof(*watch));
    if (!watch) return NULL;
    watch->marker = marker;
    watch->tap = CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap,
                                  kCGEventTapOptionListenOnly, mask, inspect, watch);
    if (watch->tap)
        watch->source = CFMachPortCreateRunLoopSource(NULL, watch->tap, 0);
    if (!watch->source) {
        af_pointer_end(watch);
        return NULL;
    }
    CFRunLoopAddSource(CFRunLoopGetCurrent(), watch->source, gestureMode);
    CGEventTapEnable(watch->tap, true);
    return watch;
}

int64_t af_pointer_next_tag(PointerWatch *watch) {
    return (int64_t)(watch->marker + ++watch->posted);
}

bool af_pointer_clear(PointerWatch *watch, bool finish) {
    // CGEventPost is asynchronous. Wait for the last tagged event at the
    // session tap before sampling HID counts. Earlier moves may coalesce.
    // Pump only this source, never the default mode that can re-enter AppKit.
    if (finish) {
        const uint64_t deadline = clock_gettime_nsec_np(CLOCK_MONOTONIC) + 250000000;
        while (!watch->interrupted && watch->observed != watch->posted) {
            uint64_t now = clock_gettime_nsec_np(CLOCK_MONOTONIC);
            if (now >= deadline || !CGEventTapIsEnabled(watch->tap)) return false;
            if (CFRunLoopRunInMode(gestureMode, (deadline - now) / 1e9, true) !=
                kCFRunLoopRunHandledSource) return false;
        }
    }
    while (!watch->interrupted &&
           CFRunLoopRunInMode(gestureMode, 0, true) == kCFRunLoopRunHandledSource) {}
    return !watch->interrupted && CGEventTapIsEnabled(watch->tap);
}
