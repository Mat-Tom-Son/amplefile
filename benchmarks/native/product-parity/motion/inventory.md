# Linux 0.4.1 motion inventory

Reference is the immutable `linux-0.4.1` tag under `web-local/src/`. Rust starting point is `1be0b782`, the GPUI merge. This contract covers root stylesheets as well as nested stylesheets. The nested stylesheets have 142 records, including 21 keyframe sets. The root stylesheets add 68 records, including 13 keyframe sets. Each declaration and named keyframe set has a source line. Rust statuses below describe the lane build. Transition lists retain their individual timings. A declaration can be shadowed by a more specific rule, and keyframes inherit timing from their caller.

## Reading the inventory

- **Smooth** is `cubic-bezier(.2,0,0,1)`. **Pop** is `cubic-bezier(.34,1.4,.64,1)`. CSS `ease` is `(.25,.1,.25,1)`, `ease-out` is `(0,0,.58,1)`, and `ease-in-out` is `(.42,0,.58,1)`.
- Base is 180 ms and slow is 260 ms. The fast token is unset in this tag and the relevant declarations fall back to 120 ms. Omitted delays are zero. Omitted curves are CSS ease. From-only keyframes settle at the computed style.
- **Reduced** means the app or system preference shortens duration to 0.01 ms and loops play once. The system also shortens delays globally to 0.01 ms. Explicit reduced overrides below apply at their own specificity. Both preferences cancel in-flight scripted effects and discard their outgoing copies.
- Counts include CSS effects and scripted motion as separate entries. Definitions, preference and override rules, implementation plumbing, and frame callbacks that perform no interpolation are indexed separately. Browser-only effects are not applicable.

## CSS effects

### `brand.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 57 | `.amplefile-lockup[data-animated="true"] .amplefile-lockup-art` | Animated lockup mounts during an entry or setup surface. | `animation: amplefile-lockup-in 460ms cubic-bezier(0.2, 0.75, 0.2, 1) both` | Reduced. | Partial. The first file window uses predecoded artwork with the 460 ms scale, rise, and fade. Its clock starts on the first window frame. The follow-up startup probes did not obtain lockup frames. [Follow-up frames](window-followup.json) |

### `components/chat/child-work.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 22 | `.work-step.child-work-row` | Pointer or keyboard highlights a Child Chat work row. | `transition: background-color 110ms ease-out` | Reduced. | Partial. [Child Chat frames](chat-control-frames.json) verify the 110 ms ease-out tint on pointer entry and leave and its settled reduced endpoints. Keyboard highlight is implemented and its normal trace still needs repeatable intermediate frames. |
| 77 | `.child-breadcrumb` | Hover or focus enters or leaves the breadcrumb. | `transition: background-color 110ms ease-out, color 110ms ease-out` | Reduced. | Partial. [Child Chat frames](chat-control-frames.json) verify the 110 ms ease-out combined hover paint and reduced endpoints. Independent inherited ink and keyboard focus captures remain open. |
| 102 | `.child-disclosure svg` | Child Chat disclosure expands or collapses. | `transition: transform var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Partial. Child Chat disclosures rotate over 180 ms on Smooth in the title menu and Agent Chats. The title menu uses a combined row and disclosure trigger. [Child Chat frames](chat-control-frames.json) record the Worker angle, with incomplete intermediate sampling and Agent coverage. |
| 123 | `.fm-menu-children` | The Child Chat menu branch expands. | `animation: child-fold-open var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Matched. [Worker branch frames](chat-control-frames.json) verify 180 ms Smooth block growth and opacity from zero. Both Reduce Motion sources render the open branch immediately. |

### `components/chat/messages.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 7 | `.chat-harness-mark` | A new harness remounts the mark. The starting style is 60% scale and zero opacity. | `transition: opacity var(--amplefile-motion-base, 180ms) ease-out, scale var(--amplefile-motion-base, 180ms) ease-out` | Reduced. | Matched. The harness mark now enters on remount with the same scale, opacity, and curve. |

### `components/chat/work-steps.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 64 | `.work-steps-chevron` | Work steps expand or collapse. | `transition: transform 0.2s var(--amplefile-ease-smooth)` | Reduced. | Matched. The [Work Steps frames](chat-frames.json) assert the 90-degree change over 200 ms on Smooth in both directions. Either Reduce Motion source reaches the target immediately. |
| 74 | `.work-steps-rows` | Work steps expand or collapse. | `transition: grid-template-rows 0.32s var(--amplefile-ease-smooth), opacity 0.25s ease` | Reduced. | Matched. The grouped [Work Steps frames](chat-frames.json) assert the 320 ms Smooth height and 250 ms ease opacity. Closing keeps only inert paint. Both Reduce Motion sources settle immediately. |
| 99 | `.work-step` | A new work step mounts. | `animation: work-step-enter 0.18s var(--amplefile-ease-smooth) both` | Reduced. | Matched. A mounted Work Step paints 2 px below its layout position at zero opacity and settles over 180 ms on Smooth. |
| 299 | `.work-steps .work-step-shimmer` | A work step is running. | `animation: work-step-shimmer 1.7s linear infinite` | Reduced. | Matched. [Work Steps frames](chat-control-frames.json) verify the linear glint and 1.7 s period in light and dark, and still ink under both Reduce Motion sources. Retained glyph paint changes a small rectangle and sleeps between visible passes. |

### `components/file-manager/file-manager-browser.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 28 | `.fm-main[data-browser="split"] .fm-files > .fm-pathbar` | Browser enters or leaves split takeover state. | `transition: transform var(--amplefile-motion-base) var(--amplefile-ease-smooth), opacity var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Not applicable. Browser pane deferred. |
| 48 | `.fm-browser` | Browser pane changes height outside a drag. | `transition: height 220ms var(--amplefile-ease-smooth)` | Reduced. | Not applicable. Browser pane deferred. |
| 120 | `.fm-browser-resize::after` | Browser resize target gains hover or active state. | `transition: opacity 120ms ease, background-color 120ms ease, width 160ms var(--amplefile-ease-smooth)` | Reduced. | Not applicable. Browser pane deferred. |
| 157 | `.fm-browser-spinner` | Browser work is pending. | `animation: fm-browser-spin 720ms linear infinite` | Reduced. | Not applicable. Browser pane deferred. |
| 167 | `.fm-dot.is-ask` | Browser Worker asks a question. | `animation: fm-pop-in 240ms var(--amplefile-ease-pop)` | Reduced. | Not applicable. Browser pane deferred. |
| 190 | `.fm-browser-page` | Browser page mounts. | `animation: fm-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Not applicable. Browser pane deferred. |
| 242 | `.fm-browser-address.is-loading::after` | Address bar is loading. | `animation: fm-browser-loading 1.1s ease-in-out infinite` | Reduced. | Not applicable. Browser pane deferred. |
| 328 | `.fm-browser-site-menu, .fm-browser-suggestions` | Browser site menu or suggestions mount. | `animation: amplefile-menu-in 150ms var(--amplefile-ease-smooth)` | Reduced. | Not applicable. Browser pane deferred. |
| 442 | `.fm-browser-worker` | Browser Worker pane mounts. | `animation: fm-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Not applicable. Browser pane deferred. |
| 474 | `.fm-browser-strip` | Browser tab strip mounts. | `animation: fm-rise-in var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Not applicable. Browser pane deferred. |

### `components/file-manager/file-manager-customize.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 759 | `:root[data-theme] .app-shell.layout-file-manager .connected-folder-appearance-modal .smart-search-switch input[type="checkbox"]` | Smart Search switch changes state. | `transition: background 0.2s` | Reduced. | Matched. The Smart Search switch track uses a 200 ms ease transition. |
| 772 | `:root[data-theme] .app-shell.layout-file-manager .connected-folder-appearance-modal .smart-search-switch input[type="checkbox"]::before` | Smart Search switch changes state. | `transition: transform 0.2s` | Reduced. | Matched. The switch thumb travels 14 px over 200 ms on CSS ease. |

