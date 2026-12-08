# Rust rebuild parity register

This register lists every known place where the Rust rebuild does not match the Linux prerelease **linux-0.4.1** (`a11465b3`). [BRIEF.md](BRIEF.md) defines the method, the severity levels and the slices. `register.json` is the machine-readable copy; the per-slice JSON files are the sources and are regenerated into both.

Audited 2026-12-08 against rebuild ffc0c1a0 dirty, by reading source only. Neither app was run.

## Summary

| Slice | P0 | P1 | P2 | P3 | Open |
| --- | ---: | ---: | ---: | ---: | ---: |
| FE-WIN | 0 | 1 | 15 | 39 | 55 |
| FE-PANEL | 0 | 2 | 2 | 20 | 24 |
| FE-SET | 0 | 1 | 10 | 12 | 23 |
| BE-ENG | 0 | 1 | 3 | 3 | 7 |
| BE-DOM | 0 | 0 | 3 | 21 | 24 |
| BE-PLAT | 0 | 1 | 10 | 13 | 24 |
| **All** | **0** | **6** | **43** | **108** | **157** |

Kinds: different 70, missing 54, rust-only 18, partial 15.

**Progress:** 670 closed, 27 blocked and 4 withdrawn as invalid; see [Closed and blocked](#closed-and-blocked).

15 findings are deferred by an owner decision; see [Deferred](#deferred).

37 cross-slice duplicates are folded into their canonical finding and kept in `register.json` with status `duplicate`.

## P1: used in 0.4.1, missing or different

| ID | Area | Kind | Finding | 0.4.1 | Rebuild | Closed when |
| --- | --- | --- | --- | --- | --- | --- |
| FE-WIN-014 | Sidebar | missing | Eject does not refuse while a Connected Folder on the drive has unfinished work | While a Connected Folder on any part of the disk has unfinished work, the host refuses before anything changes, naming the drive, the Connected Folder and its drive. | The window calls amplefile_platform::eject_drive directly from a background task; no host or work check is made. | With a Worker turn running in a Connected Folder on a USB drive, Eject is refused with a reason naming both. |
| FE-PANEL-001 | AmpleFile Agent | different | The AmpleFile Agent opens as an ordinary 510×720 titled window, not a popover | A frameless, non-resizable 400×560 popover that skips the taskbar, stays on top, and on Linux is placed inside the requesting window's top-right corner under the title bar, at the tray icon, or at the pointer on X11. | A decorated, resizable window titled 'AmpleFile Agent', 510×720 (minimum 340×340), centered on screen or on the tray click point; it shows in the taskbar and is not always on top. | Opening the Agent shows a frameless 400×560 surface anchored to the window corner or tray, absent from the taskbar. |
| FE-PANEL-015 | AmpleFile Agent | missing | Dropping files, folders or links on the Agent surface is disabled | Dragging over the popover shows 'Drop to Add — Files, folders, or links'; drops stage inert reference chips and focus the composer. | The composer drop target is wired only when not in the Agent window (`.when(!self.agent, …)`). | Dropping a file on the Agent surface stages a reference chip and shows the drop overlay. |
| FE-SET-118 | Accessibility — Toolbar | missing | Toolbar Action (⋯) menu button is not exposed | The toolbar's Action button has aria-label 'Action' and aria-haspopup='menu'; it is the route to Customize, Organize, Skills & Extensions…, Disconnect… and Settings…. | The '⋯' Actions dropdown button exists visually but has no Target or node in the window tree, so its commands (Open, Terminal, Organize, New Folder…, New File…, Paste, Refresh, Show Hidden Files) are unreachable for a screen-reader user. | The AT-SPI tree has an 'Action' button with a has-popup menu, and activating it exposes the menu's items. |
| BE-ENG-006 | Install and setup | different | Pi and GitHub Copilot need Node and npm installed on the computer | The Engine ships its own Node and npm. Pi is installed with the Engine's npm into engine/tools/pi, Copilot through the Engine's ACP registry preparation, and both run on the Engine's Node. The terminal sign-in runs a JavaScript bin with the Engine's Node as well. | The rebuild bundles no Node. Installing Pi or Copilot fails with 'This vendor's package requires npm on this computer.' when npm is not on PATH, and both JavaScript harnesses need a system node to run. | On a computer with no Node or npm, Install for Pi and for GitHub Copilot in Settings → AI Models succeeds and a Chat runs on each. |
| BE-PLAT-090 | Portal | different | File picker portal service points into the AppImage mount | Enabling the picker from an AppImage first copies the picker bundle to $XDG_DATA_HOME/amplefile/file-picker/<digest> so the service keeps working after the image exits. | The portal service file's Exec is current_exe() --file-picker-portal; from an AppImage that is the temporary mount path, so other apps' Open dialogs fail once AmpleFile has quit. | With the AppImage closed, a portal-using app's Open dialog shows the AmpleFile picker. |

## P2: partial, secondary paths, edge cases

| ID | Area | Kind | Finding | 0.4.1 | Rebuild | Closed when |
| --- | --- | --- | --- | --- | --- | --- |
| FE-WIN-009 | Sidebar | missing | Nested Connected Folders have no caret to show or hide them | A caret in the left gutter (or the arrow keys) shows and hides the Connected Folders inside; the sidebar remembers which are open and opening a nested folder opens its parents. | Every Connected Folder row is always shown; no caret, collapse state or remembered disclosure. | A parent row has a caret that hides its nested rows, survives relaunch, and reopens when a nested folder is visited. |
| FE-WIN-010 | Sidebar | missing | Connected Folder rows have no activity dot | A Connected Folder's dot pulses while its Worker runs and turns green when a Chat has an unread reply; a closed parent shows its nested folders' activity. | place() draws the folder glyph and name only. | A running Worker makes its folder's sidebar row pulse; an unread reply shows a green dot. |
| FE-WIN-013 | Sidebar | different | Eject unmounts one filesystem instead of ejecting the disk | Eject uses gio mount -e (or udisksctl) and takes the whole disk, so everything else mounted from it leaves too; with neither tool the window says so. | eject_drive runs udisksctl unmount on the selected block device only. | Ejecting one partition of a two-partition USB stick removes both rows and the device can be unplugged safely. |
| FE-WIN-015 | Sidebar | different | Drive list is polled on demand instead of following device events | The host refreshes its lsblk inventory on udevadm monitor block events and findmnt --poll mount changes, with directory watches and a slow check as fallback, so a drive coming or going updates the list on its own. | refresh_drives re-runs lsblk only when called and at most every 15 s; no udev or mount monitor. | Plugging in a USB stick adds its row within a second without any window interaction. |
| FE-WIN-017 | Sidebar | partial | Sidebar Chats lack the New Reply status and icon badges | Chat rows show Question, New Reply or Working in color with a badge at the icon's lower right, ordered by status group. | Rows prefix the caption with "Question · " or "Working · "; no New Reply state and no badge. | A Chat with an unread reply shows New Reply and a badge, and rows group Question, New Reply, Working. |
| FE-WIN-020 | Sidebar | missing | No AI agent app update rows in the sidebar foot | One row per installed AI agent app with an available update (Update Claude Code) runs the update in place, shows progress and Try Again, and can be hidden per version; checked shortly after launch and every 30 minutes. | The sidebar foot holds only the Settings row. | With an outdated agent app installed, an Update row appears above Settings and runs the update. |
| FE-WIN-030 | File list | missing | No selection rectangle | Dragging from empty space (or outside a list row's icon and name) draws a rectangle that selects what it touches, with Shift/Ctrl adding and edge autoscroll. | No marquee selection exists; dragging a row starts an item drag. | Dragging across empty space in icon view selects the tiles it crosses. |
| FE-WIN-035 | Menus | missing | No New Folder with Selection | A multi-item menu offers New Folder with Selection (N Items), moving the items into a new folder. | No action or menu item exists. | Selecting three files and choosing New Folder with Selection puts them in a new folder. |
| FE-WIN-060 | Recents | different | Enter in Recents starts a rename instead of opening | In Recents Return opens the selected file and Ctrl+Up shows it in its folder. | Enter is bound to RenameFile in the Files context, Recents included. | Pressing Enter on a Recents row opens the file. |
| FE-WIN-061 | File list | different | Window messages are a caption line, not notice cards | One notice card for everything: an icon for its kind, the words, one action, and Close, stacked over the list; errors stay longer with a red edge. | Errors and operation notices render as one red caption under the list with no Close or action (Trash's Show aside). | A failed paste shows a dismissible card with an icon and Close. |
| FE-WIN-100 | Search | missing | Search never pauses at 10,000 matches | A search pauses after 10,000 matches with Keep Searching, so a runaway search never fills memory. | The page loop runs until the cursor ends or Stop is pressed. | A search for "e" in a large tree pauses at 10,000 with Keep Searching. |
| FE-WIN-103 | Search | missing | No ask-the-Worker row at the end of results | Where a Worker exists, the last row asks the Worker to find it by what the person remembers; Return with nothing chosen does the same. | No such row. | A Connected Folder search ends with a row that sends the query to the Worker. |
| FE-WIN-105 | Search | missing | Recents cannot be searched | Recents and Trash have search; their results use a fixed list view. | toggle_search returns immediately in Recents and the Recents toolbar has no Search button. | Ctrl+F in Recents filters the recent files by name. |
| FE-WIN-111 | Clipboard | missing | Cut items are not drawn dimmed | Cut items stay where they are, drawn dimmed in every window, until pasted or cancelled. | Rows draw normally after Ctrl+X. | After Ctrl+X the cut rows are dimmed in every window showing them. |
| FE-WIN-114 | Preview | different | PDF Preview depends on Poppler and pages through images | PDFs up to 200 MB open in the built-in PDF viewer inside the window, with no extra program. | Each page is rendered by spawning pdftoppm (poppler-utils is only Recommends); without it Preview says it needs Poppler; Previous/Next Page buttons. | Space on a PDF previews it on a system without poppler-utils, scrollable across pages. |
| FE-PANEL-072 | Transcript | missing | Chat error has no Dismiss or Try Again | web-local/src/components/chat/ChatNotice.tsx:6-7; ChatPanel.tsx:1277-1279 | crates/amplefile-desktop/src/views.rs:1759-1761 static red caption | A Chat error can be dismissed and a transient one retried |
| FE-PANEL-107 | Customize | missing | Smart Search in Customize has no status, Pause/Resume or Details | Shows the phase with Pause, Resume or Try Again; a progress bar with 'N of M' and time left; and Details with the searchable count, files needing attention (with reasons, Show Files, paging 50 at a time) and Technical Details. | Only the two switches, 'Smart Search for This Folder' and 'Read Text in Pictures and Scans' (crates/amplefile-desktop/src/customize.rs:118-169) | Customize → Smart Search shows the phase, Pause/Resume, progress and Details |
| FE-SET-017 | Settings — Computer Control | missing | Computer Control on Linux lacks the screen-sharing guidance text | Wayland sharing section explains state: 'Share your screen with a Chat.' / 'Shared with all Chats and the AmpleFile Agent.', 'Choose Allow interaction to enable clicks and typing.', 'Full control is off. Share again with Allow interaction.', '{Worker\|AmpleFile Agent} is using your screen.', 'Choose a screen in the Linux dialog.', 'Stopping sharing…', and on niri the explanation that locking the screen ends access. | Shows a readiness title, 'Check Linux accessibility in this desktop session.' or the host detail, and Share Screen… / Stop Sharing buttons; none of the per-state guidance. | Each sharing state shows the same guidance sentence as 0.4.1. |
| FE-SET-021 | Settings — Search | partial | Settings → Search collapses index phases to five summaries | Phase text includes 'Paused to Save Battery', 'Waiting for This Folder to Finish Another Task', 'Waiting for Another Folder to Finish', 'Checking for Changes', 'Reading Chats', 'Waiting to Start', 'Search Couldn’t Open', 'Reopen AmpleFile to Read the Remaining Files', 'Some Files Are Waiting', 'Folder Changes Couldn’t Be Watched', 'Search Is Up to Date'. | summary() returns only 'Paused', 'Getting Ready for Smart Search', 'Reading Files', 'Some Files Need Attention' or 'Up to Date'. | Each 0.4.1 phase shows its own wording in Settings → Search. |
| FE-SET-037 | Settings — File Manager | partial | File Manager rows omit the waiting, elsewhere and give-back states | Show Files states: 'AmpleFile is answering. Turning this off gives them back to {other}.', 'Another file manager is answering for now. AmpleFile takes over when it closes.', 'Set up for another copy of AmpleFile. Turn this on to use this copy.' (warning), 'Off: {other} shows them.'; Open Folders unavailable disables the button with 'This desktop doesn't let AmpleFile change how folders open.' | Show Files detail passes through the host's state string; Open Folders never disables; no warning tone. | Each Show Files / Open Folders state shows the 0.4.1 sentence and unavailable disables the button. |
| FE-SET-071 | File chooser | missing | The portal 'modal' option is ignored | The chooser window is modal unless the request passes modal=false (default true). | The option is never read; the window is an ordinary top-level window whatever the request asks. | A request with modal=true produces a modal chooser over its parent, and modal=false a non-modal one. |
| FE-SET-126 | Accessibility — Search | missing | Search Stop, Keep Searching, Close Search and the match count are not exposed or announced | While search runs or after it stops short, a role=status note states progress with a Stop or Keep Searching button; errors use role=alert with Try Again; the field has a labelled 'Clear search' button. | Stop, Keep Searching and Close Search buttons and the 'N matches' line are rendered but have no Target or status node in the tree; progress is never announced. | During a long search Orca announces the search status, the Stop button is reachable through AT-SPI, and after stopping a Keep Searching button appears in the tree. |
| FE-SET-133 | Accessibility — Keyboard | missing | Sidebar rows cannot be reached with the Tab key | Every sidebar destination, drive, Chat row and Add/Eject control is a native button and is in the Tab order. | Sidebar rows (Recents, Trash, folders, drives, Eject) are divs with ids and on_click only; none tracks a focus handle or sets tab_index, so keyboard users cannot move through the sidebar. | From the file list, Tab/Shift+Tab reaches each sidebar item with a visible focus ring, and Return or Space opens it. |
| FE-SET-142 | Accessibility — File jobs | missing | File jobs tray progress and Stop are not exposed or announced | The tray is a region labelled 'File operations'; each job is a progressbar with aria-valuetext, min and max, and a 'Stop: <job>' button. | FileJobs renders a text line per job ('Copying · 3 of 10 items · …') and a Stop button, but nothing about running jobs is published to the window tree. | During a long copy, the tree shows a progress node with its value text and a 'Stop' button naming the job, and Stop works through AT-SPI. |
| FE-SET-143 | Accessibility — Trash | missing | Trash busy progress (Putting Back, Emptying) is not announced | While a Trash action runs, a role=status aria-live='polite' line states what is happening; loading and load errors use status and alert. | When trash.busy is set the action buttons are silently omitted from the tree; no status text is published. | Emptying the Trash publishes a polite live status that Orca reads, and it clears when done. |
| FE-SET-147 | Accessibility — Chat composer | missing | Composer attachments (Attach menu and attached chips) are not exposed | Attached items are a list labelled 'Attached files' (Agent: 'Attachments') with removable chips; sent messages list 'Attached files'; the drop overlay is a polite live status. | The attachment menu (Attach Files or Folders…, Attach Selection, Attach Link…) and the attached references in the composer are not in the tree; only the Info-tab 'Remove <name>' for the first reference is published. | In a Chat, the tree exposes the Attach button, its menu items and a list of attached items each with a Remove action. |
| FE-SET-148 | Accessibility — Chat transcript | missing | Turn steps, working state and tool activity are skipped in the transcript tree | Each turn has a 'Turn Steps' section with an aria-expanded summary and expandable step lines; work progress is a section with aria-busy and a labelled checklist; captured edits are labelled; continuation notes use role=note. | Only Prompt, Reply, Error and Portable lines become nodes; Working and Tool lines hit '_ => continue', so a screen-reader user cannot tell a turn is running or what the Worker did. | During a turn the tree shows a working or busy indicator and each tool step as a readable line that can be expanded. |
| BE-ENG-024 | Worker tool catalog | missing | amplefile_engine_background_wait is missing | The Engine's Chat tools include amplefile_engine_background_wait alongside orchestrator_capabilities, delegate_task, task_status, task_cancel, amplefile_engine_thread_read/send/wait, amplefile_engine_pending_request, tool_search and tool_call. | The catalog has every other Engine tool but not amplefile_engine_background_wait. | tools/list for a Worker turn includes amplefile_engine_background_wait and it waits on the turn's background work. |
| BE-ENG-029 | Instructions and context | missing | Workers are not taught to save lasting preferences to Worker instructions | 'Remember what lasts': when the person states a lasting preference, the Worker saves one line with 'connected-folders worker instructions --append' and says what it saved. | No such guidance, so Workers do not grow their own Worker instructions. | After 'from now on use metric units', a Worker appends that line to its Worker instructions. |
| BE-ENG-073 | Computer Control | different | Timeouts and interruption no longer isolate or describe uncertain native effects | AT-SPI and X11 work runs in a separate verified linux-bridge process: the source.json digest and protocol v4 are checked, with 'The Linux Computer Control helper changed. Reinstall AmpleFile.' on mismatch. Commands have 15 s, 33 s for look, and a text-length-scaled limit for typing. On timeout or abort the helper is killed and the result says 'timed out; its external effects are uncertain'. A helper restart invalidates old refs. | The work runs in-process on a 2-thread runtime. There is one overall budget of 35 s (100 s for act_ui and wait_for), and expiry says only 'Computer Control timed out.' Synchronous X11 work is not terminated, and the timeout gives no warning that effects are uncertain. | A timed-out act_ui reports that its effects are uncertain and that the model should observe again, and hung native work cannot block later calls. |
| BE-DOM-012 | Connected Folder registry | different | Linked roots are stored as realpaths instead of the path as written, so ids, state keys and names differ through symlinked ancestors | ensureSafeConnectedFolderRoot uses resolve(), the lexical absolute path, and refuses only a root that is itself a link. The stored root, the path-derived space-<hash> id, the state/connected-folders/<basename>-<hash> key and the default name (basename) all come from the path as chosen. | connect_with_identity registers fs::canonicalize(folder). For /home/u/link/Project with link pointing to /data, the root, the minted id, the state key and the name come from /data/Project. A 0.4.1 registration at the written path is not matched; its id is found through the manifest with the old root still present, and Connect fails with 'This Connected Folder identity is already registered to another folder.' Registry::context also compares an uncanonicalized cwd against canonical roots. | Reconnecting a 0.4.1 Connected Folder chosen through a symlinked ancestor returns its existing registration. |
| BE-DOM-041 | Act ledger and receipts | different | Moves between places get one receipt for the whole transfer instead of one per leaving item | Each item leaving a Connected Folder is journaled as its own `files.delete` (main-window) and each plain original leaving for a Connected Folder as its own `files.move`; a refusal or failed removal is that item's error receipt. A move between two plain folders is not journaled. | The whole window transfer is one `files.move` or `files.copy` receipt; each replaced or departing item is recorded under that same receipt id. | Moving three files out of a Connected Folder leaves three files.delete receipts, and an item that could not leave has its own error receipt. |
| BE-DOM-044 | Exclusive rename | different | No-replace renames fail on drives without RENAME_NOREPLACE instead of claiming the name first | On Linux renameWithoutReplacing reserves the destination with an exclusive empty file or directory and then renames over that claim, so it works on any filesystem that supports rename. | Every placement uses renameat2(RENAME_NOREPLACE); only EXDEV falls back to a copy, so a filesystem that answers EINVAL (some network and FUSE mounts) fails the rename, move, Trash move or placement outright. | Renaming and moving within a mount that lacks RENAME_NOREPLACE succeeds without replacing an existing name. |
| BE-PLAT-073 | Act token | different | Act requests have no freshness window or queue refusal | A request older than 5 minutes, or more than 60 s in the future, is refused ("CLI request expired before AmpleFile could process it."). An act that reaches the front of the serial queue after the window is refused without running. Answers are cleaned after 24 h. | Each connection is dispatched as soon as it is accepted. Socket I/O times out after 15 s on the host. The client read timeout is 120 s, after which the CLI gives up while the act may still run. There is no age check and no serial queue. | Behaviour for slow or stale act requests is specified and matches the reference's at-most-once, no-late-landing guarantee. |
| BE-PLAT-080 | Quit and lifetime | missing | No graceful quit on logout, shutdown or SIGTERM | Linux powerMonitor 'shutdown' runs app.quit(), so session end goes through the quit coordinator: window placements saved, act authority revoked, engine and API drained, act-token removed. | Neither the desktop nor the Engine installs a SIGTERM/SIGINT handler or listens for logind PrepareForShutdown; the session manager's SIGTERM kills both, skipping before_quit (tab save) and the Engine's orderly shutdown and token cleanup. | Logging out with a window open and a turn running leaves the same saved tabs and settled records as choosing Quit. |
| BE-PLAT-089 | FileManager1 | different | FileManager1 service file points into the AppImage's temporary mount | The launch command written into the service file is the AppImage file itself ($APPIMAGE) when running from an AppImage, since its mount ends with the process. | LinuxFileManager is opened with current_exe(), canonicalized, and that path becomes Exec=; from an AppImage it is the /tmp/.mount_* path, so bus activation fails after the image exits. | Turning on Show Files from Other Apps in the AppImage writes Exec= the stable image path and works after the app quits. |
| BE-PLAT-097 | Packaging | missing | No SHA256SUMS, build record, release source record or source archive | The build writes out/linux/linux-build.json and SHA256SUMS. A release folder adds the source tarball and release-source.json (schema amplefile.linux-preview-source.v1), with SHA256SUMS over all six files after signing. | local_rpm and local_linux_package print only the artifact path. Provenance exists only as the bundle's internal manifest.json. | A rebuild release folder carries checksums and a source-bound build record equivalent to the reference's. |
| BE-PLAT-098 | Packaging | missing | Third-party license notices for bundled binaries are not shipped | The package ships THIRD-PARTY-LICENSES.txt beside the CLI and each native helper, plus the Engine's THIRD_PARTY_LICENSES.md, the Electron/Chromium licenses and the index-model licenses. | The payload adds only the project LICENSE and the index-model licenses. The statically linked Rust crates in amplefile-desktop, amplefile-engine, amplefile, amplefile-wayland and the reader/index workers have no notices file. | Each shipped binary has its third-party license notices in the package. |
| BE-PLAT-099 | Packaging | partial | DEB has no amplefile command script, no libsecret and no keyring recommendation | The DEB runs the same after-install/after-remove scripts (/usr/bin/amplefile, never clobbering), declares the full depends list including libsecret-1-0, xdg-desktop-portal and the t64 alternatives, and recommends gnome-keyring. | The DEB carries only DEBIAN/control (dpkg-shlibdeps output plus five names), with no maintainer scripts, so the only command is /usr/bin/amplefile-native. | The DEB installs `amplefile` safely and declares the dependencies and recommendations that the RPM does. |
| BE-PLAT-101 | Updates | missing | No restart confirmation that names the work a restart would stop | "Restart AmpleFile to Update?" says that the system's software updates already installed the version and names any running Worker Chat or AmpleFile Agent turn that would stop. It uses a danger tone while work runs and the confirm label "Restart". | There is no update restart path, so there is no confirmation. | Accepting an installed update shows a confirmation listing running work before the restart. |
| BE-PLAT-134 | Tests | partial | Quit and Engine-lifetime coordination have no unit tests | quit-coordinator, desktop-headless-quit and desktop-quit-services test quit ordering, update-restart preparation and service shutdown. | desktop_lifetime.rs (lease, retire-if-idle, crash drain) has no #[test]. The lifetime evidence lives in a benchmark README. | cargo tests cover desktop exit with idle and busy Engines, and reattachment. |
| BE-PLAT-135 | Tests | missing | Packaging has no tests or package verifier | linux-packaging (7) and linux-package-repository (13) test the builder config, scripts, enrolment and signing refusals. scripts/verify-linux-packages.mjs extracts the DEB/RPM/AppImage and checks contents, the desktop entry, icons, dependencies, the keyring recommendation, scriptlets and the repository entry. A container proof runs the whole repository lane. | local_rpm, local_linux_package and the spec have no tests. The only check is desktop-file-validate during staging, and no script inspects a built RPM, DEB or AppImage. | A verifier checks each built rebuild package's files, dependencies and scripts. |
| BE-PLAT-136 | Tests | missing | Secret storage has no tests | desktop-secure-credentials (4) and linux-password-store (4) cover refusing the plaintext backend, password-store selection per desktop and credential round trips. | crates/amplefile-engine/src/image_keyring.rs (235 lines, libsecret through dlopen) has no #[test]. | Tests cover a missing libsecret, a locked keyring and a save and read round trip on a private Secret Service. |

## P3: wording, layout, cosmetic

| ID | Area | Kind | Finding | 0.4.1 | Rebuild | Closed when |
| --- | --- | --- | --- | --- | --- | --- |
| FE-WIN-011 | Sidebar | missing | Drive rows show no free and total space on hover | Hovering a drive shows its free and total space. | Drive rows have no tooltip except the Eject button's. | Hovering a drive row shows its free and total space. |
| FE-WIN-012 | Sidebar | missing | Drive rows have no Open in New Tab menu | The Recents, Trash and drive sidebar menus offer Open in New Tab. | Drive rows have no context menu (Recents and Trash do). | Right-clicking a mounted drive offers Open in New Tab. |
| FE-WIN-016 | Sidebar | different | Ejecting the drive shown goes to home instead of where the window opened | Ejecting the drive shown goes back to where the window opened. | After eject the view goes to $HOME. | Ejecting the drive shown returns the tab to the window's starting folder. |
| FE-WIN-023 | Toolbar | different | Action menu shows for every folder, not only Connected Folders | The toolbar's Action button shows for a Connected Folder. | The ⋯ button is drawn in every folder view. | In a Standard Folder the toolbar has no Action button, or the difference is accepted. |
| FE-WIN-024 | Toolbar | rust-only | Action menu carries file commands 0.4.1 keeps elsewhere | The Action menu holds only the Connected Folder's own commands. | It adds Open, Open in New Tab/Window, Show in System File Manager, Open Terminal Here, Copy Path, New Folder…, New File…, Paste, Refresh and Show Hidden Files. | Action menu content matches 0.4.1, or the extra items are accepted. |
| FE-WIN-025 | Toolbar | rust-only | Toolbar has a Refresh button 0.4.1 does not | The toolbar is Back/Forward, title, Icons/List, Action, Browser, Search and the panel button; refreshing lives in menus. | A Refresh button sits between Action and Search. | Toolbar controls match 0.4.1, or the extra button is accepted. |
| FE-WIN-027 | File list | different | Icon names truncate to one line and never expand when selected | Icon view wraps names to two lines and expands a selected name in full. | Each tile shows one truncated line, selected or not. | A long name wraps to two lines and shows in full when its tile is selected. |
| FE-WIN-050 | File list | missing | Ctrl-double-click and middle-click on a folder row do not open a tab | Ctrl-double-click a folder opens it in a new front tab; a middle click opens a tab behind. | Row clicks only select and double-click navigates in place. | Ctrl-double-clicking a folder opens it in a new tab. |
| FE-WIN-052 | File list | different | Link rows have no arrow badge and Kind just says Link | A link has a small arrow on its icon and its Kind is Link to Folder, Link to PDF document or Broken Link. | The glyph is a plain file or folder and kind_label returns "Link". | A link row shows an arrow badge and Kind "Link to Folder". |
| FE-WIN-054 | File list | missing | Hidden items are not dimmed | Hidden items appear dimmed while Show Hidden Files is on. | Rows draw hidden items like any other. | A dotfile row is drawn at reduced opacity. |
| FE-WIN-055 | Menus | missing | Show Hidden Files menu item has no check mark | View → Show Hidden Files shows a check mark that follows the setting. | A plain MenuItem::action with no checked state. | The View menu shows a check beside Show Hidden Files when on. |
| FE-WIN-056 | File list | different | Folders list without the 200,000-item cap and note | A folder lists up to 200,000 items; more shows 200,000 with "Some items are not shown…". | list_folder reads every entry with no limit or note. | A 250,000-item folder shows 200,000 rows and the note, or the unbounded listing is accepted. |
| FE-WIN-059 | Recents | different | Empty Recents says This folder is empty | Empty Recents says "Nothing has changed in the last 30 days.". | The generic empty-folder caption is shown. | Empty Recents shows the 30-day wording. |
| FE-WIN-062 | File list | missing | Measured folder sizes are not shown in the list's Size column | A folder measured this session shows its size in Size, and sorting by Size uses it (≥ for partial). | Folders always show "–" in Size. | After Calculate Size, the folder's row shows that size. |
| FE-WIN-063 | File list | different | Unset folders do not inherit the last view choice | A folder never set shows the last view and sort chosen anywhere. | A folder with no saved view falls back to FolderView::default(). | After switching one folder to Icons, a never-visited folder opens in Icons. |
| FE-WIN-064 | File list | different | Per-folder view memory is unbounded | The window keeps a few hundred folders' views and forgets the least recently set first. | One file per folder under native-window/views with no pruning. | Old view files are pruned past a fixed count. |
| FE-WIN-067 | Folder tabs | missing | Tabs cannot be reordered by dragging | Tabs reorder by dragging within their window. | No drag handling on the strip. | Dragging a tab past its neighbour swaps them. |
| FE-WIN-069 | Folder tabs | missing | Same-named tabs are not told apart and have no path tooltip | Two tabs on different folders of the same name add folders above (Notes — Lab); the full path is the tooltip. | Titles are the bare place name with no tooltip. | Tabs for ~/Lab/Notes and ~/Work/Notes read Notes — Lab and Notes — Work. |
| FE-WIN-070 | Folder tabs | missing | Tab strip has no keyboard navigation | With the strip focused, Left and Right select adjacent tabs and Home and End the first and last. | Tabs are not focusable and take no keys. | Tab focus reaches the strip and arrow keys switch tabs. |
| FE-WIN-072 | Folder tabs | rust-only | New Tab silently does nothing past 64 tabs | No tab limit. | open and open_special return without effect or message at 64 tabs. | The limit is removed or the window says why no tab opened. |
| FE-WIN-074 | Windows | missing | New windows are not offset from the front window | A new window opens a step down and to the right of the front one, never exactly on top. | A new SavedWindow has no bounds and gets the default placement. | Two Ctrl+N windows open visibly offset. |
| FE-WIN-075 | Windows | different | Window title names every place instead of only Connected Folders | The window is titled by the Connected Folder it shows; for a plain folder, the computer, Trash or Recents it is titled AmpleFile. | Title is "<place name> — AmpleFile" for every place. | A window on ~/Downloads is titled AmpleFile. |
| FE-WIN-083 | Menus | missing | No zoom or full-screen commands | View offers Actual Size, Zoom In, Zoom Out and Toggle Full Screen. | Not present. | View offers zoom and full screen. |
| FE-WIN-089 | Keyboard | rust-only | Delete key moves items to the Trash on Linux | Ctrl+Backspace deletes; Delete is used only in the Trash view. | Delete is bound to TrashFiles in the Files context on Linux. | Accepted as intended or unbound. |
| FE-WIN-090 | Keyboard | different | Esc cancels the Cut even with a selection | Esc clears the selection; with nothing selected, in a folder showing a cut item, it cancels the Cut. | ClearSelection clears the selection and cancels the Cut in one press. | With items selected, Esc only deselects; a second Esc cancels the Cut. |
| FE-WIN-091 | Keyboard | rust-only | Ctrl+L focuses the message box | Ctrl+L is used only inside the Browser pane (address field). | Ctrl+L focuses the Worker message box. | Accepted as intended or unbound. |
| FE-WIN-092 | Keyboard | rust-only | Alt+arrows and F2 are extra navigation and rename keys | Back/Forward are Ctrl+[ and Ctrl+]; Enter renames. | Alt+Left/Right/Up and F2 are also bound. | Accepted as intended (and listed in Shortcut Keys) or unbound. |
| FE-WIN-093 | Search | different | Search count is not pluralized | Counts read "1 item" / "240 found". | Path bar shows "{n} results" and the search header "{n} matches", so one hit reads "1 results" / "1 matches". | One hit reads "1 result". |
| FE-WIN-094 | Search | different | Path bar does not count search progress | While searching the path bar reads "Searching… 240 found"; stopped or paused it reads "240+ items". | The trail shows "Searching “place”" and the status "{n} results" with no running or plus form. | The path bar shows "Searching… N found" while running and "N+ items" when stopped. |
| FE-WIN-097 | Search | different | Best Matches are dropped when Stop is pressed | Best Matches belong to the query and stay after Stop and through Keep Searching. | rank_search discards its result if the search was stopped before it arrived. | Pressing Stop during a search still shows Best Matches when they arrive. |
| FE-WIN-098 | Search | different | Search results have no columns | Results show Name, Match and Connected Folder columns; plain-folder search has a Where column. | Each result is a two-line row (title and detail). | Search results show the named columns. |
| FE-WIN-099 | Search | different | Name and text matches interleave page by page | Name matches come first, then text matches; a file whose text matched first moves into the name matches when its name is found. | Each page appends its names, then its file text, then Chats, so later name matches land below earlier text matches; no de-duplication. | All name matches list above all text matches across pages. |
| FE-WIN-104 | Search | missing | No note sending nested Connected Folders to their own search | In a plain folder, Connected Folders inside are left to their own search and the results say so with Search All Connected Folders. | No such note. | Searching ~/ with a Connected Folder inside shows the note and button. |
| FE-WIN-106 | Search | different | No-match search shows 0 matches instead of a sentence | A finished search with nothing found says No names or text match “query”. | Shows "0 matches". | An empty result shows the sentence. |
| FE-WIN-107 | Search | rust-only | Plain Connected Folder search lists Chats | Ordinary results list name and text matches; Chats appear only among Best Matches. | Each page's chat matches are appended as "Chat · …" rows and the placeholder reads Search Files and Chats. | Accepted as intended or limited to Best Matches. |
| FE-WIN-109 | Trash | missing | Trash does not say which drives' Trash could not be checked | The list (and an empty result) names drives whose Trash could not be checked, with Try Again. | No unavailable-drive note in the Trash view. | With an unreadable drive Trash, the view names it and offers Try Again. |
| FE-WIN-112 | File jobs | different | Operations strip flashes for quick operations | A copy, move, paste, drop, Duplicate, Compress or Extract shows in the operations area only when it takes more than a moment. | A strip row is inserted as soon as the job starts. | A one-file copy shows no strip. |
| FE-WIN-113 | File jobs | different | Operations strip sits at the window foot and omits the item in hand | The operations area is at the foot of the folder above the path bar and shows what it is doing, items and bytes, the item in hand, and Stop. | Rows are drawn below the whole tab (under the panel too) as one text line of counts and bytes with Stop; no current item or bar. | A long copy shows its current file name above the path bar. |
| FE-WIN-117 | Thumbnails | different | Thumbnails are cached per view in memory only | The host draws thumbnails and caches them by size and date; Info and a tile share one when they ask the same size. | Each FileManager keeps up to 128 thumbnails in memory, rendered in-process; nothing persists across tabs or launches. | Reopening a folder of pictures after relaunch shows cached thumbnails immediately. |
| FE-PANEL-036 | Worker Chat composer | different | Send and Stop tooltips lack shortcut hints and the Stopping state | web-local/src/components/chat/ChatComposer.tsx:49 ('Stop Worker'/'Stopping'), 127-130 (title 'Stop Worker (Ctrl+.)', 'Send Message (Return)') | crates/amplefile-desktop/src/views.rs:1835 icon_button 'Stop'/'Send Message' with no shortcut and no stopping state | The Stop tooltip reads 'Stop Worker (Ctrl+.)' and shows 'Stopping' while the stop settles |
| FE-PANEL-051 | Chat header | missing | Chat title menu shows no per-Chat status badge or words | web-local/src/components/file-manager/WorkerChats.tsx:236 | crates/amplefile-desktop/src/child_chats.rs:340-347 plain checked items | Title menu entries show Question/Working/New Reply |
| FE-PANEL-069 | Transcript | partial | Copy Message gives no 'Copied' feedback or failure message | web-local/src/components/chat/MessageCopyButton.tsx:14,27 | crates/amplefile-desktop/src/views.rs:1412-1422 writes to the clipboard silently | After clicking, the tooltip/label reads 'Copied Message' |
| FE-PANEL-070 | Transcript | missing | Root Chat has no empty, loading, or unavailable state | web-local/src/components/chat/ChatPanel.tsx:1317-1322 (folder icon and name; 'Loading Chat…'; 'This Chat is unavailable. Choose another Chat in the sidebar.') | 'Loading Chat…' only in the native child view (views.rs:1727); a root Chat read error goes to chat.error | A new Chat shows the folder identity, and a missing Chat shows the unavailable message |
| FE-PANEL-075 | Questions | different | Question answer states differ: no 'Answer Sent' or saved-answer 'Continue with Saved Answer'; custom-answer placeholder differs | web-local/src/components/chat/WorkRequest.tsx:171,185,192 | crates/amplefile-desktop/src/interactions.rs:34 ('Enter an answer'), 150-157; person_questions.rs:239-245 ('Answer queued'/'Answer sent'/'Answer recorded' notice) | After sending, the button reads 'Answer Sent'; a recorded answer shows as a quote with Continue with Saved Answer |
| FE-PANEL-077 | Questions | missing | Question drafts and the 'N more questions follow these answers' note are missing | web-local/src/components/chat/WorkRequest.tsx:61,116 (readQuestionDraft, sessionStorage) | none; answer inputs are rebuilt per form | A typed answer survives switching Chats, and the follow-on count shows |
| FE-PANEL-080 | Child Chats | different | Child Chat rows sit above the transcript instead of in the parent's work trail | web-local/src/components/chat/ChildChatRow.tsx:24-46 (row inside steps: title, model, status, timer) | crates/amplefile-desktop/src/child_chats.rs:217-255 links list (max 130px) rendered at views.rs:1752 before the transcript | Child rows appear in the parent turn's steps |
| FE-PANEL-081 | Child Chats | different | Native child view shows raw step titles instead of work-step rows | web-local/src/components/chat/ChildWork.tsx:39-64 (maps Thinking/Command/File Change into steps), 103 | crates/amplefile-desktop/src/views.rs:1720-1728 'Assignment' plus caption(step.title)/text | A native child shows commands and edits as step rows |
| FE-PANEL-085 | Worker Chat composer | rust-only | Rebuild-only refusal: Enter during a Chat's initial read while a turn runs gives 'A reply is already running in this Chat.' | queues or steers instead (ChatComposer.tsx:122) | crates/amplefile-desktop/src/chat_updates.rs:120-122 | Goes away once Steer and Queue exist |
| FE-PANEL-091 | History | different | Restore message is generic and its Undo sits in the History panel, not a timed toast | After a restore, an 8-second toast says 'Restored <file>' or 'Undid <change>' or 'Restored “<title>”', with an Undo button that restores the safety checkpoint. | Shows 'Restored from History.' and puts an 'Undo Restore' button at the top of History that stays until the next restore (crates/amplefile-desktop/src/history_panel.rs:183; crates/amplefile-desktop/src/inspector.rs:407-415) | The restore message names what was restored or undone, and Undo behaves like the reference |
| FE-PANEL-094 | History | different | Worker change card lists 'Removed' separately and drops the time and 'marked in the list' | Removed files count as 'changed'. The summary covers added, moved and changed only. The header shows the time, and the overflow line reads 'and N more, marked in the list'. | Adds a 'Removed' category and non-clickable Removed rows, shows no time, and says just 'and N more' (crates/amplefile-desktop/src/history_panel.rs:295-315; crates/amplefile-desktop/src/inspector.rs:358-387) | The card matches the reference wording and categories, or the difference is recorded as intended |
| FE-PANEL-105 | Info | different | Related rows use a generic file glyph | Each Related row shows the icon for its file type. | Related is present (the 'Related missing' lead is wrong), but every row uses glyph(false,false,18.) (crates/amplefile-desktop/src/inspector.rs:274-302) | Related rows show file-type icons |
| FE-PANEL-116 | Customize | different | Undo and Reset are always enabled, and the labels differ | 'Undo Appearance' is disabled when there is nothing to undo, and 'Reset Appearance' when nothing is customized. Both sit in an Appearance Options menu. | Plain 'Undo' and 'Reset' buttons that are always enabled (crates/amplefile-desktop/src/customize.rs:266-281) | Undo and Reset disable when they would do nothing |
| FE-PANEL-127 | Customize | rust-only | Customize shows status notices the reference doesn't | Appearance changes just repaint, and fields show Saving…/Saved inline. | Notices 'Appearance updated', 'Role saved' and 'Worker instructions saved' at the bottom of the window (crates/amplefile-desktop/src/customize.rs:189-191,363-370) | Wording matches the reference |
| FE-PANEL-130 | Info | missing | Automations card has no loading or error state | Shows 'Loading Automations…', or 'Couldn’t load Automations. <error>' with Try Again. Rows show their description on hover. | The section shows only when templates are non-empty, read errors are dropped silently, and rows have no description (crates/amplefile-desktop/src/folder_panel.rs:239-252; crates/amplefile-desktop/src/views.rs:1170-1212) | A failed Automations read shows an error with Try Again |
| FE-PANEL-131 | Info | missing | Trash Info doesn't explain why an item can't be put back | When an item can't be put back, Info adds its note under the details. | trash_info shows Was in, Deleted and Size only (crates/amplefile-desktop/src/inspector.rs:104-150) | An item that can't be put back shows its note in Info |
| FE-PANEL-134 | Tour | different | Tour failures show raw errors instead of the reference's messages | 'AmpleFile couldn’t make the folder in Documents.', 'AmpleFile couldn’t find the folder in Documents.', 'AmpleFile couldn’t open that folder.', 'AmpleFile couldn’t connect this folder.' | Only 'AmpleFile couldn’t open Documents.' matches. Other failures show e.to_string() (crates/amplefile-desktop/src/tour.rs:361,446,483,520) | Each failure shows the reference's sentence |
| FE-PANEL-138 | Tour | different | Tour's Message step always offers the same two suggestions | Offers the folder's current suggestions (written ones when present), disabled when no app is ready. | Always 'What’s in here?' and 'Organize this folder', hidden when no app is ready (crates/amplefile-desktop/src/tour.rs:262-266) | The Message step uses the folder's live suggestions |
| FE-PANEL-139 | Suggestions | different | Folder suggestions keep loading while the tour runs | Folder suggestions are off while the tour is running. | Eligibility doesn't check the tour (crates/amplefile-desktop/src/folder_suggestions.rs:30-36) | No suggestions request is made during the tour |
| FE-PANEL-140 | Suggestions | different | Folder suggestions wait for a chosen model | Asks the host for suggestions whenever the folder is shown on Info with nothing selected; the host decides. | Asks only after a model is selected (chat.models.selected) (crates/amplefile-desktop/src/folder_suggestions.rs:37-45) | Confirm with the host that the gate gives the same result in both |
| FE-SET-004 | Settings | different | Settings failures show a raw error without the pane's own wording | Each pane words its read failure (e.g. 'Couldn’t read Search settings. …', 'Couldn’t read update status. …') inside a SettingsError with a Retry button next to the affected section. | A read failure empties the page and shows the host error string at the bottom with one 'Try Again' button. | A failed read on any page names what could not be read and keeps the rest of the page. |
| FE-SET-014 | Settings — AI Providers | missing | Agent app updates cannot be hidden | An available app update offers 'Hide {name} Update' and states 'Waiting to Update {name}…' while active work holds it. | Update rows offer Update / Try Again; no Hide; waiting reads 'Waiting for active work'. | An offered app update can be hidden, and the waiting state names the app. |
| FE-SET-033 | Settings — Automations | missing | Automation buttons have no in-progress labels for turning on, off or deleting | Buttons read 'Turning On…', 'Turning Off…', 'Deleting…' while the act runs. | Only Run/Stop show 'Starting…' / 'Stopping…'; Turn On/Off and Delete show no progress. | Each Automation action shows its in-progress label. |
| FE-SET-038 | Settings — File Manager | different | Show Files from Other Apps description is shorter | 'When an app, such as your browser's downloads list, asks to show a file in its folder, AmpleFile opens the folder with the file selected, starting if it isn't running.' | 'When another app asks to show a file, open its folder in AmpleFile with the file selected.' | The description matches. |
| FE-SET-072 | File chooser | different | Chooser window carries a development app id instead of the AmpleFile icon | The chooser sets the window icon name 'amplefile-desktop' and the program name 'amplefile-desktop', so the dialog shows AmpleFile's icon in the window switcher. | No app id on Wayland; on X11 the window is given 'com.amplefile.desktop.rust-development' after parenting, which matches no installed desktop entry. | The chooser window shows the AmpleFile icon in the dock/window switcher on GNOME Wayland and X11. |
| FE-SET-097 | Visual design | different | Selected rows use a muted blue whether or not the list has focus | A selected row in a focused list fills with the solid accent (#0a64d6 by default) with white text, as Finder does; when the list loses focus the selection turns neutral grey (--fm-cap2). | Selected rows always fill with 0x365b82 in dark (0xafd2f4 in light) with normal text unless a custom or device accent is set; focus does not change the selection color. | With default Appearance a selected row is solid #0a64d6 with white text while the list is focused and grey after clicking elsewhere. |
| FE-SET-098 | Theming | different | Original palette colors drift from the released Finder tokens | Original keeps the design's values: dark window #1e1e21, sidebar #28282c, panel #19191c, text #f1f1f4, secondary #adadb4; light window #ffffff, sidebar #f1f1f4, panel #f5f5f7, text #1d1d1f, secondary #5d5d62. | Dark base 0x202024, sidebar 0x27272a, panel 0x19191d, text 0xf1f1f3, muted 0xaaaab4; light text 0x20232b, muted 0x565b65, sidebar 0xeceef1, panel 0xf9fafc. | Original palette surfaces sample to the released token values in both modes. |
| FE-SET-104 | Visual design | different | Dialog entrance uses the toolkit curve without the rise, scale and backdrop fade | A dialog's backdrop fades in over 180ms while the window rises 8px and scales up from 97% over 260ms on the smooth curve; on close it settles back as it fades in 150ms. | Dialogs sample a single 250ms cubic-bezier(0.32, 0.72, 0, 1) entrance; there is no exit animation. | Opening Settings fades the backdrop and rises the dialog 8px over 260ms, and closing it fades out over about 150ms. |
| FE-SET-151 | Accessibility — Chat composer | partial | Model picker options have no selection, grouping or listbox semantics | The model button has aria-expanded/aria-controls and a name including the reasoning level; options are role=option with aria-selected inside a listbox grouped by provider (and a 'Default' group); a 'Search models' field filters; reasoning levels are radios. | Models and reasoning levels are flat Buttons ('<Provider>, <Model>', 'Reasoning, <level>') with no selected/checked state; the Model button has no expanded state. | With the picker open, the current model and reasoning level report as selected/checked and the Model button reports expanded. |
| FE-SET-152 | Accessibility — Chat composer | partial | Context control lacks expanded state and its usage details | The Context button has aria-expanded/aria-controls and is named 'Context. <label>'; it opens a role=dialog 'Context' with the usage detail and Compact Chat. | A Button 'Context, <summary>' with no expanded state; when open only 'Compact Chat' is added, with no dialog node or detail text. | Opening Context reports expanded and publishes the context detail text alongside Compact Chat. |
| FE-SET-158 | Accessibility — Settings | partial | Automations Limits disclosure reports 'selected' and hides the limit values | Limits is a Disclosure (aria-expanded) whose groups are role=group labelled by their heading with label/value rows, plus a 'Continuations' switch and a role=status save notice. | The 'Limits' Button gets set_selected(open) rather than an expanded state, and when open only the 'Follow-up turns' switch is published; the Requests and Background Jobs limit rows are not. | Limits reports expanded/collapsed and, when open, each limit's label and value is readable. |
| FE-SET-161 | Accessibility — Go to Folder | partial | Go to Folder suggestions are loose buttons rather than a combobox list | The path field is role=combobox with aria-autocomplete='list', aria-expanded, aria-controls and aria-activedescendant pointing at the highlighted suggestion in a listbox. | The sheet is a Dialog with a TextInput and one 'Open <path>' Button per suggestion; the highlighted suggestion (what Tab completes) is not indicated. | The path field reports expanded with an active suggestion while completions are shown. |
| BE-ENG-078 | Worker tool catalog | different | job_start schema and teaching differ | timeout and wait are any positive number of seconds; name has maxLength 200. The description says to use it instead of bash for anything over a couple of minutes, that it waits up to 3 seconds, and that AmpleFile brings the result back to the Chat once. | timeout must be a whole number, wait a whole number up to 600, name has no length limit. The description is one sentence without that guidance. | job_start's schema and description match 0.4.1. |
| BE-ENG-113 | Image generation | different | Codex's own picture step is labelled differently, and the picture may show under a second step | Codex's image_gen.imagegen step is shown as 'generate_image'. A generate_image result's picture is attached to that call's own step (callId). | An imageGeneration item is labelled with item.tool or 'imageGeneration'. make_picture pushes a separate synthetic ToolActivity 'picture-<id>' named generate_image to carry the picture, apart from the harness's own MCP call step. | A generate_image call shows one step with its picture, and Codex's native picture step is labelled generate_image. |
| BE-ENG-121 | Computer Control | different | Tool results and errors are JSON and code-prefixed rather than prose | Every tool returns readable text. read_text returns the raw text or '(empty text slice)', and @o pages end with 'continue: read_text({ ref, offset })'. Helper errors surface as their message only. | Results are serde JSON strings. Native errors render as '[code] message', and read_text returns a {text, offset, limit, totalChars, hasMore} object. | Tool texts match 0.4.1's shapes, or the new format is a recorded decision. |
| BE-DOM-024 | Nesting | different | Refusal messages for parent operations on nested Connected Folders differ | assertOutsideNestedFolders: '<path> holds the <nested> Connected Folder, which has its own Worker. Remove that Connected Folder from AmpleFile first, or change it in your file manager.' and '<path> belongs to the <nested> Connected Folder. Open that Connected Folder to change it.' (409). | 'That path belongs to a nested Connected Folder.' and 'This selection contains another Connected Folder.' name neither the path nor the nested folder. | Refusals name the item and the nested Connected Folder as 0.4.1 does. |
| BE-DOM-027 | Nesting | missing | 'Connect This Folder' for a nested folder lacks 0.4.1's nested-route refusals | POST /api/connected-folders/:id/nested-folders uses resolveNestableFolderPath. It refuses hidden AmpleFile or Pi data ('That folder is hidden AmpleFile or Pi data.'), a folder that is already a Connected Folder ('<path> already has its own Worker.', 409), and a folder inside a nested one ('<path> belongs to the <nested> Connected Folder. Open that Connected Folder to do this.'). | Register calls connect_with_identity for any path. An already registered path returns the existing folder rather than refusing, and no route checks containment in a nested Connected Folder. | Connecting an already-registered nested folder from its parent reports 'already has its own Worker'. |
| BE-DOM-028 | Connected Folder identity | rust-only | Portable metadata is created owner-only (.amplefile 0700, manifest and role 0600, managed folders 0700) | mkdir and open('wx') use default modes under the umask, typically 0755 directories and 0644 files, so other local users and group-shared folders can read .amplefile/connected-folder.json and role.json. | ensure_dir_at uses mode 0700, atomic_file uses 0600, and create_managed_folder uses 0700. In a shared or group folder, other members cannot read the Connected Folder identity or Role. | Portable files and new managed folders get the umask-default modes, or the difference is documented as intended. |
| BE-DOM-029 | Path policy | rust-only | Connect refuses paths with a reserved segment or non-UTF-8 bytes that 0.4.1 accepts | The picker route (registerLinkedConnectedFolderIdentity) checks only the filesystem root, a link root and state separation. A folder under '.pi' or with non-UTF-8 bytes in its name can be connected. Only the nested route refuses hidden data. | connect_with_identity refuses root.to_str() == None and path_reserved(.amplefile/.pi/.work-fold anywhere in the path) with 'Choose a content folder outside AmpleFile application data.' | The behavior matches 0.4.1, or the stricter policy is recorded as an intended change. |
| BE-DOM-030 | File visibility | rust-only | Names starting with .amplefile-copy-<uuid> are always hidden in every listing | Always-hidden entries are .amplefile, .work-fold, .pi (folded), .DS_Store, Thumbs.db, ~$* and .~lock.*#. | always_hidden also hides any '.amplefile-copy-<uuid>' entry (the rebuild's copy staging), even when hidden files are shown and in plain folders. | The extra hidden name is documented, or matches the 0.4.1 set. |
| BE-DOM-049 | File operations | different | Several rows deleted together each get their own restore point | A several-row delete checks every row first and takes one pre_delete restore point covering all rows; if the first row fails nothing is deleted and the restore point is discarded. | Each selected row runs delete_entry separately, each with its own checkpoint; path checks inside delete run per row, so a later row's refusal leaves earlier rows deleted. | Deleting three files at once creates one History restore point that brings all three back. |
| BE-DOM-050 | Act ledger and receipts | rust-only | Every window file action, including plain-folder copies and Trash reads, is journaled as an act | Trash listing, Put Back, Delete Immediately and Empty Trash are plain routes with no receipt; a move or copy between two plain folders touches no Connected Folder and is not journaled. | Every WindowAction runs through perform() with the main-window surface: files.copy between plain folders, files.review-transfer, files.trash, trash.empty, trash.delete-immediately, trash.put-back, and trash.list (into act-reads.jsonl). | Copying between two plain folders and listing the Trash add nothing to the act journals. |
| BE-DOM-055 | Settled deletion | different | Settled-work refusals use one generic sentence instead of the act's own words | Deletion refuses with 'Finish or stop this Connected Folder's outstanding work before deleting.'; moving out refuses with 'Finish or stop <name>'s outstanding work before moving items out of it.'; a job or Automation blocker is named by the kernel's own reason. | assert_settled always answers 'This Connected Folder has unfinished work.'; Automation conflicts say 'An Automation is using an affected Connected Folder.' | A refused delete and a refused move-out each name the act and the Connected Folder as 0.4.1 does. |
| BE-DOM-057 | System Trash | rust-only | Empty Trash refuses when the Trash changed since it was listed | Empty Trash removes everything in every trash folder at the moment it runs (recorded or not, plus stray records), after the window's confirmation. | Empty Trash requires the listing's digest token; if any item, stray record or directorysizes cache changed since the listing, it refuses with 'This item in Trash changed. Refresh Trash and select it again.' | Emptying the Trash after another app trashed a file since the listing empties it. |
| BE-DOM-058 | System Trash | partial | Trash listing items lack Put Back availability, reason, kind and source Trash | Each TrashItem carries kind (file/folder/link/other), trash (home/volume), volumePath, canPutBack and putBackNote explaining why Put Back is unavailable, and an ISO deletedAt. | TrashItem has id, name, originalPath, deletedAt (epoch number), sizeBytes and a directory flag; why Put Back would fail is only learned by trying. | Listing an item whose Trash record is damaged reports it cannot be put back and why. |
| BE-DOM-059 | System Trash | rust-only | Move to Trash refuses when the Trash folder is not private | The desktop trashes through the operating system's own Trash (Electron shell.trashItem); the host's own fallback creates Trash folders with mode 0700 and does not refuse an existing one for its permissions. | put_with_id requires $trash, files/ and info/ to be owned by the user with no group/other bits and otherwise refuses 'The system Trash directory is not private.' | Move to Trash succeeds into an existing ~/.local/share/Trash created with mode 0755. |
| BE-DOM-061 | Extended attributes | different | Copies carry extended attributes that 0.4.1 copies leave behind | A copy made by the app carries bytes, mode, mtime and links only, never extended attributes, ACLs or flags; a cross-disk move therefore keeps an original whose copy lacks an attribute (the item stays in both places). | copy_metadata copies every non-security/trusted extended attribute on plain copies, and on cross-disk moves also security.selinux, then verifies attributes and flags, so such items move instead of staying in both places. | The chosen behavior for extended attributes on copy and cross-disk move is the same in both lanes and documented. |
| BE-DOM-063 | Archives | rust-only | Compress refuses selections over 200,000 items | Compress has no item limit; it writes ZIP64 records as needed and only the disk-space guard (256 MB reserve, checked every 64 MB) stops it. | Compress walks at most 200,000 items ('Archive selection exceeds the folder walk limit.'). | Both lanes accept the same selection sizes for Compress. |
| BE-DOM-084 | History restore | missing | Restore preview is missing | previewConnectedFolderCheckpointRestore (GET .../history/checkpoints/<id>/preview) returns restoreFiles, removePaths, moves, excludedPaths, uncoveredPaths and conflicts without changing anything. | No preview function; grepped crates/ for preview, removePaths, restoreFiles, uncoveredPaths in History code: none. | A domain call returns the would-restore/would-remove sets for a restore point without touching files. |
| BE-DOM-085 | History restore | different | Restore refusal messages differ from 0.4.1 | Refusals name the paths and say nothing changed: 'Restore refused: current content cannot be recovered: <paths (reason)>. No files were changed.', 'Cannot restore file over folder: <path>', 'Restore refused: <path> belongs to or contains another registered Connected Folder. No files were changed.', 'This version is unavailable for the selected file. Refresh Version History and choose a listed version.' | Generic messages without paths: 'Current content cannot be recovered. Restore was refused.', 'A restore would replace a non-regular file.', 'The affected item contains another Connected Folder.', 'No such version recorded for this file.' | Each refusal names the affected paths and states that nothing was changed, as 0.4.1 does. |
| BE-DOM-089 | Search (Standard Folder) | different | Standard Folder search budgets, order and stop reasons differ | Budgets per page: 5 s, 200,000 entries, 20,000 files, 128 MiB, 200 matches; query up to 1,024 chars; walk order is a folder's files then its folders, each by name; stoppedBy includes time and results. | No time budget; 20,000 entries, 2,000 files, 4 MiB, 100 matches; query up to 64 KiB; entries ordered by byte name with files and folders mixed; stoppedBy only matches/files/bytes/entries. | Plain search uses 0.4.1's budgets, files-before-folders order and stop reasons. |
| BE-DOM-093 | Recall (Worker) | partial | Worker recall coverage line omits what 0.4.1 explains | One coverage line says how much is indexed, what is not (pending, not downloaded, unsupported, too large, unreadable), whether a sync is catching up, how hits were ranked, how many hits changed since indexed, and when empty that this does not prove absence; hits also carry a relative age. | coverage() renders 'Index state X. Ranking Y. Coverage complete\|incomplete.'; hits carry modified without relative age. | The recall coverage line enumerates unindexed reasons, stale hits and the no-proof-of-absence note. |
| BE-DOM-094 | Smart Search ranking | partial | Ranked coverage always reports running: false | Coverage running is true while a sync of that index is running, queued or due; everywhere coverage says whether any sync is running and 'up to date' is said only when none is. | rank() and smart_search_everywhere hard-code running: false. | Recall issued during an active refresh reports running: true. |
| BE-DOM-100 | Smart Search window | different | Best Matches asks for 10 hits instead of 8 | The window's search asks for ranked results with up to 8 hits. | The desktop calls smart_search with limit 10. | Best Matches requests at most 8 hits. |
| BE-DOM-128 | Requests | different | Limit refusals for questions, results and jobs do not name the number | Every request and job limit refusal names the number plus 'Settings → Automations → Limits', e.g. '256 background jobs are already running on this computer, the most AmpleFile runs at once. Stop one or wait for one to finish. Settings → Automations → Limits shows this number.' | Generic refusals: 'The question exceeds its text or options limits in Settings → Automations → Limits.', 'Invalid result envelope or its payload exceeds the result limits…', and 'A background job cannot be started now.' (no limit, no number). | Each limit refusal names the specific limit and its value. |
| BE-DOM-138 | Jobs | different | Job journal is never compacted and job surface is always cli | jobs.jsonl compacts past 8 MiB (previous generation jobs.1.jsonl), and each job records its surface as tool (job_start) or cli (jobs start). | save only appends; jobs.1.jsonl is never written or read; every job record is created with surface cli. | A job started by job_start records surface tool, and jobs.jsonl compacts past its bound. |
| BE-PLAT-140 | CLI transport | different | Act tokens are compared with == | The act token is compared with a constant-time comparison. | The CLI session token is compared with ==. | Token comparison is constant-time. |
| BE-PLAT-146 | CLI errors | different | Usage errors use clap wording instead of AmpleFile's messages | Usage errors are single sentences such as 'Unknown command: x', '--title may be provided only once.', '--x cannot be used with 'chat send'.', each followed by "Run 'amplefile help' for usage." | Errors are clap's multi-line text ('error: unexpected argument … Usage: … For more information, try '--help'.') wrapped in 'AmpleFile: ' or the JSON message. | Usage errors read as one AmpleFile sentence plus the help hint. |
| BE-PLAT-153 | CLI flags | different | Argument bounds are not checked by the CLI | The parser bounds ids at 256 characters, paths at 4096, --query at 64 KiB, --cursor at 128 KiB, --limit 1–1000 (1–50 with --everywhere), --messages 1–100000, --length-bytes 4–131072, --icon 64, --color 16, Role entries, and refuses control characters, each with a named message. | clap checks only types; bounds are left to the host where they exist, with different wording. | Each bound gives the 0.4.1 usage message at exit 2. |
| BE-PLAT-159 | Act token | rust-only | Connections beyond 32 are dropped without a reply | Request files queue, and each one gets a response file or an expiry refusal. | When 32 peers are in flight, the accept loop `continue`s and drops the stream. The CLI sees a closed connection, not an error naming the cause. | Excess concurrent commands receive a clear busy refusal or wait. |
| BE-PLAT-165 | Single instance | different | A second launch exits 1 when the running window does not answer within 3 seconds | Chromium delivers the second instance's argv to the primary and the forwarding process exits 0; the primary queues it even while loading (held events). | The forwarding process retries connecting for 3 s, then waits up to 3 s for a one-byte ack; on timeout, a full 32-slot queue or a refused intent it prints 'Could not reach the AmpleFile window' or 'The running window could not open the folder.' and exits 1. | A second launch while the primary is busy is queued rather than failing. |
| BE-PLAT-173 | FileManager1 | partial | File Manager status omits the system file manager and replaced program names | Status reports state on/waiting/elsewhere/unavailable with a reason naming the current owner, the program whose service file was replaced, and the system file manager (Files, Dolphin, Nemo…). | Status carries only a free-text showFilesState (Off / Ready / Waiting for the current file manager to close / Unavailable: …) without those names. | Settings → File Manager can name the file manager AmpleFile replaces or waits on. |
| BE-PLAT-174 | MIME and desktop entry | different | Folder handler is changed by editing mimeapps.list directly, without xdg-mime or gio | Sets the default with `xdg-mime default` or `gio mime`, queries with xdg-mime then gio, and says plainly when neither tool is installed. | Writes [Default Applications] in $XDG_CONFIG_HOME/mimeapps.list itself and falls back to reading that file alone when xdg-mime fails; no gio fallback. | Folder-handler changes and queries go through the desktop's tools with the same fallbacks. |
| BE-PLAT-180 | Secrets | rust-only | Keyring items are keyed by a hash of the profile path | Encrypted records live inside the profile, so a moved or differently spelled profile path keeps its keys. | The Secret Service account is sha256(profile path)-provider, so moving the profile or reaching it through another path spelling orphans saved keys. | A profile reached through a symlinked or moved path still finds its provider keys. |
| BE-PLAT-181 | Secrets | different | Unreadable released records are not set aside or reported as needing re-entry | A record that fails to decrypt is renamed .unreadable-<id> and status reports credentialsNeedReentry until a new key supersedes it. | Status judges only the v11 header and length, so a record encrypted under a lost key reads as configured until a picture request fails with 'could not be restored'. | A profile with an undecryptable image key shows the provider as needing its key again. |
| BE-PLAT-189 | Packaging | missing | No GNOME Keyring recommendation | The RPM and the DEB both recommend gnome-keyring as a weak dependency, which a KWallet desktop can decline. | The spec recommends only poppler-utils and udisks2, and the DEB control has no Recommends. | Both packages recommend a Secret Service keyring. |
| BE-PLAT-192 | Identity | different | Product identity file is not used; names are hard-coded across crates | src/shared/product-identity.json is the single brand-bearing contract (productName, packageName, productionAppId, cliCommand, linuxPackageRepositoryId/Url). The Skill name, CLI command, PATH entry and repository all derive from it. | No crate reads product-identity.json. "amplefile", the skill folder "skills/amplefile", "AmpleFile", the app id and the install prefix are literals in many files. | The Rust names derive from one identity definition, checked against src/shared/product-identity.json. |
| BE-PLAT-218 | Tests | missing | Desktop appearance and icon-theme reading are untested | linux-desktop-appearance and linux-icon-theme test reading the desktop's colour scheme, accent and icon theme. | amplefile-platform/src/appearance_device.rs has no tests. | Tests cover the portal and settings sources for appearance. |
| BE-PLAT-220 | Tests | partial | Linux clipboard tests cover far less than the reference | linux-clipboard-helper runs the built helper on Xvfb: every offered target and its bytes, names with spaces, #, %, non-ASCII and newlines, a 5,000-file copy, and exit on replacement, closed input and its time bound. linux-file-clipboard adds more. | amplefile-clipboard has 3 #[test]. The qualification scripts sit under benchmarks. | Rust tests cover the target set, awkward names and large selections. |

## Closed and blocked

| ID | Severity | Finding | Status | Merged in | Note |
| --- | --- | --- | --- | --- | --- |
| BE-DOM-033 | P0 | Receipt journal cannot open a 0.4.1 journal that holds desktop-minted request ids | closed | f1b39041 | Released receipt journals open; damage-tolerant reader; replay protection for every readable admission |
| FE-WIN-001 | P1 | Standard Folders ignore XDG user-dirs.dirs | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-003 | P1 | No + beside Standard Folders to add a folder to the sidebar | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-031 | P1 | No menu on the empty folder background | closed | 00aeb483 | Folder background menu and empty-state New Folder match 0.4.1 |
| FE-WIN-033 | P1 | No Open With chooser | closed | 00aeb483 | Open With: lazy, off-thread discovery with MIME cache; 0.4.1 order, errors and single-file launch |
| FE-WIN-095 | P1 | No search scope bar | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-PANEL-004 | P1 | Ctrl+J does not toggle the AmpleFile Agent on Linux; Ctrl+Shift+A only opens it | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-009 | P1 | Agent Chats list has no search, day grouping, status or attention dots | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-010 | P1 | Agent Chats cannot be renamed | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-011 | P1 | Agent Chats cannot be deleted to Recently Deleted | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-017 | P1 | Agent composer has no @ mentions to address Connected Folder Workers | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-021 | P1 | No Delegated Work or Files and Connected Folders trail under Agent replies | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-027 | P1 | No @ mention menu for addressing Connected Folder Workers | closed |  | Workers picker and keyboard selection |
| FE-PANEL-029 | P1 | A sent message never addresses other Workers | closed |  | portable addressed IDs and harness handoff context |
| FE-PANEL-030 | P1 | No Steer during a running turn | closed |  | live harness steering and saved delivery marker |
| FE-PANEL-031 | P1 | No Queue for a follow-up message (no Queued bubble, Edit, or Held After Stop) | closed |  | queued send and held draft after Stop |
| FE-PANEL-034 | P1 | Worker composer is a single fixed-height line with no Shift+Enter line break | closed |  | multiline Worker message |
| FE-PANEL-037 | P1 | Stop is unavailable while request work is waiting (no running turn) | closed |  | Stop while a durable question is waiting |
| FE-PANEL-041 | P1 | Archived and snoozed Chats have no banner, Restore, or Resume Now, and the composer stays usable | closed |  | archive and snooze banners with Restore and Resume Now |
| FE-PANEL-042 | P1 | Archived and snoozed Chats are hidden from the sidebar | closed |  | archived and snoozed sidebar rows |
| FE-PANEL-044 | P1 | Sidebar shows Working only for the Chat on screen; background turns show nothing | closed |  | Working in the sidebar after switching folders |
| FE-PANEL-058 | P1 | Interrupted or failed replies show raw error text, with no heading or recovery action | closed |  | typed failed reply and matching recovery action |
| FE-PANEL-073 | P1 | No Work progress section (status, detail, Continue with Saved Results, checklist, Work Across N Workers, result files) | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-087 | P1 | No Version History dialog for a file (no 'Version History' item in the file menu) | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-088 | P1 | History has no Compare (diff) view | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-109 | P1 | Customize has no icon picker or icon search | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-114 | P1 | Customize has no Name field, and the rebuild can't rename a Connected Folder anywhere | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-SET-025 | P1 | Automation details omit the watched folder and its watch state | closed | b76328ce | Settings and dialog parity |
| FE-SET-045 | P1 | Deleting folders in a Connected Folder asks nothing | closed | b76328ce | Settings and dialog parity |
| FE-SET-046 | P1 | No Disconnect or Delete Connected Folder confirmation | closed | 00aeb483 | Managed Connected Folder delete and restore across disks, with fault-injected recovery |
| FE-SET-062 | P1 | The file chooser has no Places / Connected Folders sidebar | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-115 | P1 | Folder tab strip is absent from the accessibility tree and its tabs are not keyboard-focusable | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-116 | P1 | Drives section and its Eject and Mount controls are not exposed to assistive technology | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-119 | P1 | Context and dropdown menus are never exposed as menus or menu items | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-121 | P1 | Application menu bar and window controls in the title bar are not exposed | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-122 | P1 | Resolve File Conflicts window publishes no accessibility tree | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-124 | P1 | AmpleFile file chooser (portal picker) window publishes no accessibility tree | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-125 | P1 | Search results are removed from the accessibility tree while search is open | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-139 | P1 | Inline rename and New Folder/New File name field is not exposed | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-140 | P1 | Empty Trash and Delete Immediately confirmation dialogs are not exposed | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-141 | P1 | Rename Chat and Delete Chat dialogs are not exposed | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-154 | P1 | AmpleFile Agent saved Chats list cannot be reached by a screen reader | closed | cca6f877 | AmpleFile Agent popover parity |
| BE-ENG-003 | P1 | Copilot and Antigravity Chats start with no full-access mode | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-004 | P1 | Harness approval requests become Allow once / Deny cards instead of being declined | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-005 | P1 | Pi Workers get none of AmpleFile's tools | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-012 | P1 | Workers no longer receive the 'Working with AmpleFile' operations guide | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-013 | P1 | The AmpleFile Agent's instructions are reduced to one sentence | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-014 | P1 | Delegated Workers are not told they were delegated or to report back | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-015 | P1 | No way to save new keys on a desktop without the Secret Service | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-016 | P1 | Saving to an existing image path makes a 'copy' file instead of replacing it | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-017 | P1 | Stop leaves the Wayland screen share running | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-018 | P1 | Sleep and screen lock do not stop desktop sharing | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-019 | P1 | A model mistake or helper error ends the person's screen share | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-020 | P1 | Physical input into an inactive window is refused, with no foreground retry | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-021 | P1 | observe_ui returns a flat list of the first 40 nodes instead of a folded outline | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-DOM-002 | P1 | A folder with an unreadable or invalid .amplefile/connected-folder.json cannot be connected | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-003 | P1 | A registered Connected Folder whose manifest goes missing or invalid is never repaired and becomes unusable | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-004 | P1 | A 0.4.1 managed-deletion intent left pending is never finished, stranding the folder in a hidden claim directory | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-034 | P1 | Renaming in a Connected Folder is refused while its work is unsettled | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-035 | P1 | Moving items within one Connected Folder is refused while its work is unsettled | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-036 | P1 | AmpleFile Agent Chats in Recently Deleted cannot be restored, and none can be deleted there | closed | cca6f877 | AmpleFile Agent popover parity |
| BE-DOM-064 | P1 | History never prunes restore points or collects unreferenced objects | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-065 | P1 | One non-UTF-8 or backslash filename makes the whole History capture fail | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-103 | P1 | Automation Chat and agent hops wait forever on a request waiting for an answer instead of ending the run | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-104 | P1 | A person's free-text reply does not join or answer the waiting request | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-105 | P1 | Request outcome is computed from every turn and the newest report of any turn, not the latest turn | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-106 | P1 | Default folder watches fire on changes made during sleep or an observer error instead of taking a fresh baseline | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-107 | P1 | Automation turns are not told which Automation sent them or that nobody is watching | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-108 | P1 | A damaged Automation store stops the whole app from starting | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-PLAT-006 | P1 | chat report has no --summary-file | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-007 | P1 | chat ask and agent ask have no --question-file | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-008 | P1 | chat answer and agent answer have no --answer-file | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-009 | P1 | chat report --data has no @<path> form | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-010 | P1 | connected-folders create has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-011 | P1 | connected-folders register has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-012 | P1 | chat report has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-013 | P1 | chat ask has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-014 | P1 | chat answer has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-015 | P1 | chat handoff has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-016 | P1 | chat steer has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-017 | P1 | automations enable has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-018 | P1 | automations run has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-019 | P1 | Wait verbs default to a 300-second timeout instead of 3600 | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-020 | P1 | CLI gives up on any act after 120 s | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-021 | P1 | Act verbs print raw JSON instead of readable text and a Receipt line | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-022 | P1 | help collaborate topic is missing | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-023 | P1 | help automations lacks the Automation authoring guide | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-024 | P1 | agent send needs --conversation or --new | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-025 | P1 | agent status and agent result need --conversation or --task | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-026 | P1 | worker model --provider takes an AI agent app instead of a provider id | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-027 | P1 | No file broker or act-token.json, so the 0.4.1 CLI cannot reach the rebuild | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-028 | P1 | Files passed on the command line are refused with exit 2 instead of opening their folder with the file selected | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-029 | P1 | Closing the last window ends the app once work is idle, so Automations stop running | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-032 | P1 | No login-shell environment repair for desktop launches | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-038 | P1 | Both apps write the same Skill file and each reports the other's as outdated | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-039 | P1 | CLI crate has no tests for parsing, JSON envelope, exit codes or error routing | closed | dc6d694b | CLI and platform parity, second pass |
| FE-WIN-004 | P2 | No Remove from Sidebar for an added Standard Folder | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-005 | P2 | No + beside Connected Folders for New Connected Folder… and Connect Folder… | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-006 | P2 | Standard Folder sidebar menu lacks Connect This Folder | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-008 | P2 | Nested Connected Folders get the same indent at any depth | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-018 | P2 | Sidebar Chats section cannot be folded | closed |  | persisted Chats disclosure with attention count |
| FE-WIN-022 | P2 | Ctrl-click and middle-click on a sidebar place do not open a new tab | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-028 | P2 | Left and Right arrows do nothing in icon view | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-029 | P2 | No type-to-select | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-032 | P2 | Item menu lacks Get Info | closed | 00aeb483 | Folder background menu and empty-state New Folder match 0.4.1 |
| FE-WIN-039 | P2 | Folder item menu lacks Paste Here | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-042 | P2 | Folder item menu lacks Connect This Folder for a nested folder | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-043 | P2 | No Show Original for links | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-045 | P2 | Copy Path copies only the right-clicked item when several are selected | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-051 | P2 | Opening a link to a folder hands it to the system opener | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-053 | P2 | Show Hidden Files is not remembered | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-058 | P2 | Unreadable folder offers no Try Again or Go to Enclosing Folder | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-066 | P2 | No tab menu with Close Other Tabs and Close Tabs to the Right | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-068 | P2 | Items cannot be dropped on a tab | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-073 | P2 | New Window opens at home instead of the front window's folder | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-096 | P2 | Best Matches are row prefixes, not a section | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-101 | P2 | Search results have no keyboard navigation | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-102 | P2 | Clicking a search result opens it at once; results cannot be selected | closed | 8a8fdb00 | File window parity, third pass |
| FE-PANEL-002 | P2 | The Agent surface does not hide when it loses focus | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-003 | P2 | Escape does not dismiss the Agent surface | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-005 | P2 | Ctrl+N in the Agent surface opens a file window instead of a new Agent Chat | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-006 | P2 | The overview digest is shown in the Agent window though 0.4.1 shows it on no screen | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-007 | P2 | Mark Seen in the rebuild's overview advances the 'popover' seen marker from a window | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-008 | P2 | Overview rows cannot be clicked | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-013 | P2 | No background-work strip for other Agent Chats still working | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-014 | P2 | Unsent Agent drafts are not kept per Chat | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-018 | P2 | The running Agent turn cannot be steered | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-019 | P2 | Stopping the Agent does not report that the work had already ended or what it aborted | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-022 | P2 | Missing or unavailable Agent states lack their notices | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-025 | P2 | Rebuild docs describe a menu-bar popover the rebuild doesn't have | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-028 | P2 | @ menu does not show Role purposes | closed |  | Role purpose refresh |
| FE-PANEL-032 | P2 | Up Arrow in an empty composer does not bring back the queued message | closed |  | queued edit with Up Arrow |
| FE-PANEL-033 | P2 | Stop does not return a queued message to the composer | closed |  | Stop returns the queued draft |
| FE-PANEL-038 | P2 | Typed /compact is sent to the Worker as an ordinary prompt instead of compacting | closed |  | slash compaction with optional instructions |
| FE-PANEL-039 | P2 | Composer drafts are not persisted across restart | closed |  | draft recovery after Quit |
| FE-PANEL-040 | P2 | Sending with no ready AI shows a raw error instead of opening AI setup | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-047 | P2 | Sidebar Chats are not sorted by attention and the order is not held while the pointer is over the list | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-053 | P2 | Compact Chat is offered only for Codex, Pi, and Claude Code, not by harness capability | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-056 | P2 | Saved compaction notice ('earlier messages were summarized') is not shown | closed |  | saved compaction notice |
| FE-PANEL-059 | P2 | No Continue for a reply interrupted by a quit | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-060 | P2 | Work steps vanish once a turn settles (no saved tool trail) | closed |  | portable work trail after settlement |
| FE-PANEL-061 | P2 | Steps show raw tool names and statuses instead of plain-language verbs and a folded summary | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-062 | P2 | Steps cannot expand to the recorded command or captured edit diff | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-063 | P2 | Model reasoning is never shown (no Thinking… or Thought for Ns rows) | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-064 | P2 | No 'Files from this reply' list (Saved/Edited, Show all past 5) | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-065 | P2 | Sent attachments do not appear as chips above the user's message | closed |  | sent attachment chip |
| FE-PANEL-067 | P2 | No suggested follow-up prompt button in the Chat | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-074 | P2 | Question cards lack '{Worker} asks', option descriptions and previews, headers, and 'Choose at least N' | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-078 | P2 | Turn status changes are not announced to screen readers | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-089 | P2 | No explanations or Technical Details when a comparison can't be made | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-096 | P2 | No 'Connect this folder to add a Worker and History.' card in Info | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-097 | P2 | No 'Set Up AI…' in the empty panel | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-106 | P2 | Info's Smart Search tile has no status mark | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-111 | P2 | Customize has no Custom Color | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-112 | P2 | 6 color presets with different values instead of 26 labeled presets | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-113 | P2 | Customize has no Export | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-119 | P2 | Customize's Worker section has no Model choice | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-120 | P2 | Instructions need a Save button, and closing loses unsaved text | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-122 | P2 | An unreadable Role shows as empty and can be overwritten | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-132 | P2 | Tour has no Browser step | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-SET-001 | P2 | Settings opens as a separate floating window instead of a modal over the file window | closed | b76328ce | Settings and dialog parity |
| FE-SET-002 | P2 | Each Settings request opens another Settings window | closed | b76328ce | Settings and dialog parity |
| FE-SET-003 | P2 | Settings cannot open at a specific AI Models row | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-013 | P2 | AI Agent Apps has no Copy command / Show Command flow for Terminal setup | closed | b76328ce | Settings and dialog parity |
| FE-SET-022 | P2 | Settings → Search cannot list the files that need attention | closed | b76328ce | Settings and dialog parity |
| FE-SET-026 | P2 | Automation details omit catch-up state | closed | b76328ce | Settings and dialog parity |
| FE-SET-027 | P2 | Automation details omit Next and Last Run | closed | b76328ce | Settings and dialog parity |
| FE-SET-028 | P2 | Suspended Automations do not say why | closed | b76328ce | Settings and dialog parity |
| FE-SET-029 | P2 | Automation steps lack their detail and residual notes | closed | b76328ce | Settings and dialog parity |
| FE-SET-047 | P2 | Conflict dialog lists every clash at once instead of asking one at a time | closed | b76328ce | Settings and dialog parity |
| FE-SET-048 | P2 | Conflict dialog is a separate window, not modal to the file window | closed | b76328ce | Settings and dialog parity |
| FE-SET-049 | P2 | Conflict dialog does not warn that replacing a folder removes its contents | closed | b76328ce | Settings and dialog parity |
| FE-SET-052 | P2 | Merge's inside-items question hides when the count is unknown | closed | b76328ce | Settings and dialog parity |
| FE-SET-059 | P2 | Connect Your AI dialog is missing | closed | bab6f4bb | Settings and visuals parity, second pass |
| FE-SET-064 | P2 | Chooser rows show only a name, without Date Modified, Size, Kind or file-type icons | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-065 | P2 | Chooser sort is fixed folders-first byte order instead of sortable columns with natural name order | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-066 | P2 | Chooser file-type filter is a cycling button instead of a dropdown | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-067 | P2 | Chooser choices render as cycling buttons instead of selects and checkboxes | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-068 | P2 | Save overwrite confirmation is an inline message and relabelled button instead of a modal Replace dialog | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-073 | P2 | Chooser is always dark instead of following the desktop's light or dark preference | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-077 | P2 | Chooser has no Ctrl+H (hidden files) or Ctrl+L (path field) shortcuts | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-078 | P2 | Chooser list lacks Home/End, Space, Ctrl+A and type-to-select keys | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-079 | P2 | Chooser has no Shift-click range selection | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-080 | P2 | Enter in a folder-selection chooser accepts instead of opening the highlighted folder | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-082 | P2 | Chooser path field refuses a file path and does not expand ~ | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-086 | P2 | A current_filter missing from filters is dropped | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-087 | P2 | MIME-type filters match only exact types or 'type/*' | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-095 | P2 | Files show one generic glyph instead of file-type icons | closed | b76328ce | Settings and dialog parity |
| FE-SET-096 | P2 | Connected Folder icons cover about 11 of 223 symbols and some map to the wrong glyph | closed | b76328ce | Settings and dialog parity |
| FE-SET-101 | P2 | Scrolling areas never show a scrollbar | closed | bab6f4bb | Settings and visuals parity, second pass |
| FE-SET-117 | P2 | Icons/List view switch is missing from the accessibility tree | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-120 | P2 | No keyboard way to open a context menu (Menu key or Shift+F10) | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-123 | P2 | Conflict window ignores Escape and does not focus Keep Both | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-127 | P2 | List-view column headers and their sort order are not exposed for folders | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-131 | P2 | Sidebar items do not report which place is current | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-134 | P2 | Info and History panel tabs are buttons with no selected state and are not keyboard-focusable | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-SET-144 | P2 | Quick Look preview is not exposed as a dialog | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-145 | P2 | New Chat buttons are missing from the tree | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-146 | P2 | Chat rows omit Connected Folder, activity status and current state | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-149 | P2 | Files a reply names are not exposed as openable items | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-155 | P2 | Customize window does not close on Escape | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| BE-ENG-022 | P2 | Codex turns opt in to MCP elicitations and show them as permission cards | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-023 | P2 | Claude Code falls back to Auto or Default permission mode when its settings disable bypass | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-025 | P2 | AmpleFile tool calls carry no amplefileCall identity, so retries are not deduplicated | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-026 | P2 | job_output without a job lists only this Chat's jobs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-027 | P2 | The AmpleFile Agent gets the chat_* collaboration tools and checklist/job tools as native tools | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-028 | P2 | Workers are not told to keep scratch files in .worker/<task-id>/ | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-030 | P2 | Workers are not taught to route by Role or keep their own Role true | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-031 | P2 | The tool feedback guide is missing from every Chat's instructions | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-032 | P2 | Turn context has no host environment line | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-033 | P2 | Turn context omits the pre-turn History coverage | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-034 | P2 | Turn context omits nested Connected Folders and their Roles | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-035 | P2 | Turn context omits the Workers addressed with @ | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-036 | P2 | The AmpleFile Agent's turn context has no Connected Folder snapshot | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-037 | P2 | A Chat whose history exceeds 8 MiB can no longer be continued after a session reset | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-038 | P2 | Chats from 0.4.1 continue from a replayed transcript, not their harness session | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-039 | P2 | Worker file attachments are never inlined | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-040 | P2 | Copilot and Antigravity Chats cannot be compacted | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-042 | P2 | Provider failures are not translated into plain guidance | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-043 | P2 | Updating Claude Code opens a terminal | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-044 | P2 | Rebuild docs still say Workers carry the browser_* tools | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-045 | P2 | A Chat running on Codex starts a second Codex picture session instead of being told to use its own tool | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-046 | P2 | Delegated or child turns can ask Codex for a picture | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-047 | P2 | The Codex picture child is a different kind of child | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-048 | P2 | The Codex child's assignment drops 0.4.1's rules | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-049 | P2 | Provider errors lose their recovery instructions and the model name | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-050 | P2 | Refusals for a missing or unavailable picture maker are collapsed into one generic message | closed | be844a11 | Signed-out Codex picture refusal |
| BE-ENG-051 | P2 | The AmpleFile Agent cannot save a picture to a path, and its pictures go to the Chat store | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-052 | P2 | A save path inside .git is not refused | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-053 | P2 | Rebuild adds provider timeouts and size limits that 0.4.1 does not have | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-054 | P2 | A malformed image-model.json breaks every picture | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-055 | P2 | Reference-picture checks and messages differ | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-056 | P2 | Shared-screen scroll deltas are not defaulted to 0 | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-057 | P2 | Shared-screen pointer position is not remembered across act_ui calls | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-058 | P2 | Shared-screen results lack the coordinate-space and keyboard guidance | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-059 | P2 | No shared screen is listed when application accessibility roots fail | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-060 | P2 | No change diff and no ref stability across observations | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-061 | P2 | No per-window exploration note | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-062 | P2 | fused never attaches a screenshot for unlabeled outlines, and act_ui successors never include images | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-063 | P2 | visual mode errors on Wayland windows | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-064 | P2 | act_ui expect and setText outcomes are judged more coarsely | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-065 | P2 | Delivered actions are lost when the successor observation fails or the turn stops mid-batch | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-066 | P2 | Coordinates are not checked against the observed image | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-067 | P2 | Clicking a text field and typing after a click target differently | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-068 | P2 | wait_for timeout returns raw JSON with no successor state | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-069 | P2 | search_ui has no fuzzy ranking, match reasons or paths | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-070 | P2 | expand_ui cannot reach truncated subtrees and is capped at 48 nodes | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-071 | P2 | find_roots ranking, limit and @r stability differ | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-072 | P2 | Missing accessibility gives a raw AT-SPI error instead of setup guidance | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-074 | P2 | Stop Sharing cannot be pressed while the portal chooser is open | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-075 | P2 | Stricter X11 window matching can lose screenshots and coordinate input | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-DOM-005 | P2 | Disconnecting a linked Connected Folder fails when its manifest is missing or names another id | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-006 | P2 | Connecting a registered path whose manifest names another id is refused, where 0.4.1 restores the registry identity | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-007 | P2 | Manifests 0.4.1 accepts (any version, loosely formatted dates) are rejected, so the identity is not carried | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-008 | P2 | Renaming a Connected Folder drops unknown fields from connected-folder.json | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-009 | P2 | Content changes do not update the Connected Folder's updatedAt in the registry or the manifest | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-010 | P2 | Managed deletion requires a direct child of the canonical managed base and refuses other 0.4.1 managed registrations | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-013 | P2 | New Connected Folders do not start in the accent color the fewest others use | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-014 | P2 | Role save has no per-field conflict check against the value when editing began | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-015 | P2 | Clearing one Role field in Customize does not clear it | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-016 | P2 | No way to set or unset per-Connected Folder ignore rules | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-037 | P2 | A damaged complete journal line stops the host from opening the receipt journal | closed | f1b39041 | Released receipt journals open; damage-tolerant reader; replay protection for every readable admission |
| BE-DOM-038 | P2 | A failed terminal receipt write reports an applied act as failed and blocks every later act | closed | f1b39041 | Released receipt journals open; damage-tolerant reader; replay protection for every readable admission |
| BE-DOM-039 | P2 | Deleting a folder in a Connected Folder always moves it to Recently Deleted instead of relying on History | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-040 | P2 | Deleting a file with an unusual mode, extra links or extended attributes sends it to Recently Deleted | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-042 | P2 | A window delete in a Connected Folder is journaled as files.trash with no per-row receipt or undo reference | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-043 | P2 | Copies leave out every .pi and .work-fold folder, not only .amplefile | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-045 | P2 | Deleting a managed Connected Folder on another disk than the state root is refused | closed | 00aeb483 | Managed Connected Folder delete and restore across disks, with fault-injected recovery |
| BE-DOM-046 | P2 | A cross-disk move out of a Connected Folder erases originals History could not cover | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-066 | P2 | History capture has no capture cache, so every capture rehashes every file and every stored blob | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-067 | P2 | A .gitignore over 1 MiB aborts History capture instead of being ignored | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-068 | P2 | History checkpoint failures and oversized-file skips are not reported in the Chat | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-069 | P2 | Full restore stages content inside the Connected Folder instead of the History state directory | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-070 | P2 | Search cursors are unsigned and survive restart | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-071 | P2 | Standard Folder search does not report Connected Folders it passes | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-072 | P2 | Standard Folder search reads files of any size and has no binary-extension or oversized skip | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-073 | P2 | Standard Folder search returns every matching line instead of the first per file | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-074 | P2 | A Smart Search refresh is one transaction, so stopping or quitting loses all its work | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-075 | P2 | A passage that crashes the embedder blocks all further embedding | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-076 | P2 | Smart Search does not pause for low battery or power saver | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-077 | P2 | The AmpleFile Agent's own Chats have no index; my-chats recall is a substring scan | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-078 | P2 | Tree-scope recall groups folders by id instead of best group first | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-082 | P2 | Gitignored files are left out of Smart Search | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-083 | P2 | An unreadable or oversized .gitignore fails the whole index refresh | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-110 | P2 | Requests started by an Automation are never recorded with kind automation | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-111 | P2 | files.add actions record no sources or copied paths, so attachment dispositions are not reported | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-DOM-112 | P2 | Request journals are never compacted and grow without bound between purges | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-113 | P2 | Startup reconciliation skips request records written by 0.4.1 | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-114 | P2 | No sleep or wake handling for Automations | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-115 | P2 | Folder catch-ups are always labelled 'while AmpleFile was closed' | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-116 | P2 | A run that starts before a watch's first look does not take that look first, so an owed catch-up is lost | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-117 | P2 | Created-files handoff copies the live files instead of the post-turn History bytes | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-118 | P2 | Automation Chat steps add their own 'Before/After Automation Chat' History checkpoints | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-119 | P2 | Runs do not check step model pins before the first step | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-120 | P2 | Enable does not recheck the one-time horizon | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-121 | P2 | Run-now on a busy Automation is refused with an error instead of a skipped run | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-122 | P2 | Later hops are not recorded skipped after a failed or stopped hop | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-123 | P2 | Automation receipts journal never rotates | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-124 | P2 | Removing a referenced Connected Folder is refused while a run uses it instead of stopping the run | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-125 | P2 | Folder observer status and next scheduled time are not exposed | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-126 | P2 | Proposal files are capped at 1 MiB and the scan skips the folder and horizon checks | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-PLAT-040 | P2 | agent ask and agent answer have no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-041 | P2 | chat rename has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-042 | P2 | chat snooze has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-043 | P2 | chat archive has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-044 | P2 | chat resume has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-045 | P2 | chat compact has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-046 | P2 | automations stop has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-047 | P2 | automations disable has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-048 | P2 | automations delete has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-049 | P2 | recently-deleted restore has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-050 | P2 | jobs start has no --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-051 | P2 | Wait --timeout is not bounded to 1–2592000 seconds | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-052 | P2 | No AMPLEFILE_CLI_TIMEOUT_MS override | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-053 | P2 | Transport timeout exits 7 instead of 124 and gives no receipts hint | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-054 | P2 | An app crash mid-act is reported as a generic failure | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-055 | P2 | Wire frames are capped at 16 MiB instead of 128/256 MiB | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-057 | P2 | Read verbs print raw JSON instead of readable text | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-058 | P2 | -v and --version flags are missing | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-059 | P2 | help request-id and receipts topics are missing | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-060 | P2 | Command help has no usage lines or descriptions | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-061 | P2 | Setup-only command families are not refused as permissionDenied | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-062 | P2 | --request-id accepts any UUID spelling | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-063 | P2 | Duplicate --request-id refusal lacks detail | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-064 | P2 | --message-file is capped at 1 MiB instead of 16 MiB | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-065 | P2 | --message-file failures use the wrong exit codes | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-066 | P2 | --instructions-file and --command-file are read by the CLI with a 1 MiB cap | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-067 | P2 | agent abort needs --conversation | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-068 | P2 | chat send and agent send take --harness and --model | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-069 | P2 | chat send takes --attach | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-070 | P2 | automations restore is a new verb | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-071 | P2 | files move --to defaults to the Connected Folder root | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-072 | P2 | Ambiguous --connected-folder name exits 2 instead of 5 | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-074 | P2 | Socket directory in shared /tmp can be pre-created by another user | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-075 | P2 | A missing or unreadable path on the command line aborts the whole launch with exit 2 | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-077 | P2 | Single-instance rendezvous lives in a shared /tmp directory another user can pre-create | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-078 | P2 | Rebuild docs say closing the last window keeps the app alive, which Linux code does not do | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-079 | P2 | No 'AmpleFile is still running' notice when the last window closes | closed | 00aeb483 | One-time still-running notice after the last visible window closes |
| BE-PLAT-081 | P2 | Tray item disappears when the Engine retires instead of staying until Quit | closed | cca6f877 | AmpleFile Agent popover parity |
| BE-PLAT-082 | P2 | Tray left click opens the AmpleFile Agent instead of bringing the window forward | closed | cca6f877 | AmpleFile Agent popover parity |
| BE-PLAT-083 | P2 | Nothing keeps the computer from idle-suspending while turns run | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-091 | P2 | A 0.4.1-enabled picker reads On even though its service still runs the 0.4.1 Python portal | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-092 | P2 | Open With → Other Application… picker is missing | closed | 00aeb483 | Open With: lazy, off-thread discovery with MIME cache; 0.4.1 order, errors and single-file launch |
| BE-PLAT-095 | P2 | libsecret is loaded at run time but is not a package dependency | closed | f1b39041 | Preview keys use their own keyring identity with Secret Service and KWallet; libsecret declared in the RPM (DEB build unverified) |
| BE-PLAT-096 | P2 | Hard requirement on Vulkan with no driver dependency or software fallback | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-104 | P2 | Settings → Command Line offers its own Add to Terminal on Linux | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-105 | P2 | User-local amplefile link shadows the released /usr/bin/amplefile | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-106 | P2 | An outdated Skill cannot be removed, and only Update is offered | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-107 | P2 | Skill description has no 'Use when' trigger and does not mention handing work to Workers or undo | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-108 | P2 | Skill omits nested Connected Folder ownership | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-109 | P2 | Skill narrows the refusal rule to busy work | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-110 | P2 | Skill points credentials to 'the installed harness' instead of forbidding them | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-111 | P2 | Skill drops the request-id retry recipe and its at-most-once rule | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-112 | P2 | Skill omits 'Don't loop, poll, or sleep' | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-113 | P2 | Skill omits `chat result`, so it gives no way to read the Worker's reply | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-114 | P2 | Skill does not give the command for answering a Worker's question | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-115 | P2 | Skill omits `agent wait` and `agent result` for AmpleFile Agent work | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-116 | P2 | Skill omits the files verbs (add, move, rename, delete) | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-117 | P2 | Skill omits History list and restore although its description names History | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-118 | P2 | Skill omits Recently Deleted list and restore | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-119 | P2 | Skill has no Automations commands although its description names Automations | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-120 | P2 | Skill omits the rule to enable or write Automations only when the person asks | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-121 | P2 | AGENTS.md describes a Mac-only Electron app and has no Rust contributor guidance | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-122 | P2 | CLI docs describe the Electron broker, act-token.json and kernel, not the Rust transport | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-123 | P2 | `npm run check` and `npm test` are called the complete suite but run no Rust checks | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-124 | P2 | No Linux build, install and release guide for the rebuild | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-125 | P2 | SECURITY.md describes Electron controls and omits the Rust IPC and keyring model | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-126 | P2 | PRIVACY.md has no Linux content although the rebuild reads Linux Trash records and runs Linux Computer Control | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-127 | P2 | No tests for CLI waits | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-128 | P2 | No tests for CLI output when the app is not running or fails to start | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-129 | P2 | Request-id replay is tested at the ledger but not through the CLI | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-130 | P2 | No tests for token minting, refusal of a wrong token, or wire limits | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-131 | P2 | Command Line install and status are untested; only removal has a test | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-132 | P2 | No test checks the Skill's cited commands against the CLI | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-133 | P2 | Single-instance and open-path forwarding have no tests | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| FE-WIN-002 | P3 | Standard Folders are listed in a different order | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-007 | P3 | Sidebar and item menus add Open, Copy Path and Show in System File Manager that 0.4.1 omits on Linux | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-019 | P3 | Sidebar Chats heading shows before any Chat exists | closed |  | empty sidebar without a Chats heading |
| FE-WIN-034 | P3 | Item menu lacks Duplicate | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-038 | P3 | Folder item menu lacks New Folder Here… | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-041 | P3 | Folder item menu lacks Refresh | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-044 | P3 | Copy path items are labeled Copy Path for every kind | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-046 | P3 | Delete is labeled Move to Trash in a Connected Folder | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-047 | P3 | Open item is never Open Folder or Open in Word/Excel/PowerPoint | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-048 | P3 | Copy, Cut and Compress items do not name what they act on | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-049 | P3 | Right-clicking an unselected row does not select it | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-057 | P3 | Empty folder offers no New Folder… button | closed | 00aeb483 | Folder background menu and empty-state New Folder match 0.4.1 |
| FE-WIN-065 | P3 | New Tab is appended at the end instead of after the front tab | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-071 | P3 | Middle-click does not close a tab | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-079 | P3 | File menu lacks Get Info and Ctrl+I works only with the list focused | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-WIN-080 | P3 | No Close Window command | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-081 | P3 | View menu lacks Show Previous Tab and Show Next Tab | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-084 | P3 | Edit menu lacks Select All | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-085 | P3 | Help menu wording and contents differ | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-086 | P3 | File menu adds Open Folder… | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-087 | P3 | File menu adds New File… | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-088 | P3 | File menu adds Save Checkpoint | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-WIN-108 | P3 | Ctrl+F closes search when it is open | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-115 | P3 | Unsupported files say No preview available instead of icon, kind and size | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-116 | P3 | SVG files get thumbnails in icon view | closed | 8a8fdb00 | File window parity, third pass |
| FE-WIN-120 | P3 | Product-parity README still says the pane dividers are not draggable | closed | a604dd1c | File window parity: menus contract, sidebar, search, tabs, eject |
| FE-PANEL-012 | P3 | Agent Chats list has no empty or no-match messages | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-016 | P3 | Pasting a lone link into the empty Agent composer does not stage a link chip | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-020 | P3 | Agent stop is attributed to the main window surface | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-023 | P3 | Agent header lacks the turn harness mark and title tooltip | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-024 | P3 | Agent window has Overview and attachment buttons the popover lacks | closed | cca6f877 | AmpleFile Agent popover parity |
| FE-PANEL-035 | P3 | No 'Draft for Next Message' placeholder or 'Send this draft after the current work finishes.' status | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-048 | P3 | Chat rows have no 'Chat Actions' (…) button | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-049 | P3 | Chat rows have no tooltip or accessible label combining title, folder, and status | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-052 | P3 | Chat header has no 'Runs on <app>' harness mark | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-054 | P3 | Compact Chat button gives no reason when disabled | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-055 | P3 | Context popover lacks 'tokens processed in this Chat', formatted counts, and the meter tooltip | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-057 | P3 | Delegated-work continuations render as plain assistant text instead of a note | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-066 | P3 | No Turn Summary landing on the latest reply | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-068 | P3 | No 'Latest' jump button when scrolled away from the bottom | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-071 | P3 | Running placeholder reads '{Harness} is working…' instead of 'Working…' | closed |  | Working… placeholder |
| FE-PANEL-076 | P3 | A single-choice native question does not send on click | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-079 | P3 | Generated pictures have no Copy action and no retry when loading fails | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-082 | P3 | Rebuild-only: dropping files on the Worker Chat composer attaches them | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-083 | P3 | Rebuild-only: Home/End/PageUp/PageDown move through the transcript | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-084 | P3 | Rebuild-only: the whole transcript loads at once, with no 'Load Earlier Messages' | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-086 | P3 | Rebuild-only: clicking a generated picture opens it | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-090 | P3 | Restoring a version in Version History asks for confirmation; the rebuild never does | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-092 | P3 | History lists every checkpoint instead of the newest 50 | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-093 | P3 | History time labels don't match the reference format | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-095 | P3 | The panel doesn't remember whether Info or History was open | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-098 | P3 | Connect This Folder is offered even at the top of a disk | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-099 | P3 | Selecting a folder doesn't measure its size automatically | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-100 | P3 | The Size row doesn't explain partial counts, and Contains never says 'More than' | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-101 | P3 | A failed size measurement shows only 'Try Again', without 'Couldn’t measure' | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-102 | P3 | Folder sizes aren't remembered for the session | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-103 | P3 | 'Where' shows a full disk path outside Connected Folders | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-104 | P3 | Choosing a search result doesn't describe it in Info | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-115 | P3 | No low-contrast warning | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-117 | P3 | Import accepts any file and checks nothing in the dialog | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-118 | P3 | Customize has no folder preview | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-123 | P3 | The Role is always-open text boxes instead of a view with Edit and entry lists | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-124 | P3 | No ⓘ notes on Role and Instructions | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-125 | P3 | Customize opens as a separate OS window, and each click opens another | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-126 | P3 | Opening Customize from the Smart Search tile reorders the sections instead of scrolling | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-128 | P3 | The main window doesn't repaint until it is focused again after an appearance change | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-PANEL-129 | P3 | Set Up for Me card styling differs | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-133 | P3 | Tour has no empty-state text for Chats | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-PANEL-135 | P3 | 'Choose Another Folder…' in the tour doesn't list Standard Folders | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-136 | P3 | Tour's Open and Connect steps have their own action buttons | closed | 1f91827b | Panel and Worker Chat parity, third pass |
| FE-PANEL-137 | P3 | Tour's Settings step has an extra 'Open Settings…' button | closed | 9585a53c | Panel and Worker Chat parity, second pass |
| FE-SET-005 | P3 | Settings actions give no success confirmation | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-008 | P3 | Icon Credits names different artwork | closed | bab6f4bb | Settings and visuals parity, second pass |
| FE-SET-009 | P3 | Shortcut Keys rows are command names instead of what the key does | closed | b76328ce | Settings and dialog parity |
| FE-SET-010 | P3 | Shortcut Keys lists no search-result keys | closed | bab6f4bb | Settings and visuals parity, second pass |
| FE-SET-011 | P3 | Shortcut Keys lists keys 0.4.1 does not | closed | b76328ce | Settings and dialog parity |
| FE-SET-012 | P3 | Help menu says Keyboard Shortcuts instead of Shortcut Keys | closed | b76328ce | Settings and dialog parity |
| FE-SET-015 | P3 | Antigravity sign-in code field label drops the app name | closed | b76328ce | Settings and dialog parity |
| FE-SET-016 | P3 | Image key conflict message wording differs | closed | bab6f4bb | Settings and visuals parity, second pass |
| FE-SET-018 | P3 | Computer Control sharing button labels differ | closed | b76328ce | Settings and dialog parity |
| FE-SET-023 | P3 | Settings → Search offers Turn Off where 0.4.1 says Stop | closed | b76328ce | Settings and dialog parity |
| FE-SET-024 | P3 | Settings → Search adds Refresh and Update Index actions | closed | b76328ce | Settings and dialog parity |
| FE-SET-030 | P3 | Automation list is a row of buttons instead of a keyboard listbox | closed | b76328ce | Settings and dialog parity |
| FE-SET-031 | P3 | Automation proposal heading and fallback wording differ | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-032 | P3 | Automation delete confirmation wording differs | closed | b76328ce | Settings and dialog parity |
| FE-SET-034 | P3 | Command Line note for packaged Linux installs is worded differently | closed | b76328ce | Settings and dialog parity |
| FE-SET-039 | P3 | File chooser setting always says changes wait for sign-in | closed | b76328ce | Settings and dialog parity |
| FE-SET-040 | P3 | File Manager errors are not shown on the row they belong to | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-041 | P3 | Recently Deleted delete-now confirmation wording differs | closed | b76328ce | Settings and dialog parity |
| FE-SET-042 | P3 | Recently Deleted retention validation wording differs | closed | b76328ce | Settings and dialog parity |
| FE-SET-043 | P3 | Recently Deleted sizes use GiB instead of GB | closed | b76328ce | Settings and dialog parity |
| FE-SET-044 | P3 | Held Recently Deleted items use different wording | closed | b76328ce | Settings and dialog parity |
| FE-SET-050 | P3 | Conflict dialog shows raw ISO dates and kind words | closed | b76328ce | Settings and dialog parity |
| FE-SET-051 | P3 | Conflict dialog says Cancel where 0.4.1 says Stop | closed | b76328ce | Settings and dialog parity |
| FE-SET-053 | P3 | Rename is an inline bar instead of a Rename dialog | closed | b76328ce | Settings and dialog parity |
| FE-SET-054 | P3 | Rename field does not select the existing name | closed | b76328ce | Settings and dialog parity |
| FE-SET-055 | P3 | New Folder in a Standard Folder starts empty instead of 'untitled folder' | closed | b76328ce | Settings and dialog parity |
| FE-SET-056 | P3 | New File is offered where 0.4.1 has none | closed | b76328ce | Settings and dialog parity |
| FE-SET-057 | P3 | Go to Folder lacks the 'Press Return to open' hint | closed | b76328ce | Settings and dialog parity |
| FE-SET-060 | P3 | Rebuild AGENTS.md says Connect Your AI can set the Worker Model | closed | b76328ce | Settings and dialog parity |
| FE-SET-061 | P3 | New Connected Folder is an inline name bar without the 80-character limit | closed | bab6f4bb | Settings and visuals parity, second pass |
| FE-SET-063 | P3 | The file chooser does not show the AmpleFile lockup | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-069 | P3 | Chooser window title lacks the ' — AmpleFile' suffix and is blank when the app sends no title | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-070 | P3 | Chooser window opens at 760×520 instead of 850×550 | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-074 | P3 | Folder-selection chooser labels its button 'Open' instead of 'Select Folder' | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-075 | P3 | Chooser accept button stays enabled when nothing acceptable is selected | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-076 | P3 | Hidden files toggle is a 'Show/Hide Hidden Files' button instead of a 'Hidden files' checkbox | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-081 | P3 | Double-clicking a file in a Save chooser saves immediately | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-083 | P3 | Save chooser's name field is not focused and labelled 'File name' | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-084 | P3 | Chooser shows no 'Loading…' or 'No matching items' state | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-085 | P3 | SaveFiles chooser does not show the names being saved | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-088 | P3 | Accepting an Open selection re-checks the active filter | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-089 | P3 | SaveFile honors a 'directory' option and hides files | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-090 | P3 | Chooser parent button reads 'Up' and stays enabled at the root | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-092 | P3 | Chooser backend never exits after its last dialog | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-093 | P3 | Chooser failures answer 'cancelled' instead of response 2 | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-094 | P3 | Enabling the chooser ignores a failed D-Bus ReloadConfig | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-099 | P3 | The desktop's accent color recolors file-window selection and buttons | closed | bab6f4bb | Settings and visuals parity, second pass |
| FE-SET-100 | P3 | App Font: Default picks Noto Sans/Cantarell instead of the desktop's UI font, and Inter is not bundled | closed | bab6f4bb | Settings and visuals parity, second pass |
| FE-SET-107 | P3 | Settings pages only fade instead of rising in | closed | b76328ce | Settings and dialog parity |
| FE-SET-110 | P3 | Desktop contrast, accent and reduced-motion changes apply only when a window is reactivated | closed | bab6f4bb | Settings and visuals parity, second pass |
| FE-SET-111 | P3 | Icon-only toolbar buttons are filled chips at rest | closed | b76328ce | Settings and dialog parity |
| FE-SET-112 | P3 | Appearance reader accepts v1 and unversioned records and v1 preset collections that 0.4.1 rejects | closed | b76328ce | Settings and dialog parity |
| FE-SET-113 | P3 | visual-design.md describes the Electron stylesheet, bundled Inter and menu and dialog motion the rebuild doesn't have | closed | b76328ce | Settings and dialog parity |
| FE-SET-114 | P3 | application-appearance.md contradicts itself about where preferences are saved | closed | b76328ce | Settings and dialog parity |
| FE-SET-128 | P3 | Trash sort buttons carry no sort direction | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-129 | P3 | File rows describe kind with a Rust debug name and omit Date Modified | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-130 | P3 | Icon view is published as a flat list with no grid rows or columns | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-132 | P3 | Sidebar is one flat list with no section groups or headings | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-135 | P3 | Panel toggle has no pressed state and uses different lower-case labels | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-SET-136 | P3 | Back and Forward vanish from the tree instead of being reported as unavailable | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-137 | P3 | Search field and file list have different accessible names | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-138 | P3 | Path bar crumbs are named 'Copy <full path>' and lack a Path landmark and Open action | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-150 | P3 | Transcript messages are prefixed with raw role names | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-153 | P3 | Send button is named 'Send' instead of 'Send Message' | closed | 6132c33d | Settings and accessibility parity, third pass |
| FE-SET-156 | P3 | Customize color presets do not report which color is chosen | closed | f331f470 | Panel parity (Version History with Compare, Customize identity, icons, colors and appearance files, Info tabs) |
| FE-SET-157 | P3 | Settings page tabs are not inside a tab list | closed | a1b95bb4 | Accessibility and file chooser parity |
| FE-SET-160 | P3 | Errors are announced politely instead of as alerts | closed | 6132c33d | Settings and accessibility parity, third pass |
| BE-ENG-076 | P3 | orchestrator_capabilities always reports runtimeMode full-access | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-077 | P3 | Rebuild doc says every accepted harness turn gets its product tools | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-079 | P3 | job_input description drops the 64 KiB limit and Ctrl-C guidance | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-080 | P3 | job_stop description drops the stop sequence | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-081 | P3 | checklist description and limits differ | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-082 | P3 | worktree description drops how to use the copy | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-083 | P3 | chat_children description differs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-084 | P3 | chat_report description differs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-085 | P3 | chat_handoff description differs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-086 | P3 | chat_ask description differs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-087 | P3 | chat_wait description differs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-088 | P3 | chat_steer description differs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-089 | P3 | chat_stop description differs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-090 | P3 | chat_copy description differs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-091 | P3 | chat_answer description differs | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-092 | P3 | recall is offered with Smart Search off and with a shorter description | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-093 | P3 | Workers get a folder_context tool | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-094 | P3 | Workers get a folder_search tool | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-095 | P3 | The AmpleFile Agent gets a connected_folders tool | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-096 | P3 | tool_search only matches AmpleFile's own catalog by substring | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-097 | P3 | The guides note no longer lists AmpleFile's guides | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-098 | P3 | The Worker identity sentence is worded differently | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-099 | P3 | Standing instructions travel as a system prompt on every turn instead of the first message | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-100 | P3 | An answer continuation is framed as question plus answer text | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-101 | P3 | Each turn adds an <amplefile_context> block with task, request and Chat ids | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-102 | P3 | Claude Code accepts custom compaction instructions | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-103 | P3 | Compaction runs on the last turn's harness, not the chosen one | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-104 | P3 | Setup terminal replaces PATH instead of appending ~/.local/bin | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-105 | P3 | After a window crash the Engine keeps running turns until they drain | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-106 | P3 | Rebuild docs still describe amplefileCall receipts | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-107 | P3 | Rebuild docs describe the TypeScript operations guide and turn context | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-108 | P3 | The model gets raw JSON instead of 0.4.1's guidance sentence | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-109 | P3 | Tool description and parameter schema differ | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-110 | P3 | Names chosen from the prompt differ | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-111 | P3 | Saving into the folder adds a 'Before adding 1 item' History checkpoint | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-112 | P3 | Stop and failure wording for Codex pictures differs | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-114 | P3 | Rebuild-only key handling: stricter validation, keys bound to the profile path, no write-back to secure-settings | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-115 | P3 | The rebuild's docs/image-generation.md still describes 0.4.1 | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-116 | P3 | Shared-screen refusal messages are worded differently | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-117 | P3 | shared_screen kind and Wayland teaching text are offered on X11 | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-118 | P3 | act_ui input validation rules and limits differ | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-119 | P3 | UI condition validation rules differ | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-120 | P3 | inspect_ui fields and capability vocabulary differ | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-122 | P3 | Older stateIds expire on re-observation and after acts | closed | e2ec5623 | Engine parity, third pass |
| BE-ENG-124 | P3 | 'Desktop sharing is off.' appears in X11 sessions | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-125 | P3 | 'Last Check Passed' never appears on Linux | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-126 | P3 | Removing the controlling Chat or Connected Folder does not revoke sharing | closed | b54bab12 | Engine parity, fourth pass |
| BE-ENG-127 | P3 | AmpleFile Agent instructions do not point to Settings → Computer Control | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-128 | P3 | Strict schemas reject extra properties | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-ENG-129 | P3 | Rust-only Take Over control in Settings | closed | 847924a9 | Engine parity (harness permissions, released context, native tool catalog, Computer Control, pictures) |
| BE-DOM-017 | P3 | Pending removal intents in the legacy 'app-state-removed' phase never finish | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-018 | P3 | Disconnecting or deleting a Connected Folder leaves its appearance entry in appearance.json | closed | 00aeb483 | Managed Connected Folder delete and restore across disks, with fault-injected recovery |
| BE-DOM-019 | P3 | Appearance bannerName is not trimmed or lower-cased on read | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-020 | P3 | Role validation messages differ | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-021 | P3 | Role refusals for malformed, unreadable or newer-version files use different messages and categories | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-022 | P3 | Ignore patterns are matched with gitignore semantics instead of 0.4.1's glob rules | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-023 | P3 | The index's watch budget is a fixed 8192 per profile, not a share of the kernel's inotify allowance per Connected Folder | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-025 | P3 | Managed-delete refusal for nested registrations uses a different message | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-026 | P3 | Connect refusal messages differ (filesystem root, link, duplicate identity, pending removal, app data) | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-031 | P3 | Rebuild docs claim Role edits are checked per field against the original value | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-032 | P3 | Rebuild docs claim new Connected Folders start in the color the fewest others use | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-047 | P3 | Receipts carry no detail text | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-048 | P3 | Recently Deleted 'uncovered' records the whole item with one synthetic reason instead of each skipped file | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-051 | P3 | Delete Now in Recently Deleted needs a separate review digest step | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-052 | P3 | Retention purge and Delete Now erase very large trees instead of holding them | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-053 | P3 | Recently Deleted size measurement budget differs | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-054 | P3 | Restoring from Recently Deleted is refused while the Connected Folder has unfinished work | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-056 | P3 | Transfer selection limit is 10,000 items instead of 5,000 | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-060 | P3 | A cross-disk move keeps the original when owner, group or link count differ | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-062 | P3 | Cross-disk transfers keep a persisted recovery note and hold interrupted transfers at startup | closed | 4a5030b5 | Intentional cross-filesystem Cut journal documented |
| BE-DOM-086 | P3 | Undoing a Worker turn collapses three distinct refusals into one and labels its safety point differently | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-087 | P3 | Connected Folder search page budgets and limits are smaller than 0.4.1 | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-088 | P3 | Search validation errors are merged into one message | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-090 | P3 | Text logs with null characters are treated as binary | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-091 | P3 | Search silently skips non-UTF-8 filenames | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-092 | P3 | Chat search previews lack ellipses and trimming, and long records are cut at 8 MiB | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-096 | P3 | Chat transcript indexing bounds differ | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-097 | P3 | Large JSON/JSONL exports are not partially indexed | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-098 | P3 | Markdown hits do not carry their heading | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-099 | P3 | Index walk coverage does not say which bound stopped it | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-101 | P3 | Smart Search preferences without version 2 are read instead of ignored | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-102 | P3 | Disabled-folder recall wording differs | closed | d25a6a92 | Domain parity, fourth pass |
| BE-DOM-127 | P3 | Question choices are not checked for line breaks or repeats | closed | ca2f2a81 | Domain parity, third pass |
| BE-DOM-129 | P3 | Replacement file at a vacated name and renamed-and-edited files are not counted as new | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-130 | P3 | {{trigger.changedFiles}} is accepted with a non-folder trigger | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-131 | P3 | Stop does not record which hop tasks it aborted | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-132 | P3 | Partly done steps do not mark the run or give the step's report as detail | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-133 | P3 | Saved folder snapshots are never removed | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-134 | P3 | Catch-up runs after restart are labelled scheduled, with no stagger, and an overlapping slot runs late | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-135 | P3 | Run-now refusal wording does not distinguish off, suspended and completed | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-DOM-136 | P3 | Ready-made Automations are not chosen or ordered by the folder's model | closed | ce057a9b | Domain parity, second pass |
| BE-DOM-139 | P3 | Automation declaration digest canonicalizes differently from 0.4.1's stable JSON digest | closed | 53bed2e7 | Domain parity: Automations, requests, History and folder removal |
| BE-PLAT-137 | P3 | Wait timeout message does not say how to resume | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-138 | P3 | Wait polls status every 250 ms instead of every 2 s | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-139 | P3 | No AMPLEFILE_CLI_APP override | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-141 | P3 | Human output does not neutralize terminal control characters | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-142 | P3 | JSON replies are one compact line instead of indented JSON | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-143 | P3 | --help ignores --json | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-144 | P3 | Unknown help topic is an error instead of general help | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-145 | P3 | amplefile --json alone is a usage error | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-147 | P3 | receipts show allows --id equal to its own --request-id | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-148 | P3 | --message-file - reads standard input | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-149 | P3 | agent ask accepts --to | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-150 | P3 | automations status does not require --run | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-151 | P3 | requests checklist is a new verb | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-152 | P3 | harness probe is a new verb | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-154 | P3 | Unavailable-app message wording differs | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-155 | P3 | --connected-folder is not trimmed and its not-found message is generic | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-156 | P3 | chat list is a new verb beside chats list | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-157 | P3 | Read-only act verbs accept --parent-task | closed | f1b39041 | --parent-task lineage verified through the real CLI across restart, with 0.4.1 refusal and exit 5 |
| BE-PLAT-158 | P3 | Act-lane token outlives the interactive app | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-160 | P3 | file:// URIs on the command line are refused instead of opened | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-161 | P3 | Unknown command-line switches and the -- terminator are treated as paths and abort the launch | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-162 | P3 | No cap of 8 windows per open request | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-163 | P3 | Duplicate paths in one launch open duplicate windows | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-164 | P3 | Opening a hidden .amplefile or .pi folder from outside is not refused | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-166 | P3 | --agent, --new-window and --quit launch switches exist only in the rebuild | closed | cca6f877 | AmpleFile Agent popover parity |
| BE-PLAT-167 | P3 | Tray menu lacks Open AmpleFile and Check for Updates and adds New Window | closed | cca6f877 | AmpleFile Agent popover parity |
| BE-PLAT-168 | P3 | Tray shows a generic theme folder icon instead of the AmpleFile icon | closed | cca6f877 | AmpleFile Agent popover parity |
| BE-PLAT-169 | P3 | Tray tooltip does not say how many tasks are working | closed | cca6f877 | AmpleFile Agent popover parity |
| BE-PLAT-170 | P3 | Rebuild Automations doc claims wake handling the code does not have | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-171 | P3 | FileManager1 paths are not normalized or resolved before opening | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-172 | P3 | FileManager1 silently drops calls beyond 10 in 10 seconds | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-175 | P3 | Themed app icons for Open With menus are missing | closed | 00aeb483 | Open With: lazy, off-thread discovery with MIME cache; 0.4.1 order, errors and single-file launch |
| BE-PLAT-176 | P3 | Open Terminal Here ignores a $TERMINAL value that carries arguments | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-177 | P3 | Open Terminal Here does not recheck the folder before launch or apply place path policy | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-178 | P3 | Terminal launch failures show the raw OS error | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-179 | P3 | Keys entered in the rebuild live only in the keyring, invisible to 0.4.1 on rollback; removal deletes 0.4.1's records | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-182 | P3 | AMPLEFILE_STATE_DIR moves the desktop profile in the rebuild | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-186 | P3 | Display backend preference differs: X11 via XWayland in 0.4.1, native Wayland in the rebuild | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-190 | P3 | RPM does not require xdg-desktop-portal | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-191 | P3 | Tesseract is a hard dependency | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-193 | P3 | Desktop entry lacks GenericName and Keywords and uses different Categories, Comment and Exec field code | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-194 | P3 | Only a 256-pixel PNG icon is shipped | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-195 | P3 | Package metadata identifies a local development build | closed | dc6d694b | CLI and platform parity, second pass |
| BE-PLAT-197 | P3 | Uninstalling leaves user-level command links and registrations pointing at removed files | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-198 | P3 | Removing a Skill leaves its empty folder | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-199 | P3 | Add Skill is offered even when Claude Code or Codex is not installed | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-200 | P3 | Add Skill refuses to overwrite a foreign SKILL.md | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-201 | P3 | Command Line status fails with developer wording when the CLI is missing | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-202 | P3 | Skill weakens the instruction to prefer AmpleFile verbs over raw file tools | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-203 | P3 | Skill omits 'No command reaches the computer's Trash' | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-204 | P3 | Skill omits the chat wait semantics and options | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-205 | P3 | Skill's 'Look around' commands are reduced to context and connected-folders list | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-206 | P3 | Skill names Connected Folders by id only | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-207 | P3 | Skill omits search | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-208 | P3 | Skill omits the Report section | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-209 | P3 | Skill's help pointer gives no topic examples | closed | f1b39041 | Side-by-side Skill and command: preview names amplefile-native, released Skill preserved byte for byte, 0.4.1 Skill content |
| BE-PLAT-210 | P3 | CONTRIBUTING has no Rust toolchain or cargo instructions and says a Mac is required | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-211 | P3 | README calls AmpleFile a Mac app and drops the Linux preview section | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-212 | P3 | SECURITY.md drops the FileManager1 exposure statement although the rebuild implements FileManager1 | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-213 | P3 | Package README says the package contains licenses but ships only the project and model licenses | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-214 | P3 | status.json PKG-01 lists the reference as pending although 0.4.1 ships a signed RPM through dnf | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-215 | P3 | Status item and still-running notice have no tests | closed | 00aeb483 | One-time still-running notice after the last visible window closes |
| BE-PLAT-216 | P3 | File chooser portal backend has no tests | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-217 | P3 | Folder-default set and restore and service-file handling are untested | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| BE-PLAT-219 | P3 | AppImage CLI dispatch is untested | closed | dfaec2d7 | CLI, launch and Linux integration parity |
| FE-WIN-110 | P1 | Files cannot be dragged out to other apps | blocked | 00aeb483 | GPUI 0.2.2 has no outbound drag source on X11 or Wayland; design in product-parity/outbound-drag |
| BE-ENG-007 | P1 | Workers have no browser page management tools (browser_tabs, browser_open, browser_navigate, browser_close) | blocked | 847924a9 | Browser tools: declared scope cut |
| BE-ENG-008 | P1 | Workers have no browser page reading tools (browser_read, browser_screenshot, browser_evaluate, browser_wait) | blocked | 847924a9 | Browser tools: declared scope cut |
| BE-ENG-009 | P1 | Workers have no browser page input tools (browser_click, browser_hover, browser_drag, browser_type, browser_press, browser_scroll) | blocked | 847924a9 | Browser tools: declared scope cut |
| BE-ENG-010 | P1 | Workers have no browser files tools (browser_upload, browser_downloads) | blocked | 847924a9 | Browser tools: declared scope cut |
| BE-ENG-011 | P1 | Workers have no browser dialogs tools (browser_dialog) | blocked | 847924a9 | Browser tools: declared scope cut |
| BE-PLAT-035 | P1 | Desktop entry has a different file name, name, icon id and WM class | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |
| BE-PLAT-036 | P1 | Changing the desktop id leaves existing pins and the folder default pointing at the old entry | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |
| FE-WIN-026 | P2 | Built-in Browser pane and toolbar Browser button are not in the rebuild | blocked | a604dd1c | Browser pane: declared scope cut |
| FE-WIN-037 | P2 | Item menu lacks Attach to Chat | invalid |  | 0.4.1 never shows this item: itemMenuCapabilities and selectionMenuCapabilities always return attach:false and upload:false (web-local/src/components/file-manager/file-manager-menus.ts) |
| FE-WIN-040 | P2 | No Add Files Here… | invalid |  | 0.4.1 never shows this item: itemMenuCapabilities and selectionMenuCapabilities always return attach:false and upload:false (web-local/src/components/file-manager/file-manager-menus.ts) |
| FE-SET-020 | P2 | Settings → Search shows no indexing progress or time estimate | blocked | b76328ce | Blocked in the settings lane; see product-parity/settings/README.md |
| FE-SET-102 | P2 | Title-bar window buttons ignore the desktop's button layout | invalid |  | The register expected both buttons on the left for close:minimize; 0.4.1 treats the colon as the boundary between sides, and the preview matches 0.4.1 |
| FE-SET-159 | P2 | No interface zoom; text size tops out at 1.2× | blocked | a1b95bb4 | Whole-window text scaling across fixed-pixel and rem layouts |
| BE-ENG-041 | P2 | Steering a Copilot turn is refused | invalid |  | 0.4.1's Copilot adapter disables interrupt/restart steering and refuses live steering, so the finding's acceptance check contradicts the release |
| BE-DOM-079 | P2 | Binary Word and PowerPoint files (.doc, .ppt) are not indexed | blocked | ca2f2a81 | Needs a packaged document reader, decoder or OCR model |
| BE-DOM-080 | P2 | Pages, Numbers and Keynote files are not indexed | blocked | ca2f2a81 | Needs a packaged document reader, decoder or OCR model |
| BE-DOM-081 | P2 | No second label-detection pass for pictures without OCR text | blocked | ca2f2a81 | Needs a packaged document reader, decoder or OCR model |
| BE-PLAT-076 | P2 | A launch carrying --amplefile-cli-request is refused as a path instead of being answered | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |
| BE-PLAT-088 | P2 | Open Folders with AmpleFile treats the 0.4.1 desktop entry as another app | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |
| BE-PLAT-093 | P2 | Folders added to the sidebar (sidebar-folders.json) are not read | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |
| BE-PLAT-094 | P2 | No /usr/bin/amplefile-desktop launcher | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |
| FE-SET-105 | P3 | Menus and popovers appear without the grow-in and fade-out | blocked | b76328ce | Blocked in the settings lane; see product-parity/settings/README.md |
| FE-SET-106 | P3 | Controls change state instantly and buttons do not settle to 96% when pressed | blocked | b76328ce | Blocked in the settings lane; see product-parity/settings/README.md |
| FE-SET-108 | P3 | Copied-check pop, activity dot pop-in and reply-landed ring are missing | blocked | b76328ce | Blocked in the settings lane; see product-parity/settings/README.md |
| FE-SET-109 | P3 | Going into or out of a folder does not slide the contents | blocked | b76328ce | Blocked in the settings lane; see product-parity/settings/README.md |
| BE-DOM-095 | P3 | AVIF pictures are not read for text | blocked | ca2f2a81 | Needs a packaged document reader, decoder or OCR model |
| BE-PLAT-183 | P3 | Saved window placements (window-state.json) are not carried over | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |
| BE-PLAT-184 | P3 | Linux Open Recent (recent-connected-folders.json) is not read | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |
| BE-PLAT-185 | P3 | desktop-preferences.json (picker folder, notice once-flag) is not read | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |
| BE-PLAT-196 | P3 | Artifact file names and RPM release field differ from the released scheme | blocked | dfaec2d7 | Needs the released identity; blocked by the side-by-side decision |

## Deferred

2026-12-08: the Rust rebuild stays a side-by-side preview with its own profile, package, command and app id. These findings only matter when it takes over the released identity, so they are deferred until that decision changes.

| ID | Severity | Finding | Why deferred |
| --- | --- | --- | --- |
| BE-ENG-001 | P0 | Image keys saved under KWallet in 0.4.1 cannot be restored | migrating the released app's image keys only matters when taking over its profile |
| BE-ENG-002 | P0 | GNOME libsecret key migration has never been checked against a real 0.4.1 record | migrating the released app's image keys only matters when taking over its profile |
| BE-PLAT-001 | P0 | Default profile is 'AmpleFile Rust Development', not the released ~/.config/AmpleFile | side-by-side preview keeps its own profile |
| BE-PLAT-002 | P0 | RPM has a different package name and no Obsoletes, Provides or Conflicts, so dnf never moves amplefile-desktop to the rebuild | side-by-side preview keeps its own package name |
| BE-PLAT-003 | P0 | Application and package version is 0.1.0, lower than the released 0.4.1 | side-by-side preview keeps its own version line |
| BE-PLAT-004 | P0 | RPM does not enrol the computer in the signed dnf repository | no dnf repository for the preview |
| BE-PLAT-005 | P0 | RPM is unsigned and there is no signing step | preview packages stay unsigned local builds |
| BE-PLAT-033 | P1 | No repository metadata generation, signing or publication lane | no repository publication lane for the preview |
| BE-PLAT-034 | P1 | Package installs /usr/bin/amplefile-native, not /usr/bin/amplefile, while the Skill and docs tell agents to run `amplefile` | the preview keeps its own command, amplefile-native |
| BE-PLAT-037 | P1 | No restart offer when dnf replaces the installed app | no dnf-driven replacement of the released app |
| BE-PLAT-103 | P1 | About's Updates row is fixed text with no status, action or error | no update channel for the preview |
| BE-PLAT-087 | P2 | FileManager1 and Open Folders do not recognise a 0.4.1 setup after upgrade | no in-place upgrade from a 0.4.1 setup |
| BE-PLAT-100 | P2 | No sidebar update indicator | no update channel for the preview |
| BE-PLAT-102 | P2 | After an upgrade, newly spawned helpers come from the new package while the window and Engine stay old | no in-place package upgrade of a running app |

## Slice notes

### FE-WIN

The file window as a person uses it: sidebar (places, Connected Folders, drives, Chats list, foot), toolbar, folder tabs, windows, list and icon views, menu bar and context menus, keyboard shortcuts, search UI, Trash and Recents views, drag and drop, clipboard, file-job progress, Preview and thumbnails, compared with linux-0.4.1.

Not covered:

- Conflict (taken names) dialog, Go to Folder sheet, rename and delete confirmations: FE-SET per the brief; noted only that conflicts open in a separate 'Resolve File Conflicts' window (crates/amplefile-desktop/src/transfers.rs:347).
- Accessibility (AT-SPI row counts, labels): FE-SET.
- Info, History, Customize, Worker Chat and the Connect This Folder card: FE-PANEL.
- Move/copy/undo semantics behind the window's verbs (cross-disk rules, History restore points, Recently Deleted): BE-DOM; only the window-visible side is recorded here.
- Open Terminal Here's terminal selection ($TERMINAL with arguments) and FileManager1/handed-folder plumbing: BE-PLAT.
- Runtime behavior was not observed: per the brief neither app was launched; every finding is from source.
- macOS-only items (Quick Look, packages, Finder reveal) are excluded.

Already fixed when audited:

- The file clipboard only puts file:// text on the clipboard, and paste only accepts it; the amplefile-clipboard crate is unused (now used for X11 and Wayland with x-special/gnome-copied-files, text/uri-list and the KDE cut marker: crates/amplefile-desktop/src/file_clipboard.rs:19, crates/amplefile-clipboard/src/lib.rs:12).
- Item and Action menus lack Customize, and there is no Disconnect / Delete Connected Folder (both added while this audit ran: crates/amplefile-desktop/src/folder_actions.rs:10, used by the sidebar Connected Folder menu at views.rs:237 and the Action menu at views.rs:621).
- Trash opens in its own window instead of inside the tab (now a SpecialPlace in the tab: crates/amplefile-desktop/src/recents.rs:32).
- Icon view has no sort control (not a mismatch: 0.4.1 also offers sort headings only in List view, web-local/src/components/file-manager/FileManagerView.tsx:1760).
- Action menu lacks Settings… (not a mismatch for 0.4.1: its Action menu has no Settings item, desktop/src/connected-folder-context-menu.ts:47; Customize and Disconnect remain open as FE-WIN findings).

### FE-PANEL

Right panel and conversation UI: Info, History and file versions, Customize Connected Folder, Worker Chat (composer, attachments, mentions, model and context controls, transcript, lifecycle, child Chats, questions), the AmpleFile Agent surface and overview, Set Up for Me, folder suggestions and the product tour.

Not covered:

- Tour spotlight placement, the full set of Model-step setup buttons and the Info/History slide animation were not compared (code reading only; neither app was launched).
- Visual styling of chat bubbles, Markdown rendering details and theming are left to FE-SET.
- The tray menu items and Agent-window app id belong to BE-PLAT; the Browser pane and its Worker marker are the declared scope cut owned elsewhere.
- Host- and engine-side behavior behind steer, queue, archive and compaction was checked only far enough to show the window does not use it (BE-ENG and BE-DOM own the rest).

Already fixed when audited:

- Smart Search Related (similar to selected file) is missing from Info

### FE-SET

Settings (shell and every pane), modal dialogs and sheets (conflicts, Go to Folder, rename, new folder, delete and disconnect confirmations, Version History, Connect Your AI), the AmpleFile file chooser, visual design and theming, user-visible copy and terminology, and accessibility across all surfaces, comparing linux-0.4.1 with the rebuild working tree.

Not covered:

- The built-in Browser pane and its dialogs (Leave This Page?, Clear Browsing History?) — declared scope cut, recorded by the owning slice.
- Customize Connected Folder and Settings → Appearance preset/preview content beyond theming tokens — the Customize dialog belongs to FE-PANEL.
- Nothing was run: no rendering, screen-reader or Orca session; accessibility findings come from reading the AccessKit tree builders and the reference ARIA, not from live AT output.
- macOS-only Settings content (Mac Computer Control permissions, close-to-tray which 0.4.1 supports only on Windows) — excluded by the brief.
- Skills & Extensions dialog — described in AGENTS.md but absent from the linux-0.4.1 web UI, so there is nothing to compare.

Already fixed when audited:

- AI Models uses a table rather than the two scope buttons described in the docs (0.4.1 also uses the two-column table; not a rebuild gap)
- Settings → Command Line hides Add to Terminal on packaged installs (0.4.1 offers no Add to Terminal on Linux either; only wording differs, see FE-SET finding on the packaged note)
- Accessibility coverage missing for the Trash window (Trash rows are exposed as multiselectable options with Put Back / Empty Trash… / Delete Immediately… buttons; crates/amplefile-desktop/src/accessibility.rs:560). The Empty Trash and Delete Immediately confirmation dialogs are still a finding.

### BE-ENG

Engine and harnesses: per-vendor launch and runtime/permission modes, approvals and interactions, install/sign-in/update, model choices, turn lifecycle, Stop, steering, compaction, attachments, the Worker and AmpleFile Agent tool catalog tool by tool (browser tools included), delegation tools, instructions and turn context, image generation and Computer Control.

Not covered:

- The upstream T3 Code Engine that 0.4.1 pins is not in either tree. Its provider drivers, the schemas and limits of delegate_task, task_status, task_cancel and the amplefile_engine_thread_* tools, the title-generation prompt, provider update internals and model discovery were compared only through AmpleFile's scripts/engine-edits.mjs, scripts/engine-overrides and its projections in src/local/engine.
- No live harness turns were run (read-only audit), so vendor protocol behavior is judged from code on both sides.
- Background job internals, request/question records and receipts are left to BE-DOM; the Settings UI for harness setup and model pickers to FE-SET and FE-PANEL.
- macOS-only Computer Control helper and signing paths.

Already fixed when audited:

- Claude Code starts with --permission-prompt-tool stdio and no permission mode: fixed. claude_permissions.rs now passes --permission-mode default plus --allow-dangerously-skip-permissions and selects bypassPermissions before the first message (crates/amplefile-engine/src/claude_permissions.rs:80-96). The remaining fallback to Auto/Default is recorded separately.
- Codex thread/start and thread/resume carry no approval or sandbox policy: fixed. turn/start now sends a granular approval policy and sandboxPolicy dangerFullAccess on every turn (crates/amplefile-engine/src/protocol.rs:103-117). The opt-in to MCP elicitations is recorded separately.
- Engines orphaned by a crashed window run forever: fixed. The desktop holds a shared profile lock and the Engine retires when it is released and the Engine is idle (crates/amplefile-host/src/desktop_lifetime.rs:33-89).
- Claude Code installs through a terminal running curl claude.ai/install.sh: not a gap. 0.4.1 does the same (src/shared/harness-setup.ts:3, src/shared/harness-setup.ts:16-18, desktop/src/open-terminal.ts:58-75).
- Copilot and Pi sign in through a terminal, which 0.4.1 rejects: not a gap. 0.4.1 refuses the managed sign-in action but opens the same terminal sign-in (src/shared/harness-setup.ts:16-18, desktop/src/open-terminal.ts:62-65).

### BE-DOM

Domain services of linux-0.4.1 against the rebuild: Connected Folder identity, registry, nesting, Role, ignore rules and state root; file operations, cross-disk moves, conflicts, system Trash, Recently Deleted and the act ledger; History capture, restore and retention; folder, Standard Folder and Chat search, Smart Search indexing, extraction, OCR and recall; requests, questions, answers and waiting; Automations (declarations, schedules, folder triggers, follow-up rules, limits, store); jobs.

Not covered:

- Line schema inside portable .amplefile/conversations/*.jsonl logs: only the folder path and file names were compared (engine and panel slices own the line format).
- Whether the AmpleFile Agent's child-file reports apply connected-folder-file-visibility.ts as 0.4.1 does: this runs through agent routes (BE-ENG).
- Archive Extract and the zip writer were not compared line by line; formats, path-traversal refusal, password refusal and Pi-instruction naming looked closely ported. Only Compress's item limit is recorded.
- 0.4.1 PDF reader internals (page recovery, OCR trigger heuristics), Office XML bounds, embedder calibration and self-test, and the vector cache: only their headline limits were compared, and those match.
- Byte-for-byte equality of the Automation declaration digest on a real 0.4.1 store needs a run; the audit is read-only (code difference recorded as a finding).
- Managed worktrees were not given their own findings beyond what the jobs and requests pass covered.
- Full file-operation matrix (status.json FILES-01) was not run end to end; it was compared from code, and each gap found is its own finding.

Already fixed when audited:

- Request lineage: Connected Folder create/register and other act paths take no --parent-task (now carried and recorded through perform_attributed in crates/amplefile-host/src/lineage.rs)
- Request action trail is never recorded (record_action now appends landed acts)

### BE-PLAT

The installed amplefile CLI (every verb, flag, default, JSON envelope, exit code and error message) and its transport, act token and receipts; Settings → Command Line and the outside-agent Skill; host lifecycle (single instance, open paths, quit, tray, still-running notice, sleep and wake); secrets storage; profile and upgrade compatibility; Linux OS integration (FileManager1, portal, MIME and desktop entries, icons, terminal, Open With); packaging, signing, updates and About; rebuild docs; and test-suite coverage for these areas.

Not covered:

- CLI per-verb JSON data shapes were compared field by field only where the rebuild's contract workloads (benchmarks/native/contracts: reads, effects, chats) do not already compare them; the rebuild's response bodies for other verbs were spot-checked, not enumerated. Verb-level parsing, flags, defaults, exit codes and error text were compared for every verb.
- The 0.4.1 per-verb human renderers (humanActOutput, about 700 lines) are recorded as one gap rather than line by line.
- Nothing was built, installed or run (read-only rules): package contents were read from the spec and example sources, and the rebuild's recorded RPM/AppImage install receipts were not re-verified.
- Per-file format compatibility of shared profile records (connected-folder-registry.json, requests/, automations/, recently-deleted/, History objects, conversations, smart-search, appearance.json, management/): only checked that the rebuild reads the same paths; format-level upgrade belongs to BE-DOM (the rebuild's own PROFILE-01 evidence covers Chats, requests, Worker model, History and receipts only).
- Computer Control helper installation and lock/VT handling inside native/linux-wayland (BE-ENG); the rebuild helper has its own logind lock monitor.
- X11 clipboard helper process (FE-WIN clipboard).
- File picker portal UI and option handling (FE-SET); only service-file and upgrade behaviour covered here.
- Whether Electron's libsecret 'application' attribute is exactly 'AmpleFile' (the rebuild's migration lookup assumes so) could not be confirmed read-only.
- Autostart: neither side has one, so no finding.
- Nothing was built or installed (read-only rules), so the rebuild's recorded RPM/AppImage install and upgrade receipts (benchmarks/native/linux-rpm.json, packages/*.json) were not re-verified. Package contents were read from the spec and example sources.
- macOS packaging (local_macos.rs, macos-info.plist, Mac identity) is excluded by the brief.
- rebuild tests/ holds the copied Electron test suite for the Electron sources still in the tree. It was not treated as coverage of the Rust crates.

Already fixed when audited:

- In status.json UPGRADE-01, the reference status text is a copy of the Rust one (an uncommitted change in benchmarks/native/status.json now gives the reference its own text).

