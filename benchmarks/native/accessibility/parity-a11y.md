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
| 116 | Closed | The Drives walk invokes Mount and Eject through AT-SPI against a removable-volume fixture at the OS command boundary. It also verifies the Engine refuses Eject while a Worker on that volume runs. |
| 118 | Closed | The window walk reads HasPopup and Expanded from the Action button, opens the menu, traverses its items, and checks Collapsed and trigger focus after Escape. |
| 119 | Closed | The window and dialog walks verify first-item focus, arrow travel, independent checkboxes, radio choices, separators, submenu navigation and Escape focus restoration. |
| 121 | Closed | The window walk finds File, Edit, View, and Help, invokes File and Edit commands, and finds Minimize, Maximize, and Close. The 0.4.1 Linux menu template uses Help. |
| 122 | Closed | The window walk checks the named conflict dialog, default focus, and Apply to all checkbox, then invokes Keep Both and compares all four files. |
| 125 | Closed | The window walk enters a search, locates a result by role and name, selects it through AT-SPI, reads its measured size in Info, and opens the focused result with Return. |
| 139–141 | Closed | The window and dialog walks create a folder through its focused name field, exercise both Trash confirmations, and rename a Chat through its focused, prefilled title field. |

## P2

| IDs | Status | Evidence or remaining work |
| --- | --- | --- |
| FE-PANEL-078 | Partial | The visible Chat publishes a polite reply announcement when an observed turn settles successfully. Verify the emitted announcement count through a complete live turn. |
| 064–068 | Closed | The chooser walk checks columns and sorting, picks filter and option values, toggles a checkbox, and invokes Cancel then Replace. Cancel returns focus to File name and leaves the portal request pending. |
| 071 | Partial | The Xvfb probe verifies `WM_TRANSIENT_FOR` for both choices and observes the EWMH modal request after MapNotify only with `modal=true`. A window-manager run and Wayland modality remain open. GPUI exposes the Wayland surface, and the modal protocol needs its toplevel. |
| 073 | Closed | A private portal settings service changes from Light to Dark while the same chooser stays open. The chooser walk samples the sidebar before and after the change. |
| 077, 078, 080, 082 | Closed | The keyboard walk exercises Ctrl+H, Ctrl+L, Home, End, type-to-select, Space, Ctrl+A, Return, Ctrl+Return, and a file path beginning with `~`. |
| 079 | Closed | The keyboard walk Shift-clicks through AT-SPI from a named anchor to the last row and verifies every row in the range is selected. The selection tests verify the anchor across successive ranges. |
| 086, 087 | Closed | The backend and chooser checks cover an unlisted current filter and Plain Text matching Markdown and Python. |
| 117, 127 | Closed | The dialog walk toggles Icons and List through AT-SPI and sorts by an accessible column header. |
| 120, 123 | Closed | The window walk opens a file-list context menu with Shift+F10, verifies focus restoration after Escape, and uses Escape and Return in the conflict dialog. |
| 126 | Closed | The window walk receives a polite AT-SPI announcement during a real search and uses Stop and Keep Searching. It also receives the plain-folder search's error and uses Try Again to recover the same query. |
| 131 | Closed | The dialog walk checks the current sidebar place and verifies that Trash becomes the sole selected place when opened. |
| 133 | Closed | The dialog walk reaches the fixture’s sidebar controls with Tab and Shift+Tab from the file list, observes a painted focus ring, and opens Recents and Trash with Return and Space. |
| 142 | Closed | The window walk reads the progress text and numeric range, invokes Stop on a staged directory copy, and verifies the source and destination. |
| 143 | Closed | The dialog walk receives the polite Emptying the Trash announcement and verifies that the status clears after success. An item arriving after the confirmation opened is included in the Engine's execution-time snapshot. |
| 144 | Closed | The dialog walk opens Preview with Space and closes its named dialog using the AT-SPI action. |
| 145 | Closed | The window walk opens a saved Chat in each surface and invokes the Worker and Agent New Chat buttons through AT-SPI. |
| 146 | Closed | The request-work walk finds the running Chat by title, Connected Folder and Working, checks its selected state, and finds its Actions button. The window walk invokes the menu. |
| 147 | Partial | Chat drafts and sent messages expose named attachment lists. The Settings walk removes a draft chip and checks its saved state. The tagged release's Chat composer accepts drops and paste and displays removable chips. Its `ChatPanel.tsx` has no Attach menu, so the three requested menu commands remain unresolved. |
| 148 | Closed | The Settings walk holds a Pi fixture turn before its first tool event, reads Working, then checks the Busy Turn Steps group, the file-read action, and the recorded command disclosure before allowing the reply to finish. |
| 149 | Closed | The window walk finds the saved reply's file list, opens one file through its named button, and checks the exact path delivered to the desktop opener. |
| 159 | Blocked | GPUI supplies a platform scale factor and rem sizing. The native layout combines rems and explicit pixel dimensions. Whole-interface zoom needs a per-window layout and input coordinate scale, or shared scalable UI metrics across the fixed-size controls. |

