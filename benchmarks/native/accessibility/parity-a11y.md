# Linux accessibility and chooser parity

The native and released chooser were observed in isolated Xvfb sessions at
850 × 550. The release uses a WebKit portal window. The preview uses its
registered GPUI window and retains the preview application ID and registry.
The comparison covers the Places sidebar, lockup, path field, aligned columns,
and footer. The screenshots remain local under `target/lane-tmp/`.

The [private-session runner](run-parity.sh) runs the window, dialog, chooser,
and chooser keyboard journeys against a built desktop.
The [private D-Bus integration tests](../../../crates/amplefile-platform/tests/file_manager_bus.rs)
exercise portal options, cancellation, selection responses, failure response 2,
and a failed ReloadConfig against disposable state.

Numeric IDs have the `FE-SET-` prefix.

## P1

| IDs | Status | Evidence or remaining work |
| --- | --- | --- |
| 062, 124 | Closed | The chooser walk discovers Places buttons and the file grid, verifies the Connected Folder eligibility and recency rules, exercises both dropdowns, and checks selection and the returned URI. Escape and obsolete row actions leave the request pending. |
| 115 | Closed | The window walk invokes New Tab, checks selected and inactive tabs, activates an inactive tab, and closes the active tab through its Close Tab button. |
| 116 | Partial | The Drives group has named Mount and Eject actions that use the device command. Exercise both actions with a removable device. |
| 118 | Partial | The Action button opens its accessible menu. AccessKit stores `HasPopup::Menu`. The pinned Unix adapter omits that AT-SPI state, so the button also describes the menu. |
| 119 | Partial | Application menus, Action, and converted context menus publish menu items. Finish the toolkit dropdown and submenu paths and verify focus on each. |
| 121 | Closed | The window walk finds File, Edit, View, and Go, invokes File and Edit commands, and finds Minimize, Maximize, and Close in the isolated desktop layout. |
| 122 | Closed | The window walk checks the named conflict dialog, default focus, and Apply to all checkbox, then invokes Keep Both and compares all four files. |
| 125 | Closed | The window walk enters a search, locates matching results by role, name and location, and activates a result to open its folder. |
| 139–141 | Closed | The window and dialog walks create a folder through its focused name field, exercise both Trash confirmations, and rename a Chat through its focused, prefilled title field. |

## P2

| IDs | Status | Evidence or remaining work |
| --- | --- | --- |
| FE-PANEL-078 | Partial | The visible Chat publishes a polite reply announcement when an observed turn settles successfully. Verify the emitted announcement count through a complete live turn. |
| 064–068 | Closed | The chooser walk checks columns and sorting, picks filter and option values, toggles a checkbox, and invokes Cancel then Replace. Cancel returns focus to File name and leaves the portal request pending. |
| 071 | Partial | The Xvfb probe verifies `WM_TRANSIENT_FOR` and observes the EWMH modal request after MapNotify. Window-manager enforcement and Wayland modality remain unverified. GPUI's Wayland handle exposes the surface; the modal protocol needs the toplevel. |
| 073 | Partial | Device appearance supplies the chooser colors. The X11 comparison verifies light appearance. Exercise a live light-to-dark transition. |
| 077, 078, 080, 082 | Closed | The keyboard walk exercises Ctrl+H, Ctrl+L, Home, End, type-to-select, Space, Ctrl+A, Return, Ctrl+Return, and a file path beginning with `~`. |
| 079 | Closed | The keyboard walk Shift-clicks through AT-SPI from a named anchor to the last row and verifies every row in the range is selected. The selection tests verify the anchor across successive ranges. |
| 086, 087 | Closed | The backend and chooser checks cover an unlisted current filter and Plain Text matching Markdown and Python. |
| 117, 127 | Closed | The dialog walk toggles Icons and List through AT-SPI and sorts by an accessible column header. |
| 120, 123 | Closed | The window walk opens a file-list context menu with Shift+F10, verifies focus restoration after Escape, and uses Escape and Return in the conflict dialog. |
| 126 | Partial | Search exposes its live count and Stop, Keep Searching, and Close Search controls. Exercise a search long enough to stop and resume. |
| 131 | Closed | The dialog walk checks the current sidebar place and verifies that Trash becomes the sole selected place when opened. |
| 133 | Partial | Place rows are keyboard stops. Verify travel through the whole sidebar in both Tab directions, including the visual focus indicators. |
| 142, 143 | Partial | Jobs publish progress and Stop, and Trash publishes busy status. Verify both through running operations and count their events. |
| 144 | Closed | The dialog walk opens Preview with Space and closes its named dialog using the AT-SPI action. |
| 145, 146 | Partial | Worker and Agent New Chat controls and Worker Chat row labels are described. The window walk invokes the row's Actions menu. Exercise New Chat and live activity in both surfaces. |
| 147 | Partial | Attached reference chips expose Remove. The composer still needs the full Attach menu. |
| 148, 149 | Partial | Rendered steps and resolved file mentions expose their commands. Verify live expansion and file reveal in a complete Worker turn. |
| 159 | Blocked | GPUI supplies a platform scale factor and rem sizing. The native layout combines rems and explicit pixel dimensions. Whole-interface zoom needs a per-window layout and input coordinate scale, or shared scalable UI metrics across the fixed-size controls. |