### `components/file-manager/file-manager-dialogs.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 517 | `:root[data-theme] .app-shell.layout-file-manager .settings-modal.settings-window .settings-tab-panel.settings-tab-panel.settings-tab-panel input[type="checkbox"]` | Settings switch changes state. | `transition: background 0.2s` | Reduced. | Matched. The Settings switch track uses a 200 ms ease transition. |
| 530 | `:root[data-theme] .app-shell.layout-file-manager .settings-modal.settings-window .settings-tab-panel.settings-tab-panel.settings-tab-panel input[type="checkbox"]::before` | Settings switch changes state. | `transition: transform 0.2s` | Reduced. | Matched. The switch thumb travels 14 px over 200 ms on CSS ease. |
| 690 | `.ui-disclosure .ui-disclosure-toggle` | Disclosure toggle gains or loses hover. | `transition: background-color var(--amplefile-motion-fast, 120ms) ease-out` | Reduced. | Partial. The native Disclosure resolves its hover fill over 120 ms ease-out. About, Limits, provider lists and recent Automation runs use it. Per-surface frame qualification remains open. |
| 701 | `.ui-disclosure-chevron` | Disclosure expands/collapses or caret opacity changes. | `transition: transform var(--amplefile-motion-base, 200ms) var(--amplefile-ease-smooth, ease), opacity var(--amplefile-motion-fast, 120ms)` | Reduced. | Partial. The shared caret rotates over 180 ms Smooth and its hover opacity eases over 120 ms. Both Reduce Motion captures settled at the expected angle. The sampled angle fit 180 ms Smooth with 0.0035 RMS error and rejected a linear track. Hover opacity still needs a qualified frame curve. [Caret frames](dialog-specialty-frames.json). |
| 710 | `.ui-disclosure-body` | Disclosure expands or collapses. | `transition: grid-template-rows var(--amplefile-motion-base, 200ms) var(--amplefile-ease-smooth, ease), opacity var(--amplefile-motion-base, 200ms) ease-out` | Reduced. | Partial. The body clips measured layout height on the 180 ms Smooth track and paints opacity on the 180 ms ease-out track. Collapse removes live controls and replays their paint. [Disclosure captures](dialogs.md). |
| 1419 | `:root[data-theme] .app-shell.layout-file-manager .settings-window .settings-tab` | Settings page tab is selected or highlighted. | `transition: background-color 140ms ease-out, color 140ms ease-out` | Reduced. | Partial. Settings tabs use 140 ms ease-out for the effective fill and ink styles. The icon keeps the tagged link color. The hover fill fit the 140 ms curve with 0.0070 RMS error. Ink still needs a focused frame sample. [Computed styles and captures](dialogs.md). |

### `components/file-manager/file-manager-index.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 237 | `.fm-index-ring` | Smart Search index is working. | `animation: fm-index-turn 0.9s linear infinite` | Stop, solid ring. | Matched. Smart Search ring uses a 900 ms linear turn and the solid still fallback. |

### `components/file-manager/file-manager-operations.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 31 | `.fm-op` | File operation card mounts. | `animation: fm-op-in var(--amplefile-motion-base, 180ms) var(--amplefile-ease-smooth, ease) both` | Reduced. | Matched. A shown file operation enters from 6 px below and fades over 180 ms on Smooth. |
| 85 | `.fm-op-bar > span` | Determinate bytes/count advances or the meter changes mode. | `transition: width 120ms linear` | Reduced. | Matched. A real archive's progress widths fit 120 ms linear and reject Smooth. Both Reduce Motion settings jump to the reported width. The desktop suite checks interrupted retargeting and reversal shortening. [Follow-up frames](window-followup.json) |
| 91 | `.fm-op-bar.is-indeterminate > span` | Running operation has an unknown total. | `animation: fm-op-sweep 1.2s ease-in-out infinite` | None. Still full-width segment at 0.35 opacity and left 0. | Matched. The native 30% segment sweeps across the track over 1200 ms and becomes a faint static bar under Reduce Motion. |

### `components/file-manager/file-manager-places.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 93 | `.fm-trash-spinner` | Recently Deleted is loading or performing work. | `animation: fm-trash-spin 0.8s linear infinite` | Reduced. | Matched. The Trash loading indicator rotates linearly in 800 ms and stays still under Reduce Motion. |

### `components/file-manager/file-manager-tabs.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 81 | `.fm-tab` | File tab mounts. | `animation: fm-tab-in var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Matched. Folder tabs animate basis, width, both limits, and opacity on 180 ms Smooth. The Add Tab control travels with the growing slot and snaps to its final coordinate under either Reduce Motion setting. [File-window frames](window-frames.json) |
| 159 | `.fm-tab-close` | Tab close affordance becomes visible or highlighted. | `transition: opacity 110ms ease-out, background-color 110ms ease-out` | Reduced. | Partial. Close leaves the layout and accessibility tree at or below 72 px and returns above the cutoff under all three motion settings. Visibility snaps as in the tagged cascade. The distinct hover fill snaps with both Reduce Motion settings. The ordinary 110 ms color capture fits a linear alternative too. [Follow-up frames](window-followup.json) |
| 200 | `.fm-round-tool` | Round tab-strip tool gains or loses hover, focus or press state. | `transition: background-color 110ms ease-out, color 110ms ease-out, scale 160ms var(--amplefile-ease-smooth)` | Reduced. | Partial. New Tab uses the tagged hover color and 94% held scale. The themed cascade snaps the scale. The fill snaps with both Reduce Motion settings. The ordinary 110 ms color capture fits a linear alternative too. [Follow-up frames](window-followup.json) |

### `components/file-manager/file-manager-tour.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 26 | `.fm-tour-outline` | Stationary tour outline mounts at its target. | `animation: amplefile-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Matched. The stationary 2 px and 5 px rings leave the control visible. Raster opacity fit the 180 ms ease-out fade with 0.0217 RMS error. Both Reduce Motion paths painted the endpoint directly. [Tour outline frames](dialog-tour-outline-frames.json). |
| 78 | `.fm-tour-content[data-exit-ghost]` | Tour step changes and the departing content is copied. | `animation: amplefile-fade-in var(--amplefile-motion-base) var(--amplefile-ease-smooth) reverse both` | Reduced. | Matched. The departing body replays inertly over the new Tour step. Presented opacity fit the reversed 180 ms Smooth curve after aligning the snapshot, and both Reduce Motion captures skipped the fade. [Tour frames](dialog-run-frames.json). |