## P3

| IDs | Status | Evidence or remaining work |
| --- | --- | --- |
| 063 | Closed | The chooser walk finds the AmpleFile image by name, checks its exact 130×24 extents, and compares its pixels in light and dark mode on the same window. |
| 069, 070, 074–076, 084, 085 | Closed | The chooser walk checks titles and dimensions, Select Folder, disabled acceptance, Hidden files, the empty listing, and the SaveFiles names and returned URIs. |
| 072 | Partial | The chooser publishes the preview app ID as both X11 class fields before its first map. The Xvfb probe intercepts that map and verifies both fields. The icon still needs verification in X11 and Wayland window switchers. |
| 081 | Closed | The chooser walk double-clicks another file through AT-SPI, observes the Save name change, and verifies the request stays open. |
| 083 | Closed | The chooser walk verifies initial focus, types over the selected Save name, and confirms that one Escape closes a Save request with the name selected. |
| 088, 089, 090 | Closed | The portal integration test checks existing selection and SaveFile directory behavior. The chooser walk checks SaveFile's visible files and the disabled Parent folder action at root. |
| 092 | Closed | A private D-Bus activation service receives a chooser request, observes its window, and confirms the process exits after cancellation. The next request activates a distinct process. |
| 093, 094 | Closed | Real D-Bus tests cover the failure reply. A failing preference write and a failed ReloadConfig both restore prior preferences and owned activation files. |
| 128, 129 | Closed | The dialog walk checks Trash sort, a regular file's displayed kind, and its fixed modification date. The window walk also scrolls a different file into position through AT-SPI and verifies that the selected file stays selected. |
| 130 | Closed | The dialog walk finds an icon tile through its grid row and checks its position and selection through AT-SPI. |
| 132 | Closed | The dialog walk finds Standard Folders, Connected Folders, Drives and Chats grouped under Sidebar. |
| 136–138 | Closed | The window walk checks disabled Back and Forward, the reference's search name, and opens a selected folder through the Path navigation group. |
| 150, 153 | Closed | The window walk reads Worker and Agent messages as paragraphs with their original wording and verifies the named Send Message button is disabled for an empty draft. |
| 151, 152 | Closed | The Settings walk checks the expanded Model button's relation to its listbox, named provider groups, selected default, checked reasoning radio, and the Context button's expansion and relation to its details dialog and Compact Chat. |
| 157 | Closed | The dialog walk enters Settings through the selected tab and finds the page's tab panel. |
| 158 | Closed | The dialog walk checks that Limits reports Expanded and Collapsed, and reads a limit value and the Continuations switch while open. |
| 160 | Closed | The window root publishes alerts and notices for the listing, Search, Trash, Recents and the Agent. The window and dialog walks verify the priority of the AT-SPI announcement events for a sidebar removal during Search and a failed Empty Trash request. Settings also verifies an inline alert and a distinct success status. |
| 161 | Closed | The Go to Folder walk checks autocomplete and expansion, the controlled listbox, the selected suggestion, and the AT-SPI active-descendant event from the path field to that suggestion after Down. |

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

## File-window descriptions

