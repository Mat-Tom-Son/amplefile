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
| 121 | Closed | The window walk finds File, Edit, View, and Help, invokes File and Edit commands, and finds Minimize, Maximize, and Close. The 0.4.1 Linux menu template uses Help. |
| 122 | Closed | The window walk checks the named conflict dialog, default focus, and Apply to all checkbox, then invokes Keep Both and compares all four files. |
| 125 | Closed | The window walk enters a search, locates a result by role and name, selects it through AT-SPI, reads its measured size in Info, and opens the focused result with Return. |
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
| 072 | Partial | The chooser publishes the preview app ID as both X11 class fields before its first map. The Xvfb probe intercepts that map and verifies both fields. The icon still needs verification in X11 and Wayland window switchers. |
| 081 | Closed | The chooser walk double-clicks another file through AT-SPI, observes the Save name change, and verifies the request stays open. |
| 083 | Closed | The chooser walk verifies initial focus, types over the selected Save name, and confirms that one Escape closes a Save request with the name selected. |
| 088, 089, 090 | Closed | The portal integration test checks existing selection and SaveFile directory behavior. The chooser walk checks SaveFile's visible files and the disabled Parent folder action at root. |
| 092 | Partial | The chooser walk waits for the GPUI backend to exit and sends another request to a fresh process. Verify service activation after exit through a private portal installation. |
| 093, 094 | Closed | Real D-Bus tests cover the failure reply. A failing preference write and a failed ReloadConfig both restore prior preferences and owned activation files. |
| 128, 129 | Closed | The dialog walk checks Trash sort, a regular file's displayed kind, and its fixed modification date. The window walk also scrolls a different file into position through AT-SPI and verifies that the selected file stays selected. |
| 130 | Partial | Icon tiles set row and column indices in the projection. Verify the positions in the external AT-SPI tree. |
| 132 | Closed | The dialog walk finds Standard Folders, Connected Folders, Drives and Chats grouped under Sidebar. |
| 136–138 | Closed | The window walk checks disabled Back and Forward, the reference's search name, and opens a selected folder through the Path navigation group. |
| 150–153 | Partial | The window walk reads a rendered Worker message and edits the shared composer. Model choices, Context details, and Send Message have descriptions. Verify a live turn and the Unix adapter's expansion state. |
| 157 | Closed | The dialog walk enters Settings through the selected tab and finds the page's tab panel. |
| 158 | Partial | The dialog walk verifies that Limits reveals the existing labels and values. Verify expansion as an AT-SPI state. |
| 160 | Partial | Errors and notices use distinct roles. The Save walk sees the released invalid-name message as a notification. Verify event priority across file-window errors and notices. |
| 161 | Partial | The Go to Folder walk checks the focused combobox and named completions. The combobox sets the active descendant and expanded relationships in AccessKit. Reliable evidence for suggestion activation, keyboard announcements and AT-SPI expanded state remains open. |

## File-window integration verification

After merging the file-window lane at `717d7df1`, the workspace all-target
check passed. The complete desktop and platform suites passed with 60 and 18
tests respectively, including the desktop file-menu contract and the private
D-Bus integration cases.

The desktop used for the final AT-SPI walks has SHA-256
`d10858bdb70cf57efa26925ead3aaf950dc8018d07ab9526cb76eadb7b03da1a`.
All four journeys passed in one run of the private-session script. An earlier
run hit the intermittent initial AT-SPI window export stall. The final walks
cover the model-driven menus, Search scopes, the Worker transcript and
composer, the Info and History tabs, pane resizing, and ordinary and Recents
row selection. They also check that Go to Folder, Version History, and the
guided tour hide the controls behind their dialogs. The chooser keyboard
walk scrolls a file grid with 80 rows, checks the accessible focus at both
ends, and accepts the expected file. It also waits for a visible path caret
blink and clicks a painted row at its accessible bounds. That check failed
before the cached layout fix. The item menu walk verifies that Attach to
Chat and Add Files Here… are absent.

### Caret idle

The chooser Save-name journey uses the window benchmark's process-family CPU
sampler for eight seconds after checking AT-SPI focus and observing the caret
change pixels. Each build has two samples in each comparison. The baseline
varies with workstation load, so the runs start and end with the original
baseline executable.

| Run | Original baseline | Merged before caching | Candidate |
| --- | ---: | ---: | ---: |
| Previous review | 650 ms (640, 660) | — | 830 ms (840, 820) |
| Final reintegration | 775 ms (870, 680) | 855 ms (860, 850) | 590 ms (690, 490) |

The previous change suppressed unchanged AccessKit updates while GPUI still
recreated the sidebar, header and file grid for a caret repaint. The chooser
now reuses their GPUI layout, hitboxes and paint on caret-only frames.
Listing, focus and viewport changes can request a fresh semantic collection.
The final build also leaves the themed full-window fill to GPUI's root.
[Previous measurements](caret-idle-review.json) and
[reintegration measurements with executable hashes](caret-idle-reintegration.json).

## Panel and follow-up integration

Merge `2bffb915` includes `codex/rust-rebuild` at `b12523c7`. The four
AT-SPI walks passed on desktop SHA-256
`063a97b92b23be96121ec5b042c23eb790c12bf284894d208ecda500159c6d20`.
The file scroll check failed against the pre-fix build because the selected
row changed. The chooser walk intercepted the first X11 MapRequest, checked
both class fields and verified transient ownership and the post-map modal
request. It also verified a single Escape from the focused, selected Save
name.

The panel2 request-work journey passed through the pointer and AT-SPI.
The AT-SPI mode read a checklist row and result file and activated the work
disclosure, question choice, and Continue with Saved Results. The durable
request recorded one continuation. The structured question, single-choice,
recorded work steps, and folder-size variants also passed.

## Remaining architecture

Component-owned descriptions cover the toolbar, sidebar, menus, folder tabs,
Search, path bar, Go to Folder, ordinary and Recents file rows, Trash rows,
pane splitters, Worker receipts, Info and History tabs, folder-size measurement,
rendered Worker and Agent messages, live turn announcements, Work progress,
questions, native child steps, and the shared composer entry.

The [legacy file-window builder](../../../crates/amplefile-desktop/src/accessibility.rs)
still supplies these nodes and actions.

- The guided tour and its provider, sign-in and model controls.
- The Version History modal and its compare and restore controls, plus the
  shortcut for the selected file.
- Info content and controls for item details, setup, related files,
  Smart Search, suggested requests, and Automations. History content and
  controls for loading, restore, undo, and showing more.
- Chat headings, Back and child navigation, opening saved and generated
  pictures, attached-reference removal, and the model, reasoning, and
  Context popovers.
- The AmpleFile Agent's Chats history, search, draft, rename and delete
  controls, and load errors and retry.
- File-window errors and operation notices.

Settings and Customize have separate publishers. Open With still uses its
toolkit submenu. The incoming file-menu model defines New Folder with
Selection. The renderer skips that command until there is a host operation
to handle it.