### `components/file-manager/file-manager.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 223 | `.fm-chats-body` | Sidebar Chats expands or collapses. | `transition: grid-template-rows var(--amplefile-motion-base) var(--amplefile-ease-smooth), opacity var(--amplefile-motion-base) ease-out` | Reduced. | Partial. The 180 ms opening capture matches the combined Smooth reveal and Ease Out fade. Both Reduce Motion settings snap. Ordinary collapse needs a qualified trace. [Follow-up frames](window-followup.json) |
| 231 | `.fm-chat-list` | Visible Chat count changes. | `transition: height var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Partial. Changes to the visible Chat count retarget the list height on 180 ms Smooth. A frame trace with changing counts is pending. |
| 237 | `.fm-chat-row, .fm-chat-list::before` | Chat list reorder or selected index moves row/selection marker. | `transition: transform var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Partial. Parent Chat rows and the selection frame retarget from visible Y coordinates. Animated child-branch geometry still needs a separate comparison. |
| 241 | `.fm-chat-row` | A sidebar Chat row mounts. | `animation: fm-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Partial. Parent Chat rows fade on mount. The probe still needs an appearance sample through a Chat reorder or filter change. |
| 290 | `.fm-chat-words > span` | Sidebar Chat status text changes. | `animation: fm-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Matched. Archiving a Chat reveals the status words on 180 ms Ease Out. The pixel trace rejects a linear fit, and both Reduce Motion settings skip the intermediate opacity. [Follow-up frames](window-followup.json) |
| 305 | `.fm-chat-row .fm-chat-badge` | Sidebar Chat status badge mounts. | `animation: amplefile-menu-in var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Partial. Sidebar badge changes use a 180 ms Smooth scale and fade. Badge exit, shape, and paint qualification remain open. |
| 333 | `.fm-chats-count` | Sidebar Chat count appears. | `animation: fm-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Partial. The collapsed Chats attention count fades over 180 ms. A frame capture of the first count is pending. |
| 435 | `.fm-update-hide` | Hide action becomes visible on update-card hover/focus. | `transition: opacity var(--amplefile-motion-fast, 120ms) ease-out` | Reduced. | Partial. Hover and focus anywhere within the card reveal Hide over 120 ms Ease Out. Both interaction paths have painted samples. The ordinary captures still need enough intermediate frames to reject linear. [Follow-up frames](window-followup.json) |
| 619 | `.fm-tool.fm-tool-toggle svg` | The Browser toolbar toggle changes state or highlight. | `transition: rotate var(--amplefile-motion-base) var(--amplefile-ease-smooth), color 110ms ease-out` | None and rotation reset. | Not applicable. This class is exclusive to the deferred Browser toggle. |
| 688 | `:is(.fm-search, .fm-browser-address)` | Search/address field focus or open state changes. | `transition: background-color var(--amplefile-motion-base) ease-out, box-shadow var(--amplefile-motion-base) ease-out` | Reduced. | Partial. The file Search input animates its fill, inset edge, and outer focus ring over 180 ms. The Trash search field still uses the toolkit input. A Search focus frame trace is pending. |
| 1312 | `.fm-info-tile` | Info card hover or press changes. | `transition: background-color 110ms ease-out, scale 160ms var(--amplefile-ease-smooth, ease-out)` | Reduced. | Partial. Shared hover feedback interpolates. Info tile press coverage differs. |
| 1441 | `.fm-shell .fm-automations-h > button` | Automations header button gains or loses highlight. | `transition: background-color var(--amplefile-motion-fast, 120ms) ease-out` | Reduced. | Missing. No equivalent motion found in the native surface. |
| 1450 | `.fm-automations-h svg` | Automations expands or collapses and chevron highlight changes. | `transition: transform var(--amplefile-motion-base) var(--amplefile-ease-smooth), opacity var(--amplefile-motion-fast, 120ms)` | Reduced. | Missing. No equivalent motion found in the native surface. |
| 1458 | `.fm-automations-body` | Automations expands or collapses. | `transition: grid-template-rows var(--amplefile-motion-base) var(--amplefile-ease-smooth), opacity var(--amplefile-motion-base) ease-out` | Reduced. | Missing. No equivalent motion found in the native surface. |
| 1477 | `.fm-sw` | Automation switch changes state. | `transition: background 0.2s` | Reduced. | Missing. No equivalent motion found in the native surface. |
| 1489 | `.fm-sw-knob` | Automation switch changes state. | `transition: transform 0.2s` | Reduced. | Missing. No equivalent motion found in the native surface. |
| 1947 | `.fm-chats-disclosure svg, .fm-ph-t svg` | Sidebar Chats or Info section expands/collapses. | `transition: transform var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Partial. The Sidebar Chats chevron follows the 180 ms disclosure track. The Info and Chat menu cases still need comparison. |
| 2577 | `.fm-resize::after` | Resize handle becomes visible or hidden on hover/drag. | `transition: opacity 120ms ease` | Reduced. | Partial. The divider interpolates the 0.55 opacity indicator over 120 ms CSS Ease. The drag-start capture fits CSS Ease and both Reduce Motion settings snap. Pointer release and keyboard focus visibility still need qualification. [File-window frames](window-frames.json) |
| 3423 | `:root[data-theme] .app-shell .fm-chat .chat-panel.is-in-panel .message-footer` | Chat message footer becomes visible on hover/focus. | `transition: opacity 120ms ease` | Reduced. | Matched. Chat footer uses the 120 ms ease opacity transition on hover and inner focus. |
| 3504 | `.fm-sidebar-caret` | Sidebar caret gains/loses highlight. | `transition: color 120ms ease-out` | Reduced. | Partial. The caret glyph inherits the resolved color from its 120 ms Ease Out track. An effective-cascade color comparison is pending. |
| 3510 | `.fm-sidebar-caret svg` | Folder branch expands or collapses. | `transition: transform 220ms var(--amplefile-ease-smooth)` | Reduced. | Matched. Explicit, automatic and shared disclosure changes use a 220 ms Smooth caret rotation. The grouped probe measures the caret axis at intermediate times and checks both Reduce Motion settings. [File-window frames](window-frames.json) |
| 3546 | `.fm-sidebar-node.is-arriving` | Nested folder rows mount on branch expansion. | `animation: fm-sidebar-row-open var(--amplefile-motion-base) var(--amplefile-ease-smooth) both` | Default reduction. App preference can retain stagger delay before the 0.01 ms effect. | Matched. Newly visible sidebar folders grow and fade over 180 ms Smooth with a 28 ms stagger. Two-child frame captures verify staggered height, system snap, and the app preference’s retained delay. [File-window frames](window-frames.json) |
| 3551 | `.fm-sidebar-node.is-arriving > .fm-sidebar-item` | Inner rows mount on branch expansion. | `animation: fm-sidebar-row-drop 240ms var(--amplefile-ease-smooth) both` | Default reduction. App preference can retain stagger delay before the 0.01 ms effect. | Partial. Newly visible folder items move from −7 px on 240 ms Smooth with the same stagger and reduction. Current captures verify the slots and caret. A direct item translation trace is pending. [File-window frames](window-frames.json) |
| 3605 | `.fm-seg-thumb` | Info/History selection changes. | `transition: transform var(--amplefile-motion-slow) var(--amplefile-ease-smooth)` | Reduced. | Partial. Info and History have a moving segment. Reversal and mixed-size geometry need comparison. |
| 3611 | `.fm-seg.has-thumb .fm-seg-b` | Segmented panel button changes hover/selection. | `transition: background-color 120ms ease-out` | Reduced. | Missing. No equivalent motion found in the native surface. |
| 3624 | `.fm-pane[data-from="right"]` | A panel tab page enters from the right. | `animation: fm-from-right 240ms var(--amplefile-ease-smooth)` | Reduced. | Partial. Info/History slide covers one direction. Verify window coordinates. |
| 3628 | `.fm-pane[data-from="left"]` | A panel tab page enters from the left. | `animation: fm-from-left 240ms var(--amplefile-ease-smooth)` | Reduced. | Partial. Info/History slide covers one direction. Verify window coordinates. |
| 3632 | `.fm-pane[data-from="none"]` | A panel tab page enters without direction. | `animation: fm-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Partial. Native animation chooses a direction for some non-directional entries. |
| 3642 | `.fm-panel.is-chat > .fm-chat:not([hidden])` | Chat becomes visible in the panel. | `animation: fm-push-in var(--amplefile-motion-slow) var(--amplefile-ease-smooth)` | Reduced. | Partial. Chat content moves, with separate header treatment. |
| 3646 | `.fm-panel.is-chat > .fm-ph` | Chat header becomes visible. | `animation: fm-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Missing. No equivalent motion found in the native surface. |
| 3651 | `.fm-panel.is-arriving` | Right panel opens. | `animation: fm-from-right var(--amplefile-motion-slow) var(--amplefile-ease-smooth)` | Reduced. | Partial. Panel arrival moves its page. The reference moves the entire panel. |
| 3656 | `.fm-receipt` | A Worker receipt, setup offer or notice mounts. | `animation: fm-rise-in 240ms var(--amplefile-ease-smooth)` | Reduced. | Matched. Inspector receipt rises from 6 px and fades in over 240 ms. |
| 3660 | `.fm-suggests .fm-suggest` | Suggested prompt mounts. | `animation: fm-rise-in var(--amplefile-motion-base) var(--amplefile-ease-smooth) both` | Default reduction. App preference can retain stagger delay before the 0.01 ms effect. | Matched. Info suggestions rise from 6 px and fade in. |
| 3670 | `.fm-dot, .fm-changed-dot` | Activity or changed-file indicator mounts. | `animation: fm-pop-in 240ms var(--amplefile-ease-pop) both` | Reduced. | Partial. A changed-file dot now pops and fades in over 240 ms. The ordinary working marks use their own 220 ms entry. A changed-dot pixel trace is pending. |
| 3674 | `.fm-dot.is-run` | The Browser Worker activity indicator mounts and then continues pulsing. | `animation: fm-pop-in 240ms var(--amplefile-ease-pop), fm-pulse 1.2s ease-in-out 240ms infinite` | System suppresses pulse. App preference shortens to one 0.01 ms iteration. | Not applicable. This class combination is exclusive to the deferred Browser. The Chat activity pulse has its own entry. |
| 3679 | `.fm-goto` | Go to Folder sheet mounts. | `animation: fm-sheet-in var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Matched. Go to Folder rises into place from -10 px at 98% scale and fades over 180 ms. |
| 3683 | `.fm-scope` | Search scope strip mounts. | `animation: fm-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Partial. The native Search scope strip fades in over 180 ms Ease Out when it mounts. It appears when Search opens in the preview and when the query becomes nonempty in the tag. |
| 3692 | `.fm-row, .fm-tile, .fm-sidebar-item, .fm-crow` | File row, grid tile, sidebar item or card row changes highlight. | `transition: background-color 110ms ease-out, color 110ms ease-out, box-shadow 110ms ease-out` | Reduced. | Partial. Hover and press leave plain rows and tiles at rest. List selection and file drop outlines interpolate through resolved styles. A folder drop target uses the tagged 14% tint and takes precedence over the content outline. Grid captions, the folder tint curve, and child ink need additional frames. [File-window frames](window-frames.json) [Drop frames](window-followup.json) |
| 3700 | `.fm-tool, .fm-btn, .fm-capbtn, .fm-heading-add, :root[data-theme] .app-shell :is(.fm-chats-disclosure, .fm-chats-limit, .fm-chats .fm-heading-add, .fm-ph-t)` | Toolbar, caption, disclosure or text button changes highlight or active state. | `transition: background-color 110ms ease-out, color 110ms ease-out, box-shadow 110ms ease-out, opacity 110ms ease-out, scale 160ms var(--amplefile-ease-smooth)` | Reduced. | Partial. Toolbar, file-manager text, caption and heading buttons use the 95% held scale. Several specialty variants still bypass the shared profile, and shadow interpolation remains open. |
| 3714 | `.fm-field` | Field focus or hover changes. | `transition: border-color 140ms ease-out, box-shadow 160ms ease-out, background-color 140ms ease-out` | Reduced. | Missing. No equivalent motion found in the native surface. |
| 3718 | `.fm-content` | File content focus/drop state changes. | `transition: background-color 140ms ease-out, box-shadow 140ms ease-out` | Reduced. | Partial. The file content drop ring uses a 140 ms Ease Out inset stroke and yields to a hovered folder tile. Captures verify precedence. The ordinary ring easing needs a qualifying trace. [Follow-up frames](window-followup.json) |

### `motion.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 38 | `:where(.modal-backdrop, .publish-review-backdrop)` | Modal or publish review backdrop mounts. | `animation: amplefile-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Matched. Common dialogs fade their 2 px blur over 180 ms ease-out. Version History uses the Publish Review 3 px blur and the same shade track. The Settings and Version History captures qualified against the reference backdrop curve. [Dialog captures](dialogs.md). |
| 42 | `:where(.modal-backdrop, .publish-review-backdrop) > *` | Modal card mounts. The publish review card overrides it with review-pop. | `animation: amplefile-dialog-in var(--amplefile-motion-slow) var(--amplefile-ease-smooth)` | Reduced. | Matched. The normal dialog card uses 260 ms Smooth with the 97% scale and 8 px starting offset. The Settings frame capture checked its geometry against the backdrop on the same frame. [Dialog captures](dialogs.md). |
| 50 | `:where(.context-menu, .fm-menu, .composer-command-menu, .model-catalog-popover)` | File menu, composer menu or catalog popover mounts. Default top-left and −4 px. Composer opens up from bottom-left and +4 px. Model/Context anchors right except panel Model. Below opens from the top and −4 px. | `animation: amplefile-menu-in 150ms var(--amplefile-ease-smooth)` | Reduced. | Partial. File menus and model catalogs enter over 150 ms Smooth with 96% scale and 4 px translation. The file context menu qualified. The flipped Model and Context popovers cleared their triggers, and Context aligned its right edge. Model entrance opacity fit Smooth with 0.0102 RMS error and rejected linear interpolation. Both Reduce Motion cases painted the endpoints. In the compact Model capture, the moving side and top edges measured (302, 14) against (303.14, 12.21) predicted from opacity. The Context border fit the entrance opacity curve and its moving edges measured (16, 12) against (16.54, 12.69) predicted. Other specialty placements still need complete samples. [Specialty frames](dialog-specialty-frames.json). |
| 82 | `:where(.jump-to-latest)` | Jump to Latest becomes visible (6 px below). | `animation: amplefile-menu-in var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Matched. Jump to Latest mounts from 96% scale, +6 px and zero opacity over 180 ms. |
| 88 | `:where(.settings-tab-panel)` | Settings page mounts on selection. | `animation: amplefile-rise-in var(--amplefile-motion-base) var(--amplefile-ease-smooth)` | Reduced. | Matched. The 180 ms Smooth fade uses a 4 px paint-only rise. The About page sampled intermediate glyph position and opacity with a 0.0376 RMS fit. Both Reduce Motion cases reached the resting position directly. [Settings page frames](dialog-tour-outline-frames.json). |
| 94 | `:where(.chat-activity-indicator)` | A Chat activity indicator mounts. | `animation: amplefile-dot-in 220ms var(--amplefile-ease-pop)` | Reduced. | Partial. File-window activity badge is implemented. Check other surfaces. |
| 114 | `.is-copied svg` | Copy succeeds and replaces the icon with a check. | `animation: amplefile-confirm-pop 280ms var(--amplefile-ease-smooth)` | Reduced. | Matched. Copy confirmation scales the SVG with the segmented 280 ms curve. |
| 122 | `:root[data-theme] .app-shell :is(.ui-control, .send-button, .message-copy-button, .model-catalog-trigger, .message-code-toolbar button, .generated-image-actions button)` | Control gains/loses highlight, focus, pressed or disabled feedback. | `transition: background-color 110ms ease-out, color 110ms ease-out, border-color 110ms ease-out, box-shadow 110ms ease-out, opacity 110ms ease-out, filter 110ms ease-out, scale 160ms var(--amplefile-ease-smooth)` | Reduced. | Partial. GPUI interpolates resolved paint, including box-shadow geometry, opacity and vector and glyph brightness. The captured shadow and brightness samples fit the 110 ms ease-out curve and the reduced endpoints. Stable press hitboxes hold the 96% scale. Custom control coverage remains incomplete. [Control frames](dialog-control-frames.json). |

