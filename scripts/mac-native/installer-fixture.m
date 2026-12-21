// Disposable application for installer qualification. No windows or production identifiers.
#import <AppKit/AppKit.h>
#include <sys/stat.h>
#include <unistd.h>
extern void *af_update_prepare(const char *);
extern int32_t af_update_state(void *);
extern bool af_update_relaunch(void *);
extern void af_update_release(void *);

static NSURL *artifact(NSString *name) {
    NSURL *directory = NSBundle.mainBundle.bundleURL.URLByDeletingLastPathComponent;
    return [directory URLByAppendingPathComponent:name];
}

static void record(NSString *name) {
    struct stat app = {0};
    if (stat(NSBundle.mainBundle.bundlePath.fileSystemRepresentation, &app)) exit(3);
    NSDictionary *proof = @{
        @"pid": @(getpid()),
        @"bundle": NSBundle.mainBundle.bundleIdentifier,
        @"version": [NSBundle.mainBundle objectForInfoDictionaryKey:@"CFBundleVersion"],
        @"inode": @(app.st_ino)
    };
    NSData *data = [NSJSONSerialization dataWithJSONObject:proof options:0 error:NULL];
    if (![data writeToURL:artifact(name) atomically:YES]) exit(4);
}

static void poll(void *session, int remaining) {
    int state = af_update_state(session);
    if (!remaining) {
        record(@"timeout");
        [NSApp terminate:nil];
    } else if (state == 0) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_MSEC * 100), dispatch_get_main_queue(), ^{
            poll(session, remaining - 1);
        });
    } else if (state == 1) {
        record(@"ready");
        if (![NSFileManager.defaultManager fileExistsAtPath:artifact(@"confirm").path] ||
            !af_update_relaunch(session)) {
            record(@"unexpected");
            [NSApp terminate:nil];
        }
    } else {
        af_update_release(session);
        record(@"rejected");
        [NSApp terminate:nil];
    }
}

int main(void) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyProhibited];
        dispatch_async(dispatch_get_main_queue(), ^{
            if ([NSFileManager.defaultManager fileExistsAtPath:artifact(@"started").path]) {
                record(@"relaunched");
                [NSApp terminate:nil];
                return;
            }
            record(@"started");
            void *session = af_update_prepare(artifact(@"request.json").fileSystemRepresentation);
            if (!session) {
                record(@"invalid");
                [NSApp terminate:nil];
                return;
            }
            poll(session, 450);
        });
        [app run];
    }
    return 0;
}
