// Narrow adapter for ScreenCaptureKit's completion blocks and Vision.
// No screen stream, temporary image file or display-wide fallback.
#import <AppKit/AppKit.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <Vision/Vision.h>
#import <ImageIO/ImageIO.h>

// A Launch Services agent never calls NSApplicationMain. Create its AppKit
// session on the main thread before asking ScreenCaptureKit for a window
// filter. The display lookup inside SCContentFilter can abort without it.
bool af_initialize_appkit(void) {
    @autoreleasepool {
        if (![NSThread isMainThread]) return false;
        NSApplication *app = [NSApplication sharedApplication];
        return app && (app.activationPolicy == NSApplicationActivationPolicyAccessory ||
                       [app setActivationPolicy:NSApplicationActivationPolicyAccessory]);
    }
}

static bool sameFrame(CGRect a, CGRect b) {
    return fabs(a.origin.x-b.origin.x) < 1 && fabs(a.origin.y-b.origin.y) < 1 &&
           fabs(a.size.width-b.size.width) < 1 && fabs(a.size.height-b.size.height) < 1;
}

// A window can be completely covered even though its own screenshot looks fine.
// AppKit hit testing ignores click-through overlays. Core Graphics uses the
// top-left of the main display while AppKit uses its bottom-left.
bool af_hit_window(pid_t pid, CGWindowID window, CGRect frame, CGPoint point) {
    @autoreleasepool {
        NSPoint cocoa = NSMakePoint(point.x, CGDisplayBounds(CGMainDisplayID()).size.height - point.y);
        if ([NSWindow windowNumberAtPoint:cocoa belowWindowWithWindowNumber:0] != window) return false;
        NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionIncludingWindow, window));
        for (NSDictionary *row in list) {
            CGRect rect;
            if ([row[(__bridge NSString *)kCGWindowAlpha] doubleValue] == 0 ||
                !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)row[(__bridge NSString *)kCGWindowBounds], &rect) ||
                !CGRectContainsPoint(rect, point)) continue;
            return [row[(__bridge NSString *)kCGWindowNumber] unsignedIntValue] == window &&
                   [row[(__bridge NSString *)kCGWindowOwnerPID] intValue] == pid && sameFrame(frame, rect);
        }
        return false;
    }
}

static SCShareableContent *contentFor(pid_t pid) {
    dispatch_semaphore_t ready = dispatch_semaphore_create(0);
    __block SCShareableContent *result = nil;
    void (^receive)(SCShareableContent *, NSError *) = ^(SCShareableContent *content, NSError *error) {
        result = error ? nil : content;
        dispatch_semaphore_signal(ready);
    };
    if (@available(macOS 14.4, *)) {
        if (pid == getpid()) {
            [SCShareableContent getCurrentProcessShareableContentWithCompletionHandler:receive];
        } else {
            [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:NO completionHandler:receive];
        }
    } else {
        [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:NO completionHandler:receive];
    }
    if (dispatch_semaphore_wait(ready, dispatch_time(DISPATCH_TIME_NOW, 5*NSEC_PER_SEC))) return nil;
    return result;
}

bool af_capture_ready(void) {
    @autoreleasepool {
        return CGPreflightScreenCaptureAccess() && contentFor(0) != nil;
    }
}

static NSArray *recognize(CGImageRef image) {
    VNRecognizeTextRequest *request = [[VNRecognizeTextRequest alloc] init];
    request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
    request.usesLanguageCorrection = NO;
    request.automaticallyDetectsLanguage = YES;
    VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:image options:@{}];
    if (![handler performRequests:@[request] error:nil]) return nil;
    NSMutableArray *lines = [NSMutableArray array];
    double w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    for (VNRecognizedTextObservation *item in request.results) {
        VNRecognizedText *candidate = [item topCandidates:1].firstObject;
        if (!candidate.string.length) continue;
        CGRect r = item.boundingBox;
        [lines addObject:@{@"text":candidate.string, @"confidence":@(candidate.confidence),
           @"rect":@{@"x":@(w*r.origin.x), @"y":@(h*(1-CGRectGetMaxY(r))),
                     @"w":@(w*r.size.width), @"h":@(h*r.size.height)}}];
    }
    return lines;
}

static CFDataRef packet(NSDictionary *result) {
    return CFBridgingRetain([NSJSONSerialization dataWithJSONObject:result options:0 error:nil]);
}