### `popover/popover.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 95 | `@scope (.popover) / .popover-capbtn` | Agent title button changes highlight. | `transition: background-color 110ms ease-out, color 110ms ease-out` | Reduced. | Matched. [Agent title captures](chat-frames.json) assert the 110 ms ease-out cap tint and icon ink on pointer entry and leave. Both Reduce Motion sources reach the target immediately. |
| 137 | `@scope (.popover) / .popover-dot.is-run` | Agent dot shows Working. | `animation: pop-pulse 1.2s ease-in-out infinite` | Reduced. | Matched. Each visible Agent Working dot repeats the 1200 ms scale and opacity pulse, with a still dot under Reduce Motion. |
| 580 | `@scope (.popover) / .agent-chat-row` | Agent history row gains/loses highlight. | `transition: background-color 110ms ease-out` | Reduced. | Matched. [Agent Chats captures](chat-frames.json) verify the 110 ms ease-out parent fill beneath Actions when the main Chat button is hovered. Both Reduce Motion sources settle immediately. |
| 622 | `.agent-child-row` | Agent Child Chat row mounts (when shared keyframes are present). | `animation: fm-fade-in var(--amplefile-motion-base) ease-out` | Reduced. | Matched. [Agent Child Chat frames](chat-control-frames.json) verify 180 ms ease-out opacity from zero and immediate settled ink under both Reduce Motion sources. |

