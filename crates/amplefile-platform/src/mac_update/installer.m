// Squirrel.Mac is distributed with the Mac app, never loaded from PATH.
// Its request and its ZIP are local files in the same private directory.
// All calls and state observations cross the bridge on the AppKit thread.
#import <AppKit/AppKit.h>
#import <stdint.h>

@protocol AFUpdateSignal
- (id)subscribeNext:(void (^)(id))next error:(void (^)(NSError *))error completed:(void (^)(void))completed;
- (id)subscribeError:(void (^)(NSError *))error;
@end
@protocol AFUpdateCommand
- (id<AFUpdateSignal>)execute:(id)input;
@end
@protocol AFUpdater
- (instancetype)initWithUpdateRequest:(NSURLRequest *)request;
- (id<AFUpdateCommand>)checkForUpdatesCommand;
- (id<AFUpdateSignal>)relaunchToInstallUpdate;
@end

typedef NS_ENUM(int32_t, AFInstallState) {
    AFPreparing = 0,
    AFReady = 1,
    AFFailed = 2,
    AFRelaunching = 3,
};

@interface AFMacUpdateSession : NSObject
@property(nonatomic, strong) id<AFUpdater> updater;
@property(nonatomic) AFInstallState state;
@end
@implementation AFMacUpdateSession
@end

static void AFLogUpdateError(NSError *error) {
    // Errors may hold the full response or a private path.
    NSLog(@"AmpleFile update failed (%@ %ld)", error.domain, (long)error.code);
}

void *af_update_prepare(const char *path) {
    if (!NSThread.isMainThread || !path) return NULL;
    @try {
        NSString *file = [NSFileManager.defaultManager stringWithFileSystemRepresentation:path length:strlen(path)];
        if (!file.isAbsolutePath) return NULL;
        NSURL *framework = [NSBundle.mainBundle.privateFrameworksURL URLByAppendingPathComponent:@"Squirrel.framework"];
        NSError *error = nil;
        NSBundle *bundle = [NSBundle bundleWithURL:framework];
        if (![bundle loadAndReturnError:&error]) {
            AFLogUpdateError(error);
            return NULL;
        }
        Class cls = [bundle classNamed:@"SQRLUpdater"];
        if (!cls || ![cls instancesRespondToSelector:@selector(initWithUpdateRequest:)]) return NULL;
        NSURL *url = [NSURL fileURLWithPath:file isDirectory:NO];
        id<AFUpdater> updater = [(id<AFUpdater>)[cls alloc] initWithUpdateRequest:[NSURLRequest requestWithURL:url]];
        if (!updater) return NULL;
        AFMacUpdateSession *session = [AFMacUpdateSession new];
        session.updater = updater;
        __weak AFMacUpdateSession *weakSession = session;
        id<AFUpdateSignal> signal = [updater.checkForUpdatesCommand execute:nil];
        if (!signal) return NULL;
        [signal subscribeNext:^(id item) {
            if (item) weakSession.state = AFReady;
        } error:^(NSError *error) {
            AFLogUpdateError(error);
            weakSession.state = AFFailed;
        } completed:^{
            if (weakSession.state == AFPreparing) weakSession.state = AFFailed;
        }];
        return (__bridge_retained void *)session;
    } @catch (NSException *exception) {
        NSLog(@"AmpleFile could not prepare the Mac update (%@)", exception.name);
        return NULL;
    }
}

int32_t af_update_state(void *handle) {
    if (!NSThread.isMainThread || !handle) return AFFailed;
    return ((__bridge AFMacUpdateSession *)handle).state;
}

bool af_update_relaunch(void *handle) {
    if (af_update_state(handle) != AFReady) return false;
    AFMacUpdateSession *session = (__bridge AFMacUpdateSession *)handle;
    session.state = AFRelaunching;
    @try {
        // The Engine has settled and the windows have been saved. Squirrel
        // requests termination only after recording its relaunch instruction.
        id<AFUpdateSignal> signal = [session.updater relaunchToInstallUpdate];
        if (!signal) return false;
        [signal subscribeError:^(NSError *error) {
            AFLogUpdateError(error);
            dispatch_async(dispatch_get_main_queue(), ^{
                NSAlert *alert = [NSAlert new];
                alert.messageText = @"AmpleFile Couldn’t Restart Automatically";
                alert.informativeText = @"Open AmpleFile again after it quits to check the installed version.";
                [alert runModal];
                [NSApp terminate:nil];
            });
        }];
        return true;
    } @catch (NSException *exception) {
        NSLog(@"AmpleFile could not restart (%@)", exception.name);
        return false;
    }
}

void af_update_release(void *handle) {
    if (handle) CFRelease(handle);
}
