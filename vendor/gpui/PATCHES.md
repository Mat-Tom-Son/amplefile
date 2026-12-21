# GPUI patch set

This tree retains the contents of the crates.io archive `gpui-0.2.2.crate`,
including its Apache 2.0 license. The archive SHA-256 is
`979b45cfa6ec723b6f42330915a1b3769b930d02b2d505f9697f8ca602bee707`.
Cargo records upstream commit `69e2130295c2649963eb639fc70b4f2ee8ea1624`
and marks its publication checkout as dirty.

New patch filenames use `<area>-<number>-<purpose>.patch`. Each parallel lane
owns its area prefix and starts after the highest number in the relevant
integration branches. The prefix keeps independently assigned numbers from
colliding. `scripts/check-gpui-vendor.py` records the application order, which
follows patch dependencies.

1. [Native file drag API](patches/01-file-drag-api.patch) lets applications
   pair their typed in-window drag with an OS offer of local paths.
   [Wayland](patches/01-wayland-file-drag.patch) and
   [X11](patches/01-x11-file-drag.patch) own their respective source
   protocol and drag icon for the initiating pointer gesture.
2. [External text drop API](patches/02-text-drop-api.patch) carries URI
   lists and plain text into the drop lifecycle.
   [Wayland](patches/02-wayland-text-drops.patch) and
   [X11](patches/02-x11-text-drops.patch) negotiate and read those formats.
3. [Window content scale](patches/03-content-scale.patch) combines zoom
   with display scale for layout and painting. Pointer coordinates and IME
   geometry convert at the platform boundary.
4. [Anchored popups](patches/04-anchored-popups.patch) open a Wayland
   xdg_popup relative to the window that received the gesture. Windows
   opened without an eligible gesture use the existing floating role.
5. [Wayland dialog hints](patches/05-wayland-dialogs.patch) expose compositor
   modality for toplevels. The patch uses the workspace’s already-locked
   `wayland-protocols` 0.32.13 to access xdg-dialog-v1.
6. [Prompt popup commit](patches/06-popup-initial-commit.patch) lets the
   compositor validate the input serial before allocating the renderer.
7. [XDND source lifecycle](patches/07-x11-drag-review.patch) limits
   outbound actions to Copy and Link, cancels an interrupted gesture,
   and sequences position requests against XdndStatus. It caches target
   resolution while the pointer stays in the same top-level window.
8. [Wayland drag and popup lifecycle](patches/08-wayland-drag-and-popup-review.patch)
   offers Copy, bounds writes and source lifetimes, and sends a local
   leave event. Popup grabs use an input press, signal early dismissal
   to the caller, and stop drawing when the role is destroyed.
9. [Drop and popup hooks](patches/09-external-drop-and-popup-hooks.patch)
   preserve mixed paths and links, distinguish plain text from URI lists,
   keep the typed drag on local leave, and let callers reopen a popup
   that the compositor rejected before its first configure.
10. [Fixed Wayland window geometry](patches/10-wayland-fixed-window-geometry.patch)
    keeps client-drawn shadow padding outside the requested size and sets
    equal minimum and maximum dimensions on fixed toplevels.
11. [Wayland clipboard formats](patches/11-wayland-clipboard-data-device.patch)
    use GPUI's existing seat data device for file selections, images and
    drops. The API bounds selection reads and writes and checks the clipboard
    identity before clearing it.
12. [Wayland external drag targeting](patches/12-wayland-external-drag-target.patch)
    reports when an external offer enters or leaves a window, including
    while its payload is being read, and exposes whether a window has
    an anchored popup role.

13. [Subtree paint transforms](patches/13-paint-transform.patch) scale and
    translate drawing around a chosen origin. Layout, input, and accessibility
    coordinates stay stable. Cached paint replays inside the current transform.

14. [Inert paint capture](patches/14-paint-capture.patch) records scene
    commands for short-lived transitions. Replay has no input or focus hooks
    and is limited to the originating window, device scale, and atlas revision.

15. [Resolved style transitions](patches/15-style-transitions.patch) opt
    stateful controls into interpolated foreground, background, border,
    opacity, and paint-only press scale after hover and press resolution.

16. [Blade backdrop blur](patches/16-backdrop-blur.patch) filters the
    previously painted scene in two Gaussian passes. The normal render
    target remains direct when a frame has no backdrop filter.

17. [Last-frame paint capture and clipping](patches/17-lazy-paint-capture.patch)
    remembers a subtree's range in the scene, including when cached paint is
    reused. An exit copies those commands once. Transforms preserve ancestor
    clips in their own coordinates, and replay also respects its destination clip.

18. [Local backdrop blur](patches/18-local-backdrop-blur.patch) filters the
    clipped rectangle and the intermediate rows needed by the Gaussian kernel.
    The first frame without a backdrop filter retires its temporary textures.

19. [Control transition cost and lifetime](patches/19-style-transition-cost.patch)
    keeps settings inline, schedules one frame per view, and reads inherited
    text color directly. A paint that opts out discards its transition state.

20. [Active feedback release](patches/20-active-release.patch) clears the
    pressed style in the mouse-up capture phase, including when both events
    arrive between paints.

21. [Control shadow and brightness](patches/21-dialog-control-paint.patch)
    interpolates resolved shadow geometry and color along with brightness of
    vector paint and glyphs. A brightness scope uses the same paint command
    lifetime as transforms and is retained by cached replay and inert copies.

22. [Sharp control shadows](patches/22-sharp-control-shadows.patch) paint
    zero-blur spreads as clipped quads. Focus rings never enter the Gaussian
    shader with a zero-width kernel.