### `styles.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 563 | `.connect-harness-chev` | AI agent app disclosure toggles. | `transition: transform 0.15s ease` | Reduced. | Partial. Connect AI app rows rotate the caret 90° on a 150 ms ease track. A caret-specific frame capture remains open. |
| 769 | `.settings-tab` | Settings tab changes highlight or selection. File manager overrides fill/ink below. | `transition: background-color 0.16s var(--amplefile-ease-smooth), border-color 0.16s var(--amplefile-ease-smooth), color 0.16s var(--amplefile-ease-smooth), box-shadow 0.16s var(--amplefile-ease-smooth)` | Reduced. | Matched in the shipped cascade. The File Manager Settings selector supersedes this 160 ms declaration with 140 ms ease-out. [Computed styles](dialog-reference.json). |
| 1223 | `.connected-folder-color-swatch` | Connected Folder swatch gains or loses hover/focus. | `transition: transform 0.14s var(--amplefile-ease-smooth), box-shadow 0.14s var(--amplefile-ease-smooth)` | None and transformed hover position reset. | Partial. The shipped Customize selector clears hover scale and shadow. The native palette controls stay at their resting scale. Per-swatch samples remain open. |
| 1272 | `.chat-activity-indicator.running > .chat-activity-dot` | Chat status becomes Running. | `animation: amplefile-activity-pulse 1.6s ease-in-out infinite` | Reduced. | Partial. The Child Chat status dot and sidebar Worker dot use the 1600 ms scale, opacity and halo pulse with the system-reduced 0.8 still opacity. The sidebar still needs a qualifying frame trace. |
| 1544 | `.message` | New Chat message mounts. Previously seen transcript rows use .settled. | `animation: chat-message-enter 0.24s var(--amplefile-ease-smooth)` | System also forces full opacity and neutral transform. | Matched. [Transcript frames](chat-frames.json) assert the 8 px rise and 240 ms Smooth opacity on a new prompt after the panel has settled. Streamed content keeps its entry clock, and Child Chat transcripts skip this entrance. |
| 1563 | `.message-time` | Message timestamp shown/hidden with footer. | `transition: opacity 0.1s ease-out` | Reduced. | Matched. The [timestamp capture](chat-frames.json) asserts the 100 ms ease-out opacity inside the panel footer in both directions. The app and device reduction traces show the settled endpoints. |
| 1594 | `.message-copy-button` | Copy button visibility or highlight changes. Shared control cascade also applies. | `transition: opacity 0.1s ease-out, border-color 0.1s ease-out, color 0.1s ease-out, background 0.1s ease-out` | Reduced. | Partial. [Worker Copy frames](chat-control-frames.json) verify the scoped 110 ms ease-out fill and icon ink in both directions and settled appearance under both Reduce Motion sources. Agent uses its 100 ms declaration. Its separate visibility and ink traces remain open. |
| 1629 | `.turn-landing` | Turn completion footer mounts after a reply. | `animation: turn-landing-enter 0.32s var(--amplefile-ease-smooth) 0.1s backwards` | System also shortens the delay. App duration override leaves the 100 ms delay. | Matched. The [Turn Summary frames](chat-frames.json) assert 5 px of travel and a 320 ms Smooth opacity curve after the 100 ms backwards-fill delay. App reduction retains the delay, and device reduction skips it. |
| 1997 | `.generated-image-actions` | Generated image toolbar shows/hides on hover/focus. | `transition: opacity 120ms ease` | Reduced. | Partial. [Picture toolbar frames](dialog-specialty-frames.json) and [Chat frames](chat-frames.json) verify the 120 ms ease opacity on pointer entry, leave, focus and blur, with settled endpoints for both Reduce Motion sources. The toolbar overlays the picture. The hoverless pointer state remains open. |
| 2251 | `.suggested-prompt-button` | Suggested prompt control changes highlight. | `transition: background-color 0.16s var(--amplefile-ease-smooth), border-color 0.16s var(--amplefile-ease-smooth), color 0.16s var(--amplefile-ease-smooth), box-shadow 0.16s var(--amplefile-ease-smooth)` | Reduced. | Partial. The suggested follow-up uses the 160 ms Smooth fill, ink, border and shadow track on hover and focus. Its frame qualification remains open. |
| 2525 | `.composer-input-shell` | Composer field gains/loses focus. | `transition: border-color 0.18s var(--amplefile-ease-smooth), box-shadow 0.18s var(--amplefile-ease-smooth)` | Reduced. | Partial. [Worker composer frames](chat-control-frames.json) verify the 180 ms Smooth focus border both ways, the focus ring entrance and both reduced endpoints. The ring fade on blur is undersampled, and the Agent shadow remains open. |
| 2837 | `.send-button` | Send control changes hover/focus/active/disabled state. Shared controls also transition the independent scale. | `transition: transform 0.16s var(--amplefile-ease-smooth), box-shadow 0.16s var(--amplefile-ease-smooth), opacity 0.16s var(--amplefile-ease-smooth)` | System also resets hover/focus/active transform. | Partial. Worker Send and Stop now combine the 160 ms Smooth lift, compression, shadow and opacity with the existing independent press scale. The full resolved property set still needs a frame capture. |
| 2892 | `.publish-review-modal` | Publish review dialog mounts. | `animation: review-pop 0.14s ease-out` | System also forces full opacity and neutral transform. | Matched. Version History uses 140 ms ease-out from 98% scale, +8 px and zero opacity. The compact capture measured the right card edge at x=848 against 847.67 predicted from the reference curve. Both Reduce Motion cases reached the endpoint directly. [Dialog captures](dialogs.md). |
| 3597 | `.spin` | Shared busy indicator mounts. | `animation: spin 0.9s linear infinite` | Important spinner shorthand conflicts with important duration/iteration longhands. Render reaches the settled orientation under global reduction. | Partial. The 900 ms linear spinner covers Context compaction, Version History, Connect AI and Image Providers. Chat attachments, model-save and busy buttons remain open, along with spinner-specific frame evidence. |
| 3819 | `.toast` | Toast mounts. | `animation: toast-in 0.16s var(--amplefile-ease-smooth)` | Reduced. | Matched. The native notice enters from 8 px below with fade and 160 ms Smooth. |
| 5206 | `.model-catalog-chevron` | Model catalog disclosure toggles. | `transition: transform 0.15s ease` | Reduced. | Partial. Settings, Customize and Tour model catalog carets rotate 180° over 150 ms ease. Visible intermediate angle samples remain open. |
| 6109 | `.app-shell .connected-folder-appearance-modal .connected-folder-color-swatch` | Customize swatch background changes. | `transition: background 120ms` | Reduced. | Partial. The Customize swatch eases its resolved background over 120 ms. Both Reduce Motion cases painted the endpoints and the normal-motion capture recorded intermediate paint. The full curve still needs more intermediate frames. [Swatch frames](dialog-specialty-frames.json). |
| 6389 | `.app-shell .settings-window .settings-tab` | Settings tab highlight/selection (overridden in file-manager-dialogs.css). | `transition: color 120ms ease, background-color 120ms ease` | Reduced. | Matched in the shipped cascade. The File Manager Settings selector supersedes this 120 ms declaration with 140 ms ease-out. [Computed styles](dialog-reference.json). |
| 6665 | `.appearance-preset-swatch` | Appearance preset swatch changes focus/selection. | `transition: border-color .15s ease, box-shadow .15s ease` | Reduced. | Partial. The preset swatch uses 150 ms ease. The selected outline paints separately, as in the tagged cascade. Focus and selection frame qualification remains open. |
| 7215 | `:root[data-theme] .app-shell .ui-control` | Themed common control highlight (the motion.css rule extends this). | `transition: background-color 110ms ease-out, color 110ms ease-out` | Reduced. | Partial. The themed control path interpolates resolved foreground and fill. Coverage of all custom controls and explicitly colored children remains open. [Control frames](dialog-control-frames.json). |
| 7282 | `:root[data-theme] .app-shell button` | Themed button changes highlight. | `transition: background-color 110ms ease-out, color 110ms ease-out` | Reduced. | Partial. Common buttons use the 110 ms ease-out paint profile. Individually drawn controls still need coverage. |
| 7366 | `.turn-files button` | Turn file button changes highlight. | `transition: background-color 110ms` | Reduced. | Matched. The [row captures](chat-frames.json) verify the 110 ms ease fill in both directions. Both Reduce Motion sources settle immediately. |
| 7686 | `.conversation-context-meter` | Conversation context enters a different utilization level. | `transition: background-color 110ms` | Reduced. | Partial. The Context trigger hover fit 110 ms CSS Ease with 0.0437 RMS error and rejected a linear track. Both Reduce Motion captures showed endpoints. The toolkit has a separate open-state tint, which still needs comparison with the release's shared hover/open tint. [Context frames](dialog-specialty-frames.json). |

### `work-request.css`

| Line | Selector | Trigger | Animated properties, duration, curve and delay | Reduce Motion | Rust |
| --- | --- | --- | --- | --- | --- |
| 12 | `.work-question textarea` | Question answer field gains or loses focus. | `transition: border-color 110ms ease-out, box-shadow 110ms ease-out` | Reduced. | Matched. [Question captures](chat-frames.json) sample the 110 ms ease-out border and 3 px focus ring independently on focus and blur. Both Reduce Motion sources settle immediately. |
| 37 | `.work-file-button` | Work file button gains or loses highlight. | `transition: color 120ms ease` | Reduced. | Partial. Work File text inherits the eased 120 ms hover ink from its control. Its color curve is unqualified. |
| 50 | `.work-choice-button` | Choice button changes highlight or selected state. | `transition: background-color 110ms ease-out, border-color 110ms ease-out` | Reduced. | Matched. [Choice frames](chat-control-frames.json) and the [question frames](chat-frames.json) verify the 110 ms ease-out hover fill and selected border, the separate one-pixel inset, and immediate settled paint under both Reduce Motion sources. |

## Keyframe definitions