// List only popup menu surfaces owned by the requested foreground process.
// Never extend an ordinary window screenshot to a whole display or a sibling.
CFDataRef af_copy_menus(pid_t pid) {
    @autoreleasepool {
        NSArray *list = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
        if (!list) return nil;
        NSMutableArray *menus = [NSMutableArray array];
        for (NSDictionary *row in list) {
            if ([row[(id)kCGWindowOwnerPID] intValue] != pid ||
                [row[(id)kCGWindowLayer] integerValue] != CGWindowLevelForKey(kCGPopUpMenuWindowLevelKey) ||
                [row[(id)kCGWindowAlpha] doubleValue] <= 0) continue;
            CGRect r;
            if (!CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)row[(id)kCGWindowBounds], &r) ||
                CGRectIsEmpty(r)) continue;
            [menus addObject:@{@"window":row[(id)kCGWindowNumber], @"bounds":@{
                @"x":@(r.origin.x),@"y":@(r.origin.y),@"width":@(r.size.width),@"height":@(r.size.height)}}];
        }
        return packet(@{@"menus":menus});
    }
}

CFDataRef af_copy_window(pid_t pid, CGRect frame, CFStringRef title, bool ocr, CGWindowID pinned) {
    @autoreleasepool {
        SCShareableContent *source = contentFor(pid);
        if (!source) return packet(@{@"error":@"Screen Recording is unavailable. Check Computer Control permissions in Settings."});
        NSString *expected = (__bridge NSString *)title;
        SCWindow *chosen = nil;
        for (SCWindow *window in source.windows) {
            if (window.owningApplication.processID != pid || !sameFrame(window.frame, frame)) continue;
            if (pinned && window.windowID != pinned) continue;
            if (expected.length && window.title.length && ![window.title isEqualToString:expected]) continue;
            if (chosen) return packet(@{@"error":@"Two windows share these bounds. Separate the windows and observe again."});
            chosen = window;
        }
        if (!chosen || !chosen.isOnScreen)
            return packet(@{@"error":@"The selected window could not be matched. Show it and observe it again."});
        if (!NSApp || NSScreen.screens.count == 0 || CGRectIsEmpty(chosen.frame) ||
            !isfinite(chosen.frame.origin.x) || !isfinite(chosen.frame.origin.y) ||
            !isfinite(chosen.frame.size.width) || !isfinite(chosen.frame.size.height))
            return packet(@{@"error":@"No active display for this window. Show it and observe again."});
        SCContentFilter *filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:chosen];
        SCStreamConfiguration *config = [[SCStreamConfiguration alloc] init];
        config.showsCursor = NO;
        config.ignoreShadowsSingleWindow = YES;
        config.ignoreGlobalClipSingleWindow = YES;
        if (@available(macOS 14.2, *)) config.includeChildWindows = NO;
        double scale = MAX(1,filter.pointPixelScale);
        config.width = (size_t)llround(frame.size.width*scale);
        config.height = (size_t)llround(frame.size.height*scale);
        dispatch_semaphore_t ready = dispatch_semaphore_create(0);
        __block id retained = nil;
        [SCScreenshotManager captureImageWithFilter:filter configuration:config completionHandler:^(CGImageRef image, NSError *error) {
            if (image && !error) retained = (__bridge id)image;
            dispatch_semaphore_signal(ready);
        }];
        if (dispatch_semaphore_wait(ready, dispatch_time(DISPATCH_TIME_NOW, 6*NSEC_PER_SEC)) || !retained)
            return packet(@{@"error":@"ScreenCaptureKit could not capture this window. Check Screen Recording and try a fresh observation."});
        CGImageRef image = (__bridge CGImageRef)retained;
        NSMutableData *png = [NSMutableData data];
        CGImageDestinationRef sink = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)png, CFSTR("public.png"), 1, NULL);
        if (!sink) return nil;
        CGImageDestinationAddImage(sink, image, NULL);
        bool ok = CGImageDestinationFinalize(sink);
        CFRelease(sink);
        if (!ok) return nil;
        NSMutableDictionary *result = [@{@"window":@(chosen.windowID), @"width":@(CGImageGetWidth(image)),
            @"height":@(CGImageGetHeight(image)), @"pngBase64":[png base64EncodedStringWithOptions:0]} mutableCopy];
        if (ocr) result[@"lines"] = recognize(image) ?: NSNull.null;
        return packet(result);
    }
}