23. [Retained glyph highlights](patches/23-retained-glyph-ramp.patch) keep
    monochrome glyph positions and the static scene across Blade frames.
    The shader samples the highlight on the glyphs while it crosses them.
    Covered runs stay in the static scene, and exit snapshots retain their
    base ink.

24. [Glyph highlight damage](patches/24-glyph-patch-transfer.patch) draws each
    retained run in a small scratch texture. Blade transfers the cached scene
    to the Linux swapchain and copies the changed rectangles onto it, keeping
    full-window rasterization out of the animation frames.

25. [Software X11 glyph upload](patches/25-x11-glyph-damage.patch) transfers
    a single small retained run directly to a compatible X11 window. It
    bypasses the software swapchain's full-window upload on animation-only
    samples. Normal frames and other renderer configurations use the swapchain.

26. [Retained glyph shader pipeline](patches/26-glyph-ramp-pipeline.patch)
    confines the ramp uniforms and color sampling to the animated glyph
    rectangles. Ordinary text uses the original monochrome sprite pipeline.

27. [Inset outlines](patches/window-27-inset-outline.patch) paint solid strokes
    inside the element and interpolate their thickness and color with resolved
    style transitions. Their paint leaves layout and hitboxes fixed.

28. [Explicit Taffy grid literal types](patches/vendor-hygiene-28-taffy-f32.patch)
    keep repeated grid tracks at `minmax(0, 1fr)` without relying on Rust's
    deprecated `f32` fallback for generic numeric arguments.

29. [Known uniform item size](patches/filelist-28-uniform-item-size.patch)
    lets callers provide item dimensions directly. Icons already owns the row
    dimensions and skips constructing an extra row in layout and prepaint.

30. [Clipped quad raster bounds](patches/filelist-29-clipped-quad-raster.patch)
    bounds Blade rasterization by the clip rectangle and a one-pixel margin.
    The fragment shader still evaluates the original geometry and clip, so
    masked border strips skip rasterizing the rest of the element.

31. [X11 floating popover placement](patches/chat-31-x11-popover-placement.patch)
    advertises the requested position of immovable floating windows to the
    window manager through ICCCM normal hints.

32. [Wrapped text with trailing spaces](patches/chat-32-trailing-space-wrap.patch)
    keeps a word on the current line when it fits before the following space.

33. [Typographic word wrapping](patches/chat-33-typographic-word-wrap.patch)
    keeps typographic apostrophes, quotes, ellipses, and closing punctuation
    attached to their words instead of starting a wrapped line with them.

34. [Mac key window notifications](patches/mac-34-key-window-reentry.patch)
    releases the window lock before AppKit can call the delegate again
    while a window resigns focus.

35. [Mac file dragging](patches/mac-35-file-drag.patch) offers local file
    URLs as copies through AppKit, keeps the application's typed drag inside
    GPUI and releases it at the end of the native session. Mac destinations
    also accept file URLs from modern pasteboards.

36. [Tooltip dismissal](patches/36-tooltip-scroll.patch) cancels a pending
    tooltip on scroll or press. When layout moves a control away from the
    pointer, its old hint also goes away. A visible interactive tooltip
    keeps its own hover handling.

37. [Mac popover dismissal](patches/mac-37-popup-animation.patch) keeps
    transient popovers from inheriting the AppKit utility window animation.
    The AmpleFile Agent can close and reopen without overlapping panels.

38. [Mac idle display link](patches/mac-38-idle-display-link.patch) uses the
    view’s display link on macOS 14 and later. Windows pause between updates,
    resume on input or invalidation and finish queued frames and glyph ramps.
    A view keeps one link across display changes and invalidates it on close.

39. [Mac application menus](patches/mac-39-application-menus.patch) passes
    the Services submenu to AppKit and ignores unrecognized menu tags before
    borrowing a callback. A missing action cannot take the menu lock twice.

40. [Mac Quit requests](patches/mac-40-quit-request.patch) lets the app
    finish saving and stop the Engine when macOS asks it to quit. The app
    replies to a pending system request once shutdown finishes.

41. [Mac text ranges](patches/mac-41-text-ranges.patch) registers the text
    input client with the Objective-C encoding of Foundation’s `NSRange`.
    Callers that verify argument and result types can compose and select
    text through the same AppKit methods as the system input source.

42. [Complete Mac file drops](patches/mac-42-complete-file-drops.patch)
    reads modern file URLs and legacy filenames through the same typed
    AppKit interface for drag and paste. It rejects partial offers and
    preserves the exact spelling of each name.

43. [Mac drop feedback](patches/mac-43-drop-feedback.patch) respects the
    source’s allowed operations and pasteboard generation, reports a
    matching destination on hover, and confirms a drop to the source
    only when a drop handler ran.

44. [Dock reopen](patches/mac-44-dock-reopen.patch) returns AppKit’s
    required Boolean. The app answers a reopen when no windows remain.
    AppKit can activate an existing or minimized window.

45. [Mac file drop operations](patches/mac-45-file-drop-operations.patch)
    lets typed destinations choose a move when the drag source allows it.
    The cursor and the drop use the same choice. Holding Option requests a
    copy, and drags to other apps continue to offer only copies.

Run `python3 scripts/check-gpui-vendor.py` from the repository root. It
checks the cached archive checksum, reapplies the recorded patches, and
verifies every file. It also accepts a path to the original archive.

The native Mac check uses `--from-tree`. It reverses the patches in a
temporary directory, compares every upstream path and file against the
pinned tree digest, then reapplies the patches and verifies the result.
The archive check verifies the same tree digest against the original crate.