| Source | Name | Keyframes | Duration, curve, trigger, Reduce Motion and Rust status |
| --- | --- | --- | --- |
| `brand.css:85` | `amplefile-lockup-in` | `from { opacity: 0; transform: translateY(6px) scale(0.97); } to { opacity: 1; transform: translateY(0) scale(1); }` | `brand.css:57` |
| `components/chat/child-work.css:125` | `child-fold-open` | `from { grid-template-rows: 0fr; opacity: 0; }` | `components/chat/child-work.css:123` |
| `components/chat/work-steps.css:302` | `work-step-shimmer` | `from { background-position: 130% 0; } to { background-position: -130% 0; }` | `components/chat/work-steps.css:299` |
| `components/chat/work-steps.css:313` | `work-step-enter` | `from { opacity: 0; transform: translateY(2px); }` | `components/chat/work-steps.css:99` |
| `components/file-manager/file-manager-browser.css:160` | `fm-browser-spin` | `to { rotate: 360deg; }` | `components/file-manager/file-manager-browser.css:157` |
| `components/file-manager/file-manager-browser.css:245` | `fm-browser-loading` | `from { translate: -100% 0; } to { translate: 250% 0; }` | `components/file-manager/file-manager-browser.css:242` |
| `components/file-manager/file-manager-index.css:240` | `fm-index-turn` | `to { transform: rotate(360deg); }` | `components/file-manager/file-manager-index.css:237` |
| `components/file-manager/file-manager-operations.css:115` | `fm-op-in` | `from { opacity: 0; translate: 0 6px; }` | `components/file-manager/file-manager-operations.css:31` |
| `components/file-manager/file-manager-operations.css:119` | `fm-op-sweep` | `from { left: -30%; } to { left: 100%; }` | `components/file-manager/file-manager-operations.css:91` |
| `components/file-manager/file-manager-places.css:96` | `fm-trash-spin` | `to { transform: rotate(360deg); }` | `components/file-manager/file-manager-places.css:93` |
| `components/file-manager/file-manager-tabs.css:84` | `fm-tab-in` | `from { flex-basis: 0; width: 0; min-width: 0; max-width: 0; opacity: 0; }` | `components/file-manager/file-manager-tabs.css:81` |
| `components/file-manager/file-manager.css:2304` | `fm-pulse` | `0%, 100% { opacity: 1; transform: scale(1); } 50% { opacity: 0.35; transform: scale(0.75); }` | `components/file-manager/file-manager.css:3674` |
| `components/file-manager/file-manager.css:3535` | `fm-sidebar-row-open` | `from { height: 0; opacity: 0; overflow: clip; } to { overflow: clip; }` | `components/file-manager/file-manager.css:3546` |
| `components/file-manager/file-manager.css:3540` | `fm-sidebar-row-drop` | `from { translate: 0 -7px; }` | `components/file-manager/file-manager.css:3551` |
| `components/file-manager/file-manager.css:3561` | `fm-from-right` | `from { opacity: 0; translate: 16px 0; }` | `components/file-manager/file-manager.css:3624`, `components/file-manager/file-manager.css:3651` |
| `components/file-manager/file-manager.css:3565` | `fm-from-left` | `from { opacity: 0; translate: -16px 0; }` | `components/file-manager/file-manager.css:3628` |
| `components/file-manager/file-manager.css:3569` | `fm-push-in` | `from { opacity: 0; translate: 32px 0; }` | `components/file-manager/file-manager.css:3642` |
| `components/file-manager/file-manager.css:3573` | `fm-fade-in` | `from { opacity: 0; }` | `components/file-manager/file-manager-browser.css:190`, `components/file-manager/file-manager-browser.css:442`, `components/file-manager/file-manager.css:241`, `components/file-manager/file-manager.css:290`, `components/file-manager/file-manager.css:333`, `components/file-manager/file-manager.css:3632`, `components/file-manager/file-manager.css:3646`, `components/file-manager/file-manager.css:3683`, `popover/popover.css:622` |
| `components/file-manager/file-manager.css:3577` | `fm-rise-in` | `from { opacity: 0; translate: 0 6px; }` | `components/file-manager/file-manager-browser.css:474`, `components/file-manager/file-manager.css:3656`, `components/file-manager/file-manager.css:3660` |
| `components/file-manager/file-manager.css:3581` | `fm-sheet-in` | `from { opacity: 0; translate: 0 -10px; scale: 0.98; }` | `components/file-manager/file-manager.css:3679` |
| `components/file-manager/file-manager.css:3585` | `fm-pop-in` | `from { opacity: 0; scale: 0; }` | `components/file-manager/file-manager-browser.css:167`, `components/file-manager/file-manager.css:3670`, `components/file-manager/file-manager.css:3674` |
| `motion.css:9` | `amplefile-fade-in` | `from { opacity: 0; }` | `components/file-manager/file-manager-tour.css:26`, `components/file-manager/file-manager-tour.css:78`, `motion.css:38` |
| `motion.css:13` | `amplefile-dialog-in` | `from { opacity: 0; scale: 0.97; translate: 0 8px; }` | `motion.css:42` |
| `motion.css:17` | `amplefile-menu-in` | `from { opacity: 0; scale: 0.96; translate: 0 var(--amplefile-menu-rise, -4px); }` | `components/file-manager/file-manager-browser.css:328`, `components/file-manager/file-manager.css:305`, `motion.css:50`, `motion.css:82` |
| `motion.css:21` | `amplefile-rise-in` | `from { opacity: 0; translate: 0 4px; }` | `motion.css:88` |
| `motion.css:25` | `amplefile-dot-in` | `from { opacity: 0; scale: 0; }` | `motion.css:94` |
| `motion.css:29` | `amplefile-confirm-pop` | `0% { opacity: 0; scale: 0.4; } 60% { opacity: 1; scale: 1.15; } 100% { scale: 1; }` | `motion.css:114` |
| `popover/popover.css:26` | `pop-pulse` | `0%, 100% { opacity: 1; transform: scale(1); } 50% { opacity: 0.35; transform: scale(0.75); }` | `popover/popover.css:137` |
| `styles.css:1275` | `amplefile-activity-pulse` | `0%, 100% { opacity: 0.38; transform: scale(0.8); box-shadow: 0 0 0 0 rgba(87, 148, 189, 0); } 50% { opacity: 1; transform: scale(1); box-shadow: 0 0 0 3px rgba(87, 148, 189, 0.2); }` | `styles.css:1272` |
| `styles.css:1632` | `turn-landing-enter` | `from { opacity: 0; transform: translateY(5px); } to { opacity: 1; transform: translateY(0); }` | `styles.css:1629` |
| `styles.css:2213` | `chat-message-enter` | `from { opacity: 0; transform: translateY(8px); } to { opacity: 1; transform: translateY(0); }` | `styles.css:1544` |
| `styles.css:2974` | `review-pop` | `from { opacity: 0; transform: translateY(8px) scale(0.98); } to { opacity: 1; transform: translateY(0) scale(1); }` | `styles.css:2892` |
| `styles.css:3600` | `spin` | `to { transform: rotate(360deg); }` | `styles.css:3597` |
| `styles.css:3878` | `toast-in` | `from { opacity: 0; transform: translateY(8px); } to { opacity: 1; transform: translateY(0); }` | `styles.css:3819` |

## Timing overrides and suppression