## P3

| IDs | Status | Evidence or remaining work |
| --- | --- | --- |
| 063 | Partial | The chooser uses the released lockup artwork for light and dark. The visual comparison exercises light appearance. |
| 069, 070, 074–076, 084, 085 | Closed | The chooser walk checks titles and dimensions, Select Folder, disabled acceptance, Hidden files, the empty listing, and the SaveFiles names and returned URIs. |
| 072 | Partial | The chooser uses the preview app ID associated with its installed icon. Verify its icon in a real X11 and Wayland window switcher. |
| 081 | Closed | The chooser walk double-clicks another file through AT-SPI, observes the Save name change, and verifies the request stays open. |
| 083 | Closed | The chooser walk verifies initial focus and types over the selected Save name. |
| 088, 089, 090 | Closed | The portal integration test checks existing selection and SaveFile directory behavior. The chooser walk checks SaveFile's visible files and the disabled Parent folder action at root. |
| 092 | Partial | The chooser walk waits for the GPUI backend to exit and sends another request to a fresh process. Verify service activation after exit through a private portal installation. |
| 093, 094 | Closed | Real D-Bus tests cover the failure reply. A failing preference write and a failed ReloadConfig both restore prior preferences and owned activation files. |
| 128, 129 | Closed | The dialog walk changes the Trash sort, verifies the previous header clears its direction, and checks a regular file's displayed kind and fixed modification date in the row description. |
| 130 | Partial | Icon tiles set row and column indices in the projection. Verify the positions in the external AT-SPI tree. |
| 132 | Closed | The dialog walk finds Standard Folders, Connected Folders, Drives and Chats grouped under Sidebar. |
| 136–138 | Closed | The window walk checks disabled Back and Forward, the reference's search name, and opens a selected folder through the Path navigation group. |
| 150–153 | Partial | Transcript and composer semantics cover message text, model choices, Context details, and Send Message. Verify those paths with a populated live Chat and check the Unix adapter's expansion state. |
| 157 | Closed | The dialog walk enters Settings through the selected tab and finds the page's tab panel. |
| 158 | Partial | The dialog walk verifies that Limits reveals the existing labels and values. Verify expansion as an AT-SPI state. |
| 160 | Partial | Errors and notices use distinct roles. The Save walk sees the released invalid-name message as a notification. Verify event priority across file-window errors and notices. |
| 161 | Partial | The Go to Folder walk checks the focused combobox and named completions. The combobox sets the active descendant and expanded relationships in AccessKit. Reliable evidence for suggestion activation, keyboard announcements and AT-SPI expanded state remains open. |

## Final verification

The workspace all-target check passed. The complete desktop and platform
suites passed with 54 and 16 tests respectively, including the private
D-Bus integration cases. Cargo built and ran the complete window benchmark
test targets, which contain no Rust tests.

The desktop used for the final AT-SPI walks has SHA-256
`5a363fa2a57c7ddc4e29a100bf74feb761b44aed3d27f85ef54eeadfdd4b2cbb`.
All four journeys passed through the runner. The dialog walk checks that
Go to Folder, Version History, and the guided tour each hide the controls
behind them. An initial AT-SPI window export occasionally stalled in both
builds. The chooser keyboard walk passed on its third private session after
two initial exports stalled. The supplemental Rust
`accessibility_smoke` example could not start its private `org.a11y.Bus`
service on this machine. The Python walks start the registry directly.

### Caret idle

Two eight-second trials per variant and scenario used the window benchmark's
process-family CPU sampler, with AT-SPI enabled and the input caret changing
pixels. The baseline is the desktop immediately after merging
`codex/rust-rebuild`. The candidate includes caching and the other review
changes through `af7714e1`. The later X11 transient lookup change applies
to chooser requests with an X11 parent. The idle request has no parent.

| Application process-family CPU time | Baseline median | Candidate median |
| --- | ---: | ---: |
| File window Search | 975 ms | 945 ms |
| Chooser Save name | 650 ms | 830 ms |

Unchanged chooser paints skip semantic collection and publication. These
measurements cover the complete application process family and the combined
review changes.
[Measurements and executable hashes](caret-idle-review.json)

## Remaining architecture

Descriptions attach to rendered GPUI elements in the file, chooser and
Agent windows. The toolbar, sidebar, tabs, Search, path bar, Go to Folder,
Trash and Worker receipts own their descriptions. Settings and Customize
still have their own publishers. The legacy file-window projection still
supplies ordinary and Recents file rows, splitters, the guided tour, Version
History, parts of Info and History, parts of the Chat transcript and composer,
and the AmpleFile Agent history and Chat controls.