The window now collects the guided tour, Version History, Info details and
setup, History rows, Chat headings and child navigation, pictures,
references, model choices, Context details, Agent Chat history, and
notifications from the components that paint them. The former file-window
builder and its Version History action dispatcher were removed. Settings and
Customize are collected inside their file-window dialogs. Settings model
popovers paint separately and explicitly attach their detailed descriptions
to the originating tab panel.

Context menus, the Action menu, Settings dropdowns, Open With, the chooser
dropdowns, and Chat submenus use the same popup component. Its real focus
targets and AT-SPI actions share the painted menu items. The pinned Unix
adapter exports the checked state but omits AccessKit's popup and expanded
states. The Action button also has the description “Opens a menu.”
The adapter needs to map those properties to AT-SPI HasPopup, Expandable
and Expanded before the affected state findings can close.

The drive walk runs the complete native desktop and Engine in a private
mount namespace. Its three stand-ins check the actual lsblk, udisksctl,
and gio calls and report the resulting mount state. The walk invokes
Mount and Eject by role and name and verifies the displayed folder changes.
The host has no attached removable drive, so this exercises the software
path without issuing a command to a physical device.

## Settings3 evidence

The desktop SHA-256 for this pass is
`ab64858611fc60a44dce39527023bf84e0767eec1f5989231fd578352fe106ee`.
The workspace all-target check and all 71 desktop tests passed. The
AT-SPI runner used private sessions for the drive, window, dialogs,
chooser, chooser keys and Settings controls. Separate walks covered
domain controls, a delegated Worker request and the focused caret in
the file window and chooser. The runner retried intermittent initial
AT-SPI export stalls in fresh sessions.

Version History opens from the painted file context menu. The dialog walk
compares a CLI-created checkpoint, reads technical details, restores it,
and undoes the restore, checking the file contents. The window walk also
opens a saved Agent Chat through the Agent's own Chats search before
invoking New Chat. [Runner and prerequisites](README.md)

## Settings3 merge review

The integration at `5a3aecf6` merges `22f6c491`. The application menu
retains live View choices and Open Recent, Search retains stable result
identity and its keyboard handlers, the sidebar uses its cached index, and
Chat tab menus still load their summary asynchronously. All use the
component-owned popup renderer. The full desktop suite exercises the
release-derived item menu contract and the popup focus model.

The History panel's `Undo Restore` toast and Version History's `Undo`
button are exercised separately. The dialog walk compares the restored
and undone bytes for each.

The file-navigation journey passed, including the release-derived menus,
sidebar changes, cross-folder Search, file grouping and undo, and
permission-denied recovery. This workstation lacks the Openbox,
xdotool and Tesseract command-line executables. The journey ran in an
isolated Xvfb session using local adapters for the installed XTest and
Tesseract libraries.

## Settings4 checks

The window walk runs a long Search, receives its polite AT-SPI announcement,
uses **Stop** and **Keep Searching**, then verifies the resumed search
settles. It also starts a 12,000-file copy, reads the progress description
and numeric range from **File operations**, invokes **Stop: Copying**, and
checks the source and destination. The dialogs walk observes the polite
**Emptying the Trash…** announcement while the disposable Engine is held,
then checks that the reviewed items are removed and the busy status clears.

Settings participates in the same window tree and modal focus as other
dialogs. Its private walk checks retained Search data and Automation
pending labels. The chooser receives its live Light-to-Dark change from a
private portal `SettingChanged` signal. At Settings4, the pinned Unix adapter
omitted popup, expanded and combobox active-descendant state.

The Settings4 qualification build is
`814092e2fccc45b6e072ef0d394c0a9662dce2d24a89e99f97021c75ac8cce41`
(SHA-256). The workspace all-target check and the complete Core, Desktop,
and Platform suites passed. The desktop suite ran 82 tests.

The private runner passed the drive, window, dialog, chooser, chooser-key,
Settings, request-work, domain-control, and both caret journeys. The focus
traversal check first exposed that assigning Tab-stop behavior to the
element did not change the already tracked GPUI focus handle. The final
walk uses the fixed handles and tests keyboard activation in both the
Recents and Trash destinations.