| Source | Scope | Declaration | Effect |
| --- | --- | --- | --- |
| `application-appearance.css:182` | `:root[data-appearance-motion="reduce"] *, :root[data-appearance-motion="reduce"] *::before, :root[data-appearance-motion="reduce"] *::after` | `transition-duration: 0.01ms !important` | Applies on the indicated Reduce Motion preference. |
| `application-appearance.css:183` | `:root[data-appearance-motion="reduce"] *, :root[data-appearance-motion="reduce"] *::before, :root[data-appearance-motion="reduce"] *::after` | `animation-duration: 0.01ms !important` | Applies on the indicated Reduce Motion preference. |
| `application-appearance.css:184` | `:root[data-appearance-motion="reduce"] *, :root[data-appearance-motion="reduce"] *::before, :root[data-appearance-motion="reduce"] *::after` | `animation-iteration-count: 1 !important` | Applies on the indicated Reduce Motion preference. |
| `application-appearance.css:192` | `@media (prefers-reduced-motion: reduce) / :root[data-appearance-palette] *, :root[data-appearance-palette] *::before, :root[data-appearance-palette] *::after` | `transition-duration: 0.01ms !important` | Applies on the indicated Reduce Motion preference. |
| `application-appearance.css:193` | `@media (prefers-reduced-motion: reduce) / :root[data-appearance-palette] *, :root[data-appearance-palette] *::before, :root[data-appearance-palette] *::after` | `animation-duration: 0.01ms !important` | Applies on the indicated Reduce Motion preference. |
| `application-appearance.css:194` | `@media (prefers-reduced-motion: reduce) / :root[data-appearance-palette] *, :root[data-appearance-palette] *::before, :root[data-appearance-palette] *::after` | `animation-iteration-count: 1 !important` | Applies on the indicated Reduce Motion preference. |
| `brand.css:107` | `@media (prefers-reduced-motion: reduce) / .amplefile-lockup[data-animated="true"] .amplefile-lockup-art` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/chat/child-work.css:127` | `@media (prefers-reduced-motion: reduce) / .child-disclosure svg, .fm-menu-children, .child-work-row, .child-breadcrumb` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/chat/child-work.css:127` | `@media (prefers-reduced-motion: reduce) / .child-disclosure svg, .fm-menu-children, .child-work-row, .child-breadcrumb` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/chat/child-work.css:129` | `:root[data-appearance-motion="reduce"] :is(.child-disclosure svg, .fm-menu-children, .child-work-row, .child-breadcrumb, .agent-child-row)` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/chat/child-work.css:129` | `:root[data-appearance-motion="reduce"] :is(.child-disclosure svg, .fm-menu-children, .child-work-row, .child-breadcrumb, .agent-child-row)` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/chat/messages.css:16` | `@media (prefers-reduced-motion: reduce) / .chat-harness-mark` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/chat/work-steps.css:325` | `@media (prefers-reduced-motion: reduce) / .work-steps .work-step-shimmer` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-browser.css:35` | `:root[data-appearance-motion="reduce"] .fm-main[data-browser="split"] .fm-files > .fm-pathbar` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-browser.css:37` | `@media (prefers-reduced-motion: reduce) / .fm-main[data-browser="split"] .fm-files > .fm-pathbar` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-browser.css:77` | `.fm-main:has(.fm-browser-resize.is-dragging) .fm-browser` | `transition: none` | The Browser drag follows the pointer directly. |
| `components/file-manager/file-manager-browser.css:645` | `@media (prefers-reduced-motion: reduce) / .fm-browser-spinner, .fm-browser-address.is-loading::after` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-customize.css:795` | `@media (prefers-reduced-motion: reduce) / :root[data-theme] .app-shell.layout-file-manager .connected-folder-appearance-modal .smart-search-switch input[type="checkbox"], :root[data-theme] .app-shell.layout-file-manager .connected-folder-appearance-modal .smart-search-switch input[type="checkbox"]::before` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-dialogs.css:714` | `:root[data-appearance-motion="reduce"] :is(.ui-disclosure-body, .ui-disclosure-chevron)` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-dialogs.css:715` | `@media (prefers-reduced-motion: reduce) / :is(.ui-disclosure-body, .ui-disclosure-chevron)` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-index.css:246` | `@media (prefers-reduced-motion: reduce) / .fm-index-ring` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-operations.css:185` | `@media (prefers-reduced-motion: reduce) / .fm-op-bar.is-indeterminate > span` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-operations.css:188` | `:root[data-appearance-motion="reduce"] .fm-op-bar.is-indeterminate > span` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-places.css:101` | `@media (prefers-reduced-motion: reduce) / .fm-trash-spinner` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-tour.css:19` | `.fm-tour-ring` | `transition: none` | Supersedes the associated effect above. |
| `components/file-manager/file-manager-tour.css:48` | `.fm-tour-card` | `transition-property: none` | Supersedes the associated effect above. |
| `components/file-manager/file-manager-tour.css:109` | `:root[data-appearance-motion="reduce"] .fm-tour-outline` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager-tour.css:111` | `@media (prefers-reduced-motion: reduce) / .fm-tour-outline` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager.css:307` | `.fm-chat-badge .chat-activity-indicator` | `animation: none` | The badge wrapper handles entrance. |
| `components/file-manager/file-manager.css:631` | `:root[data-appearance-motion="reduce"] .fm-tool.fm-tool-toggle svg` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager.css:632` | `@media (prefers-reduced-motion: reduce) / .fm-tool.fm-tool-toggle svg` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager.css:1462` | `:root[data-appearance-motion="reduce"] :is(.fm-automations-body, .fm-automations-h svg)` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager.css:1463` | `@media (prefers-reduced-motion: reduce) / :is(.fm-automations-body, .fm-automations-h svg)` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager.css:2310` | `@media (prefers-reduced-motion: reduce) / .fm-dot.is-run` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager.css:3529` | `@media (prefers-reduced-motion: reduce) / .fm-sidebar-caret svg` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager.css:3547` | `.fm-sidebar-node.is-arriving` | `animation-delay: calc(var(--fm-arrive-index, 0) * 28ms)` | Staggers the associated mount effect. |
| `components/file-manager/file-manager.css:3552` | `.fm-sidebar-node.is-arriving > .fm-sidebar-item` | `animation-delay: calc(var(--fm-arrive-index, 0) * 28ms)` | Staggers the associated mount effect. |
| `components/file-manager/file-manager.css:3663` | `.fm-suggests .fm-suggest:nth-child(2)` | `animation-delay: 40ms` | Staggers the associated mount effect. |
| `components/file-manager/file-manager.css:3664` | `.fm-suggests .fm-suggest:nth-child(3)` | `animation-delay: 80ms` | Staggers the associated mount effect. |
| `components/file-manager/file-manager.css:3665` | `.fm-suggests .fm-suggest:nth-child(4)` | `animation-delay: 120ms` | Staggers the associated mount effect. |
| `components/file-manager/file-manager.css:3709` | `.fm-tool:active:not(:disabled), .fm-btn:active:not(:disabled), .fm-capbtn:active:not(:disabled), .fm-heading-add:active:not(:disabled), :root[data-theme] .app-shell :is(.fm-chats-disclosure, .fm-chats-limit, .fm-chats .fm-heading-add, .fm-ph-t):active:not(:disabled)` | `transition-duration: 110ms, 110ms, 110ms, 110ms, 70ms` | Held scale is 0.95 after 70 ms. Released scale uses 160 ms. |
| `components/file-manager/file-manager.css:3724` | `:root[data-appearance-motion="reduce"] .app-shell :is(.fm-chats *, .fm-ph-t, .fm-ph-t svg, .fm-menu)` | `animation: none !important` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager.css:3725` | `:root[data-appearance-motion="reduce"] .app-shell :is(.fm-chats *, .fm-ph-t, .fm-ph-t svg, .fm-menu)` | `transition: none !important` | Applies on the indicated Reduce Motion preference. |
| `components/file-manager/file-manager.css:3727` | `:root[data-appearance-motion="reduce"] .fm-chat-list::before` | `transition: none !important` | Applies on the indicated Reduce Motion preference. |
| `motion.css:130` | `:root[data-theme] .app-shell :is(.ui-control, .send-button, .message-copy-button, .model-catalog-trigger, .message-code-toolbar button, .generated-image-actions button):active:not(:disabled)` | `transition-duration: 110ms, 110ms, 110ms, 110ms, 110ms, 110ms, 70ms` | Held scale is 0.96 after 70 ms. Released scale uses 160 ms. |
| `motion.css:137` | `[data-exit-ghost]:not([data-exit-ghost="css"]), [data-exit-ghost] *` | `animation: none !important` | The copy only plays its assigned exit. |
| `motion.css:138` | `[data-exit-ghost]:not([data-exit-ghost="css"]), [data-exit-ghost] *` | `transition: none !important` | The copy only plays its assigned exit. |
| `popover/popover.css:142` | `@scope (.popover) / @media (prefers-reduced-motion: reduce) / .popover-dot.is-run` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `popover/popover.css:618` | `@scope (.popover) / @media (prefers-reduced-motion: reduce) / .agent-chat-row, .popover-capbtn` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `styles.css:1294` | `@media (prefers-reduced-motion: reduce) / .chat-activity-indicator.running > .chat-activity-dot` | `animation: none` | Applies on the indicated Reduce Motion preference. |
| `styles.css:1555` | `.message.settled` | `animation: none` | Previously seen messages skip entrance. |
| `styles.css:3936` | `@media (prefers-reduced-motion: reduce) / *, *::before, *::after` | `animation-delay: 0.01ms !important` | Applies on the indicated Reduce Motion preference. |
| `styles.css:3955` | `@media (prefers-reduced-motion: reduce) / .spin` | `animation: spin 0.9s linear infinite !important` | Applies on the indicated Reduce Motion preference. |
| `styles.css:4861` | `@media (prefers-reduced-motion: reduce) / *, *::before, *::after` | `transition-duration: 0.01ms !important` | Applies on the indicated Reduce Motion preference. |
| `styles.css:4862` | `@media (prefers-reduced-motion: reduce) / *, *::before, *::after` | `animation-duration: 0.01ms !important` | Applies on the indicated Reduce Motion preference. |
| `styles.css:4863` | `@media (prefers-reduced-motion: reduce) / *, *::before, *::after` | `animation-iteration-count: 1 !important` | Applies on the indicated Reduce Motion preference. |
| `styles.css:6232` | `@media (prefers-reduced-motion: reduce) / .connected-folder-color-swatch` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `styles.css:7531` | `@media(prefers-reduced-motion:reduce) / :root[data-theme] .app-shell :is(button,.file-row)` | `transition: none` | Applies on the indicated Reduce Motion preference. |
| `work-request.css:44` | `@media (prefers-reduced-motion: reduce) / .work-file-button` | `transition: none` | Applies on the indicated Reduce Motion preference. |

## Scripted motion

