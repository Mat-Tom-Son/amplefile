// Test event classification without installing a tap or posting events.
// Compile with the helper source directory on the include path.
#include "pointer.m"
#define CHECK(cond) if (!(cond)) {fprintf(stderr, "FAIL at %d\n", __LINE__); return 1;}
#include <stdio.h>

int main(void) {
    PointerWatch watch = { .marker = 322322 };
    int64_t first = af_pointer_next_tag(&watch);
    int64_t last = af_pointer_next_tag(&watch);
    CHECK(first != last);
    CGEventRef move = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved,
                                              CGPointMake(16, 16), kCGMouseButtonLeft);
    CHECK(move);
    CGEventSetIntegerValueField(move, kCGEventSourceUserData, first);
    CGEventSetIntegerValueField(move, kCGEventSourceUnixProcessID, getpid());
    CHECK(inspect(NULL, kCGEventMouseMoved, move, &watch) == move);
    CHECK(!watch.interrupted && watch.observed == 1 && watch.observed != watch.posted);
    puts("PASS first move does not acknowledge the entire gesture");
    CFRelease(move);
    move = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, CGPointMake(16,16), kCGMouseButtonLeft);
    CHECK(move);
    CGEventSetIntegerValueField(move, kCGEventSourceUserData, last);
    CGEventSetIntegerValueField(move, kCGEventSourceUnixProcessID, getpid());
    inspect(NULL, kCGEventMouseMoved, move, &watch);
    CHECK(!watch.interrupted && watch.observed == watch.posted);
    puts("PASS final owned event acknowledges the gesture");
    // The session may coalesce early moves. A late older event cannot
    // retract the acknowledgement of the last one.
    watch.observed = 0;
    inspect(NULL, kCGEventMouseMoved, move, &watch);
    CHECK(!watch.interrupted && watch.observed == watch.posted);
    CFRelease(move);
    move = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, CGPointMake(16,16), kCGMouseButtonLeft);
    CHECK(move);
    CGEventSetIntegerValueField(move, kCGEventSourceUserData, first);
    CGEventSetIntegerValueField(move, kCGEventSourceUnixProcessID, getpid());
    inspect(NULL, kCGEventMouseMoved, move, &watch);
    CHECK(!watch.interrupted && watch.observed == watch.posted);
    puts("PASS coalesced or reordered early moves do not lose the final acknowledgement");
    CFRelease(move);
    move = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, CGPointMake(16,16), kCGMouseButtonLeft);
    CHECK(move);
    inspect(NULL, kCGEventMouseMoved, move, &watch);
    CHECK(watch.interrupted);
    puts("PASS untagged movement stops input");
    watch.interrupted = false;
    CFRelease(move);
    move = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, CGPointMake(16,16), kCGMouseButtonLeft);
    CHECK(move);
    CGEventSetIntegerValueField(move, kCGEventSourceUserData, last + 1);
    CGEventSetIntegerValueField(move, kCGEventSourceUnixProcessID, getpid());
    inspect(NULL, kCGEventMouseMoved, move, &watch);
    CHECK(watch.interrupted);
    puts("PASS unissued event from the same process stops input");
    watch.interrupted = false;
    CFRelease(move);
    move = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, CGPointMake(16,16), kCGMouseButtonLeft);
    CHECK(move);
    CGEventSetIntegerValueField(move, kCGEventSourceUserData, last);
    CGEventSetIntegerValueField(move, kCGEventSourceUnixProcessID, getpid()+1);
    inspect(NULL, kCGEventMouseMoved, move, &watch);
    CHECK(watch.interrupted);
    puts("PASS foreign process with matching tag still stops input");
    watch.interrupted = false;
    inspect(NULL, kCGEventTapDisabledByTimeout, NULL, &watch);
    CHECK(watch.interrupted);
    watch.interrupted = false;
    inspect(NULL, kCGEventTapDisabledByUserInput, NULL, &watch);
    CHECK(watch.interrupted);
    puts("PASS both listener disable signals fail closed");
    CFRelease(move);
}