| Source | Effect and trigger | Duration, delay, curve and endpoints | Reduce Motion | Rust |
| --- | --- | --- | --- | --- |
| `lib/motion.ts:171` | Crossfade outgoing main/Agent Chat on switching Chat, Chat tab or child trail. Inert copy stays above the new Chat. | 180 ms Smooth, opacity 1→0. | Suppressed and canceled in flight. | Partial. [Worker and Agent Child Chat frames](chat-control-frames.json) and the [Worker switch frames](chat-frames.json) verify the inert 180 ms Smooth crossfade and immediate reduced paint. Cross-tab capture remains open. |
| `lib/motion.ts:188` | `css` exit for the departing Tour step body. | 180 ms Smooth reversed, opacity 1→0 via the Tour CSS rule. | Suppressed and canceled in flight. | Matched. The old Tour body replays inertly above the new step. The aligned opacity samples matched the reversed 180 ms Smooth fade. Both Reduce Motion captures jumped directly. [Tour frames](dialog-run-frames.json). |
| `lib/motion.ts:190` | Dialog or publish review closes. | 150 ms ease-out opacity 1→0, simultaneously 150 ms Smooth scale 1→0.98 and Y 0→4 px. | Suppressed and canceled in flight. | Matched. Common dialogs and Version History share inert 150 ms dismissal with ease-out opacity and Smooth scale and translation. Both window captures qualified against the curves. Version History measured the shrinking card at x=846 against 845.89 predicted. [Dialog captures](dialogs.md). |
| `lib/motion.ts:198` | Menu, context menu, composer/model popover, Chat rename, Connected Folder switcher, Go to Folder or breadcrumb menu closes or unmounts. | 110 ms ease-out opacity 1→0 and scale 1→0.97. | Suppressed and canceled in flight. | Partial. File menus, their submenu branches, composer and model popovers, and Go to Folder replay on dismissal. File menu capture qualified. Composer Model and Context rejected a linear fit on 110 ms ease-out opacity, and the same capture checked their 97% exit scale against the painted edges. Both Reduce Motion captures painted the endpoints. Worker mentions also replay on dismissal. Mentions and the remaining specialty exit variants still need individual frames. The old rename and switcher selectors have no matching markup in the tag. [Specialty frames](dialog-specialty-frames.json). |
| `lib/motion.ts:198` | Browser site menu closes. | 110 ms ease-out opacity 1→0 and scale 1→0.97. | Suppressed and canceled in flight. | Not applicable. Browser pane deferred. |
| `lib/motion.ts:203` | Chat row, badge/status or Agent history child row unmounts. | 110 ms ease-out opacity 1→0. | Suppressed and canceled in flight. | Partial. Departing sidebar Chat rows, badges, status words and Agent Child Chat rows replay their paint for 110 ms Ease Out. The Agent exit and both reduced endpoints qualified. Sidebar departure curves remain open. [Agent Child Chat frames](chat-control-frames.json) |
| `lib/motion.ts:205` | Toast dismissed or expires. | 220 ms Smooth block collapse including margins/borders/padding/gap. 220 ms ease-out overall, opacity 1→0 and X 0→16 px at offset 0.55, then hold. | Suppressed and canceled in flight. | Partial. The native notice fades, slides and collapses within its current slot. The layout gap closes after the slot is removed. |
| `lib/motion.ts:207` | Worker receipt, setup offer, nested sidebar folder, Chats section, update card or Child Chat menu branch unmounts. | 180 ms Smooth block collapse including margins/borders/padding/gap, 180 ms ease-out opacity 1→0. | Suppressed and canceled in flight. | Partial. Nested sidebar folders, the Chats section, provider update cards and Worker Child Chat branches retain inert 180 ms departures. The nested sidebar height curve, immediate accessibility removal and Worker branch collapse are qualified. Independent opacity, other consumers, and ordinary Chats and update-card exit traces remain open. [File-window frames](window-frames.json) [Worker branch frames](chat-control-frames.json) |
| `lib/motion.ts:209` | Tab closes. | 170 ms Smooth inline collapse including margins/borders/padding/gap, 170 ms ease-out opacity 1→0 at offset 0.6, then hold. | Suppressed and canceled in flight. | Matched. Closing tabs leave a 170 ms shrinking slot with inert paint faded to zero at the tagged 0.6 keyframe. Neighboring tab-strip geometry fits 170 ms Smooth and snaps under either Reduce Motion setting. [File-window frames](window-frames.json) |
| `lib/motion.ts:248` | Glide utility from prior layout rectangle. No callsites in the tag. | 340 ms Smooth by default from measured X/Y delta to zero. Skips offsets under 1 px. | Suppressed and canceled in flight. | Not applicable. Unused utility. |
| `lib/motion.ts:258` | Settles a Connected Folder view choice, Recents/search transition or Tour Open Folder step. | 220 ms Smooth opacity 0.25→1 and Y 3→0 px. | Suppressed and canceled in flight. | Partial. File view choices, Recents, and search result transitions settle by 3 px and fade from 0.25 over 220 ms Smooth. The List and Icons capture passed with both reduction settings. Recents, search, and the Tour step need separate frame observations. [File-window frames](window-frames.json) |
| `lib/motion.ts:270` | Folder navigation when new content arrives. | 220 ms Smooth opacity 0.2→1 and X ±14→0 px or Y 3→0 px. | Suppressed and canceled in flight. | Matched. Native folder listing uses the same offsets, opacity and timing, with a paint-only translation. |
| `lib/motion.ts:277` | Running Worker becomes attention/unread. | 460 ms Smooth effect easing. Dot scale 1→1.6 at offset .35→1. Separate 620 ms Smooth ring opacity 0.8→0 and scale 1→3. | Suppressed and canceled in flight. | Partial. File-window finish ring exists. Check Agent and all Chat surfaces. |
| `lib/tab-chrome-motion.ts:52` | Active tab changes and both tabs have a visible frame. Retargets from visible rectangle. | 180 ms Smooth. Measured X and width converge to new tab. Zero delay. | Suppressed and canceled in flight. | Matched. The active tab frame animates X and width from the visible rectangle. Pixels fit 180 ms Smooth for selection travel. Reorder follows directly and both Reduce Motion settings snap selection to the target. [File-window frames](window-frames.json) |

Exit plumbing takes only the directly removed node, cancels same-identity replacements, strips input and accessibility hooks, preserves scroll and edited form values, skips hidden documents and embedded media, and removes stalled copies after one second. The default selectors and `data-exit-motion` callers are represented above. The separate Agent renderer imports the Chat crossfade directly.

## Frame callbacks and inline styles

No Framer Motion, CSS View Transitions or `startViewTransition` calls were found. Inline translation in the file list, grid, results and Recently Deleted positions virtual rows, without interpolation. Inline sidebar index/row/depth and panel index variables feed the CSS rules above. Browser fraction drives the deferred Browser split. Numeric progress widths feed the operation-meter CSS transition. Dynamic Tour geometry is measured before paint. Focus/reveal callbacks and stream batching are instantaneous on their scheduled frame. These callbacks have no duration, easing, delay or special Reduce Motion behavior. Native counterparts use the native event/layout loop. Browser-only callbacks are deferred.

| Source | Frame callback | Disposition |
| --- | --- | --- |
| `App.tsx:115` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/chat/ChatComposer.tsx:75` | Focus and restore selection in the composer. | Scheduling only. |
| `components/chat/ChatPanel.tsx:1006` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/chat/ChatPanel.tsx:1034` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/chat/ChatPanel.tsx:1091` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/chat/ChatPanel.tsx:1157` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/chat/ChatPanel.tsx:1251` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/chat/WorkRequest.tsx:153` | Focus the newly mounted question control. | Scheduling only. |
| `components/chat/useLiveReply.ts:34` | Coalesce incoming stream text. | Scheduling only. |
| `components/file-manager/BrowserPageView.tsx:112` | Browser view geometry or focus. | Not applicable. Browser pane deferred. |
| `components/file-manager/BrowserPageView.tsx:175` | Browser view geometry or focus. | Not applicable. Browser pane deferred. |
| `components/file-manager/BrowserPageView.tsx:180` | Browser view geometry or focus. | Not applicable. Browser pane deferred. |
| `components/file-manager/BrowserPageView.tsx:188` | Browser view geometry or focus. | Not applicable. Browser pane deferred. |
| `components/file-manager/FileEntries.tsx:180` | Read scroll mask and separator geometry. | Scheduling only. |
| `components/file-manager/FileManagerView.tsx:601` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/file-manager/FileManagerView.tsx:626` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/file-manager/FileManagerView.tsx:1026` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/file-manager/FileManagerView.tsx:1067` | Browser view geometry or focus. | Not applicable. Browser pane deferred. |
| `components/file-manager/FileManagerView.tsx:2049` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/file-manager/FileResultList.tsx:16` | Reveal focused result after layout. | Scheduling only. |
| `components/file-manager/GoToFolderSheet.tsx:104` | Mount and focus/select sheet field. | Scheduling only. |
| `components/file-manager/TourSpotlight.tsx:123` | Measure spotlight or contain focus. | Scheduling only. |
| `components/file-manager/TourSpotlight.tsx:139` | Measure spotlight or contain focus. | Scheduling only. |
| `components/file-manager/TrashView.tsx:126` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/file-manager/useFileManagerNavigation.ts:114` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/file-manager/useFileSelection.ts:53` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `components/file-manager/useFileSelection.ts:170` | Requeue edge scroll while rubber-band drags outside view. | Gesture-driven scroll. Native marquee edge scroll owns the equivalent interaction. |
| `components/file-manager/useFileSelection.ts:219` | Requeue edge scroll while rubber-band drags outside view. | Gesture-driven scroll. Native marquee edge scroll owns the equivalent interaction. |
| `file-picker/Picker.tsx:136` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `hooks/useModalDialog.ts:119` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `popover/AgentChatHistory.tsx:69` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `popover/PopoverApp.tsx:276` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `popover/PopoverApp.tsx:760` | Focus, selection or reveal after mounting or layout. | Scheduling only. |
| `ui/feedback.tsx:98` | Focus, selection or reveal after mounting or layout. | Scheduling only. |

## Counts

Matched **21**, partial **39**, missing **57**, not applicable **14** (131 effects).
