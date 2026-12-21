# Native Rust development

The native candidate uses a GPUI window, an AmpleFile Engine written in Rust, and a Rust CLI. The development profile defaults to **AmpleFile Rust Development** in the platform configuration directory. Linux distribution builds use the released package, desktop entry, CLI and profile. Local development keeps its own profile, app ID and command. Linux parity is measured against 0.4.1. The in-app Browser pane is deferred. The Electron source and its fixtures remain in this checkout for comparisons. [Rust on Apple silicon](native-macos.md) covers the Mac package, smoke profile, CLI, updater and release checks.

In a Connected Folder, Info asks the folder’s saved model for up to four requests and matching ready-made Automations. It uses the saved Worker Model only when the folder has no override. If the selected model is missing, unavailable or fails, Info offers standard requests and templates without trying another model. The request includes the visible folder’s items, short text excerpts allowed by its ignore rules, recent Chat titles and requests, its Role and Worker instructions.

Returning to Info during the same session shows the last suggestions for that folder immediately while the Engine checks for updates. Selecting a suggested request sends it to a new Worker Chat. **Generate Automation Ideas** is available when the message box is empty and there are no attachments being checked or ready to send. Enabling an Automation creates its normal declaration. Existing Automations remain available when the model recommends other templates.

## Build and open a folder

On Fedora x86_64, GPUI uses the platform's Vulkan driver and Wayland or X11. Building it needs the development libraries for Fontconfig, FreeType, xkbcommon, xkbcommon-x11, Xcursor, Xfixes, and Xrandr, plus the usual Rust and C build toolchains. Build the desktop, Engine and CLI into the same directory. The full Smart Search configuration also uses the separate document reader, embedding worker and model assets. The window locates its Engine there and the Engine supplies that directory's CLI to Workers.

```sh
python3 scripts/fetch-reader-models.py
cargo build --locked --workspace -j 3
scratch=$(mktemp -d /tmp/af-dev.XXXXXX)
export AMPLEFILE_DESKTOP_STATE_DIR="$scratch/profile"
export AMPLEFILE_CLI_STATE_DIR="$scratch/profile"
mkdir "$scratch/Test folder"
target/debug/amplefile-desktop "$scratch/Test folder" &
```

Once the window opens, connect the disposable folder from the same shell.

```sh
target/debug/amplefile connected-folders register --path "$scratch/Test folder" --json
target/debug/amplefile connected-folders list --json
```

The window starts the Engine for that profile. Closing the last file window on Linux releases the window process and keeps the Engine available. The first close that leaves no AmpleFile windows shows **AmpleFile is still running** through the desktop notification service, including on desktops without a visible tray. Opening AmpleFile again brings back a window and reattaches to that Engine. File → Quit saves the desktop session and gives the Engine up to three seconds to acknowledge Quit and retire. The Linux desktop uses that path for SIGTERM, logind’s shutdown notification and a committed GNOME logout. The desktop can finish quitting while a busy Engine settles accepted work. A cancelled GNOME logout leaves the session running. A normal Quit unregisters the desktop from the GNOME Session Manager. While a turn is running, the Engine asks logind for a sleep inhibitor for the running AmpleFile installation and releases the descriptor when the work ends. After a crash, the Engine finishes accepted work and then exits when idle. [Last-window notice checks](../benchmarks/native/product-parity/still-running/README.md) [Engine lifetime and crash checks](../benchmarks/native/engine/lifetime/README.md) The CLI reads context even when the app is closed. Acts need a running interactive session. CLI acts use a request UUID and leave a receipt. `amplefile-native receipts show --id` looks up an act in the current preview profile. An installed AI coding harness owns its own sign-in and executes its vendor protocol in a separate process.


Pass a path or a local file URI to the desktop to open it in the front
window. When a launch names several files in one folder, the folder opens once
with the first file selected. Each additional folder opens a new window, up to
eight folders per launch. A secondary launch has up to 30 seconds to reach the
running window and receive acknowledgment for its queued request.
`--new-window` opens a separate file window, `--agent` opens the AmpleFile
Agent, and `--quit` closes the preview and its Engine. On graphical launches,
the Engine can find tools configured by the user's login shell. Set
`AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1` to use the inherited environment.
[Isolated window check](../benchmarks/native/product-parity/launch-paths.md)

An outside agent can pass `--parent-task` to attribute a supported command to a live turn. `chat send` links its new request to that turn. The parent and child records survive a restart, and `agent status` reports how recorded acts placed attached files. See the [CLI parent-task run](../benchmarks/native/product-parity/compat/parent-task.md).

A Worker accepts files dropped onto its message box. Each file appears in the draft and can be removed before sending.

The file window keeps folder tabs immediately below its toolbar. Opening
Search expands the toolbar field, with scope controls above the results.

Click a segment in the path bar to copy its absolute path. Double-click a folder to open it, or right-click to open it in another tab or window. **Go to Folder** (Ctrl+Shift+G on Linux) opens a path field. The arrow keys select a completion, Tab fills it in, and Return opens it. Opening a file path selects the file in its containing folder.

### Linux accessibility and the file chooser

Native controls publish role, name, state, focus and activation with their
GPUI elements. The file window collects those descriptions from the painted
controls. The guided tour, Version History, Info and History content, Worker
and AmpleFile Agent Chats, and model and Context controls use that
collection. The root announces window errors and operation failures
assertively and other operation notices politely, including during Search,
in Trash and Recents, and in the AmpleFile Agent. Customize uses the file
window's dialog collection.
Settings uses the same modal tree. Its page tabs, keyboard focus, inputs,
model selectors, Limits, Automation actions and status messages come from
the painted controls. Masked provider credentials expose an editable field
without publishing its contents. A failed refresh keeps available Search
folder rows, Image Provider rows, models, and Recently Deleted retention
visible beside the read alert. Without a loaded result, the pane avoids a
false empty state. Appearance and saved presets explain their read
failures without a retry button.

The front modal exposes its own controls and focus. File-window menus and
the chooser publish command rows, disabled states, checkboxes for toggles,
radio items for choices, and the focused item. The arrow keys, Home and End
move between enabled commands.
Escape returns focus to the trigger. The Linux AccessKit bridge publishes
popup, expansion and autocomplete states through AT-SPI. Go to Folder
also emits an active-descendant event when its highlighted suggestion changes.
The Action, item, folder and drive menus share the file window's menu surface
and rows. The shared UI also draws model and Context popovers, notices, tooltips
and the tour. [Overlay measurements and window captures](../benchmarks/native/product-parity/ui-menus/README.md)
The Linux title bar puts the AmpleFile icon and name before the application
menu. The guided tour shades the file window below the menu bar.
[File-window polish and paired captures](../benchmarks/native/product-parity/ui-leftovers/README.md)
**View → Actual Size**, **Zoom In**, and **Zoom Out** adjust the shared
content scale of Linux file windows and the Agent. New windows open at
the current scale. Ctrl+0 resets it to exactly 100%. Ctrl+Plus and
Ctrl+Minus adjust it by half a Chromium zoom level between 25% and 500%.
Layout, pointer targets, and accessibility geometry use the same scale.

The [AT-SPI](../vendor/accesskit_atspi_common/PATCHES.md) and
[macOS](../vendor/accesskit_macos/PATCHES.md) AccessKit patch records pin
the upstream sources and document the checks for unrecorded changes.
On macOS the table reports the logical row and column counts, the rows
currently drawn and their selection. Icons exposes the selected file cells
separately. Info exposes file details and the names in a multiple selection
as static text.

The file window compares its collected tree with the previous frame and
sends AccessKit the nodes whose semantics changed. In List view, the table
contains a header row and virtualized file rows, with one cell
per displayed column. Recents uses the same table structure with a Where
column. AT-SPI scrolling moves the file viewport while keeping the current
selection. Icons groups its visible file cells by row.

The compact toolbar Search entry stays available in folders, Recents and
Trash. It expands to take a query and offers **Clear Search** while there is
text. Customize exposes the Custom Color trigger as **Choose Connected
Folder Color**. Finished turns with multiple saved steps open folded under
their summary. Expanding the summary reveals the steps in their recorded order,
including a Thought disclosure and the separate file action for a Read.

Drives exposes separate open and Eject buttons for a mounted volume, or a
Mount button for a mountable volume. The row waits for the device command
to settle before it offers another action.

**Choose Files in Other Apps** uses the preview's portal backend and its own
Connected Folder registry. An exported Wayland parent remains attached for both modal and non-modal
requests. Where the compositor advertises xdg-dialog-v1, the chooser sends
the modality hint for modal requests. The chooser lists Places and Connected Folders
beside sortable Name, Date Modified, Size, and Kind columns. The path field
accepts an absolute path or a path starting with `~`. In the listing,
Return opens a highlighted folder. Ctrl+Return accepts that folder in a
folder-selection request. Ctrl+L selects the path field and Ctrl+H toggles
hidden files. The file grid exposes its focused row when the arrow keys move.
Escape closes an open file-type or option dropdown and returns to the
chooser. When the Save name is selected, Escape cancels the request. A Save
request asks for confirmation before returning an existing filename to the
calling app. X11 choosers use the build's app ID from their first map.
Caret-only frames reuse the chooser’s sidebar,
header, and file grid layout and paint. Focus, scrolling and listing changes
refresh the relevant layout and accessibility state.

**Settings → File Manager** shows **Show Files from Other Apps** status. It
reads the current session bus owner and service entries to identify the
active file manager. A packaged build uses **Open Folders with AmpleFile**
and restores the previously selected handler when turned off. The development
build offers **Open Folders with This Preview** and leaves a folder default
owned by the packaged app to that app.

[Linux AT-SPI checks](../benchmarks/native/accessibility/README.md) · [Paired Linux visual checks](../benchmarks/native/visual/README.md)

### Command Line and outside agents

**Settings → Command Line** recognizes the installed Linux package’s `/usr/bin/amplefile`. **Add to Terminal** can link an AppImage from a stable path. Local development uses `amplefile-native` and the **AmpleFile Rust Development** profile.

The installed outside-agent Skill lives in `skills/amplefile/SKILL.md` under the selected agent’s configuration directory. It gives the absolute path to this copy’s command. Local development uses `skills/amplefile-native/SKILL.md`. **Show Skill**, **Copy Skill**, and the CLI's `skill` command render the same instructions.

### Pi Skills and Extensions

Pi Chats load the user’s Pi Skills and Extensions alongside AmpleFile’s tools. Connecting a folder authorizes its Pi project resources for that Worker. Extensions can run code with the user’s permissions. Only connect folders you trust. Pi handles discovery from its normal profile and the Connected Folder’s `.pi/skills/` and `.pi/extensions/` directories. The Engine supplies the folder decision only for the validated Worker launch. It leaves Pi’s saved trust settings alone. Probes, model listings, title generation and compaction skip Skills and Extensions.

### AI Providers and AI Models

The sidebar offers updates for supported AI agent apps. **Hide** dismisses that
version across file windows and restarts. New versions can appear in the sidebar,
and **Settings → AI Providers** still offers the current update. Quitting stops
background version checks. A slow package manager or a vendor’s release server
doesn’t need to respond before the app can quit.

Settings opens over its file window. The AmpleFile Agent brings its file window to the front or restores the saved file window. **Set Up AI…** opens **Connect Your AI** there and can save the shared Worker Model using the first model reported by a ready AI agent app. Open **Settings → AI Providers** to check the installed agent apps, finish sign-in, or configure optional image-provider keys. The preview keeps its managed installations and provider setup in its own profile. Codex can use its regular CLI sign-in or the account signed in through native Settings. Antigravity uses the Google login configured in the preview. **Settings → AI Models** lists the models reported by each available account and lets you choose a default Worker Model or override it for a Connected Folder.

The packaged Linux app reads inherited 0.4.1 image-provider keys in place using Electron’s Secret Service or KWallet password. It leaves the password, encrypted files and backup available for rollback. An explicit new key is stored in the Rust per-profile keyring. A missing password or locked keyring leaves the released records available for a later retry.

Development accounts are bound to the profile directory, so renames on the same filesystem preserve access. The Engine checks the current revision before a Settings window can replace or remove a key. [Profile compatibility](linux-build.md#profile-continuity) [Private keyring checks](../benchmarks/native/product-parity/compat/image-keys.md)

On Linux, the desktop reads its appearance preferences from the Settings
portal and applies changes while the window is open. The portal supplies
color scheme, accent, contrast, motion, GNOME title-bar button placement,
and the system font preference where available. KDE button placement uses
the desktop's local KWin configuration.

After the Settings portal restarts, the open window reads the replacement
service's preferences and resumes listening for changes.

The Linux Settings comparison records the preview and release at the same
window size, including the modal file dialogs and live watched-folder state.
[Settings screenshots and checks](../benchmarks/native/product-parity/settings/README.md)

### Linux integration journeys

Run the [serial journey inventory](../benchmarks/native/run-all-journeys.sh) on
the merged preview. It records each command's output under `target/`, prints
the result table and exits with `1` for failures or `77` when a dependency
blocks a journey and every executed check passes. Each case uses
a private Xvfb display, D-Bus session and disposable profile. The Wayland
clipboard journey starts its own nested compositor. The GPUI journeys also
exercise window behavior in private Mutter and Niri sessions. GPUI 0.2.2
is pinned in the repository with reproducible patches for Linux window
integration. [GPUI patch record](../vendor/gpui/PATCHES.md)

```sh
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli \
  --bins --example window-smoke --example accessibility_smoke
cargo build --locked --offline -j 3 -p amplefile-host -p amplefile-computer \
  --example native_smoke --example private_display
cargo build --locked --offline -j 3 --manifest-path benchmarks/native/window/Cargo.toml \
  --target-dir target --bin profile_journey --bin record_journeys --bin amplefile-window-pilot
cargo build --locked --offline -j 3 --manifest-path benchmarks/native/Cargo.toml \
  --target-dir target --bin compare_contracts
benchmarks/native/run-all-journeys.sh --list
benchmarks/native/run-all-journeys.sh window-smoke
benchmarks/native/run-all-journeys.sh 'window-*'
benchmarks/native/run-all-journeys.sh 'accessibility-*'
benchmarks/native/run-all-journeys.sh 'native-vendor-*'
benchmarks/native/run-all-journeys.sh
```

Use the Linux dependencies in the linked driver READMEs, including Xvfb, AT-SPI,
xdotool, ImageMagick, Tesseract with English training data, GTK 3 Python
bindings, and Mesa lavapipe. Managed X11 journeys use Openbox, or build their
local fixture manager with a C compiler and the libX11 development files.
`AMPLEFILE_PILOT_OPENBOX` can supply a different private window manager. The
`window-file-window` journey needs a manager that implements X11 Full Screen.
The window sweep also includes the transfer-jobs driver.
The runner releases document portal mounts under each journey's fixture after
its processes exit.
The [aggregate AT-SPI run](../benchmarks/native/accessibility/README.md)
uses one isolated session per walk. It waits for the focused X11 window to
paint before reading the application's accessibility tree.
The clipboard drivers also need Nautilus and the
Wayland tools listed in the [window pilot instructions](../benchmarks/native/window/README.md).
The paired runs use the installed 0.4.1 RPM. For the CLI reads, mutations and
Chat checks and the profile-upgrade journey, set
`AMPLEFILE_JOURNEY_RELEASE_SCRIPTS` to the directory containing the
`linux-0.4.1` versions of `linux-installed-smoke.mjs` and
`linux-smoke-pi.mjs`. Set `AMPLEFILE_JOURNEY_NPM_CACHE` to a disposable copy
of a primed npm cache to seed the real Pi fixture offline.
Set `AMPLEFILE_JOURNEY_PI` to the independently provisioned Pi executable for
the installed-bundle and Pi native-tool drivers. The Worker permissions driver
needs Codex, Claude Code and bubblewrap as described in its
[qualification instructions](../benchmarks/native/engine/worker-permissions/README.md).
Set `AMPLEFILE_JOURNEY_APPIMAGE` to the built preview AppImage for the cold
activation journey.

### File window and Worker Chats

Drag the sidebar or panel edge to resize it. Double-click restores its default width. A focused divider also takes Left, Right, Shift with either arrow, Home, End and Enter. The app remembers the widths on this computer. The window keeps the selected Info or History view when changing Connected Folders and when restoring its tabs.

Info measures a selected folder automatically. **Calculate Size** starts measurement for the folder currently open in the window. Changing the inspected item, hiding Info or leaving the tab cancels its walk. Info keeps the most recently inspected measurements for the window session. A partial measurement explains what it could count, and a failed measurement offers **Try Again**. [Info window checks](../benchmarks/native/product-parity/request-work/README.md)

In **List** and **Icons**, drag from empty space to select the items the rectangle touches. In **List**, a drag outside a row’s icon and name also starts a rectangle. Hold Shift or Ctrl to add to the selection. Holding the pointer near a vertical edge scrolls while keeping the rectangle anchored in the folder. The selection and Info update during the drag. Icon names end with an ellipsis when they exceed two lines. Selected names expand within the scrolling area with a fitted background. Links have a corner arrow, and the Kind column describes their destination. Broken Link icons are dimmed. A measured folder shows its size in the Size column and sorts by that size. Partial measurements use ≥.

When a name is too long for a list row, the window keeps its beginning and, where space allows, its last word or number and file extension. The full name remains available to accessibility tools.

The file window displays up to 200,000 items and says when it omits the rest. A folder without a saved view inherits the last choice of Icons or List and its sort. The preview profile prunes old folder views in the background and keeps the 400 most recently set views. Icon thumbnails persist across launches. The separate disk cache evicts the least recently used images above 256 MiB and expires images unused for 30 days. Reading an image from disk renews its age. PDF Preview scrolls continuously with the wheel, Space, Page Up, Page Down and the arrow keys. Its Hayro helper renders visible pages at display resolution, prepares adjacent pages and refines visible details. The helper takes a stable snapshot of the opened file. On macOS it can map an unlinked copy-on-write clone of a large file on a supported volume. Otherwise it reads the bounded snapshot into memory. It has an eight-second deadline for metadata and each page. Its memory budget is 512 MiB. Linux enforces a hard address-space limit. On macOS the helper checks peak resident memory every 10 ms and exits on excess or measurement failure. This sampled limit allows brief overshoots. The separate document reader uses the same platform policy with a 1 GiB budget. Closing Preview cancels active work. When a page scrolls out of view, the viewer cancels its pending render and starts a fresh helper when needed. The display cache retains 12 pages. Info and icon thumbnails use the same Rust renderer and request only the first page.

The **Standard Folders** heading opens the folder picker from its **+**. Added folders are saved in the preview profile. **Remove from Sidebar** returns tabs showing that folder to Home, keeps their Back and Forward locations outside the removed place, and leaves the folder and its files in place. The **Connected Folders** heading offers **New Connected Folder…** and **Connect Folder…**. A parent Connected Folder has a caret for its nested rows. When the parent row has focus, Left folds an open parent and Right opens a closed parent. The window remembers disclosure across launches and reveals the parents of a nested Connected Folder when you open it. A blue dot pulses while a Worker runs. A green dot marks an unread reply in an active Chat. A collapsed parent shows activity from its nested folders. Mounted drive rows offer **Open in New Tab** and **Open in New Window**.

On macOS, Drives refreshes when a volume is mounted, renamed or unmounted, and when the Mac wakes from sleep. If a disk is slow, the window can keep showing other locations while it checks the list.

On Linux, UDisks2 signals, udev device events, and mount events from findmnt refresh the drive list. Directory watches and a slow check cover missed events. Hover a mounted drive to see its name and its free and total space. An unresponsive capacity probe times out and leaves the drive listed without space details. Eject unmounts the filesystems on the disk before asking UDisks2 to eject or power it off, or to detach a mounted disk image. If a filesystem is busy, the notice names the affected drives so the person can close the files and retry. A successful eject returns affected folder tabs to the window’s last Connected Folder when it remains available, or to Home. [Two-partition eject check](../benchmarks/native/product-parity/eject-loop/README.md)

Available AI agent app updates appear above **Settings**, grouped under **AI Updates** when there are several. The offer is refreshed when an update finishes or is canceled.

Search starts in the folder shown and remembers the scope in each tab. **Clear Search** restores the folder contents and leaves the Search field focused. **All Connected Folders** searches names and file text one page per folder in each pass and identifies the Connected Folder for each result. Search keeps results from folders it can read if another folder is unavailable. Ordinary name matches appear before text matches. The path bar counts all selectable rows, including **Best Matches**. A file can appear in both sections. Each run pauses after the page that reaches 10,000 ordinary matches. **Stop** cancels work still in flight and keeps the results already shown, including **Best Matches**. **Keep Searching** continues from the pending page and asks again for outstanding ranked results. Select a file result to see it in Info. History shows versions for a file in the current Connected Folder. Double-click or press Return to open a result. Search in **Recents** filters the recent files by name. **Ask the Worker to find** sends a query to a new Chat. In an ordinary folder, **All Connected Folders** offers the Worker from the last Connected Folder shown in the window, or the first Connected Folder if the window has shown none. Return with no result selected runs the same action. Navigating elsewhere or failing to open the destination cancels a pending Ask.

Ordinary searches compare filenames, lines and Chat messages in Unicode NFC before lowercasing. For example, a query for **Café** matches a filename that stores the accent separately. Matching excerpts display composed text. The path in a result keeps its original spelling, and continuation offsets still refer to the bytes on disk.

The Standard Folder search reply identifies encountered Connected Folders and leaves their contents to their own search scopes. It visits each folder’s files before its subfolders, returns the first matching line from each eligible file, and counts files skipped for size or a known binary extension. The default page budgets are five seconds, 200,000 entries, 20,000 files, 128 MiB read, and 200 matches. Coverage reports the budget that paused a continued search, including the 512 KiB result limit. A search continuation cursor is valid for the Engine session that issued it.

In the bottom path bar, click a segment to copy its absolute path. Double-click a folder to open it, or use its context menu to open it in a new tab or window. **Go to Folder** (Ctrl+Shift+G on Linux) accepts folder and file paths. Tab completes a suggested path. Enter opens a folder or reveals a file.

Rename and New Connected Folder open in the file window with the Name field focused. In a Connected Folder, New Folder creates an untitled folder and opens Rename. Deleting a selection that includes a folder inside a Connected Folder asks for confirmation and explains History and Recently Deleted. Transfers ask about one name conflict at a time before writing, with a choice that applies to the remaining conflicts. Right-click the folder background to open a terminal, copy the folder path, show Info, create a folder, paste files, refresh, or connect the folder. **Paste Here** appears when the file clipboard holds a selection. An empty folder also offers **New Folder…** beside its empty-state message.

File-window notices stack in dismissible cards centered over the file list. A green check marks a success. An error gets a red edge and stays visible longer. The timer pauses while the pointer is over a card. A dismissed or expired folder warning stays dismissed until the problem changes or clears. The card's accessible alert announces an error, and the status card announces ordinary notices and successes. The transfer strip above the path bar shows progress and Stop while a copy or move is still running.

On macOS, a file’s **Open With** opens the system app chooser in Applications. AmpleFile rechecks the selected file before opening it with the chosen app. Copy and paste use Finder file URLs. Cut is local to AmpleFile and tied to the current pasteboard selection. Dragging out to another app offers a copy. In AmpleFile, hold Option while dropping on a folder to copy the selection. Dragging from Recents always makes a copy. Switching between Icons and List keeps the selection in view.

On Linux, a file’s **Open With** menu lists its associated applications with the default first and uses the desktop’s icon theme. **Other Application…** opens the system file picker for a desktop entry or executable. AmpleFile opens the selected file with the chosen application.

**File → Open Recent** lists up to ten recently shown Connected Folders from this profile. It looks up their current names and paths when you open the menu and omits disconnected folders. **Clear Menu** clears that list. It leaves **Recents**, the sidebar list of files, alone. On macOS the View menu shows checkmarks for the front window’s **Show Tab Bar** and **Show Hidden Files** settings.

**Show Hidden Files** is shared by the tabs in a window. A new window starts with the last saved choice. A file dropped on another folder tab goes through the same transfer review as a drop in the file list.

Drag a folder tab over either half of another tab to place it before or after that tab. The insertion marker shows the edge. Tabs showing different folders with the same name include enough parent folders to distinguish them. Hover a tab for its path. When the tab strip has focus, Left and Right switch tabs, and Home and End choose the first or last tab. A window can hold 64 tabs. A new file window opens offset from the front one when the display has room. A plain folder, Trash or Recents uses the **AmpleFile** window title. A Connected Folder uses its own name. The window keeps the current title while it resolves a new folder.

The message box moves and deletes whole characters, including combined accents and emoji joined into one symbol. During composition, the input method controls its own text selection. After the edit, the caret returns to a character boundary.

An open Worker Chat shows its title, conversation and message box. Back returns to the Info or History view it opened from. The folder message box keeps its own draft while the Chat is open. Unsent text and staged file references return in the same tab and folder after reopening the last window or restarting AmpleFile. Sending transfers the message to its Chat. Closing one of several tabs discards its unsent folder drafts. Select the Chat title to switch Chats in the same Connected Folder. The menu keeps **New Chat** in reach above the scrolling list. Expand a Chat to see its children. The menu reveals the selected row as you move through the list.

Home, End, Page Up and Page Down move through the focused transcript. You can also drag its scrollbar, including in a long Chat that draws only the messages near the viewport. Scroll back to read while a reply arrives. Switching Chats in the window keeps your place in that message. **Latest** returns to the newest reply and follows new messages. Wide tables and code blocks scroll sideways within the reply. **Copy** on a code block copies the complete code.

The sidebar and Worker list keep the ends of long Connected Folder names visible. Hover a shortened name to see it in full.

Open file windows follow changes to Connected Folders made through the CLI or by a Worker. A newly connected Worker appears in the sidebar and in the other Workers’ `@` suggestions.

The Chat shows progress updates in Turn Steps alongside the commands and Chat Report. Codex labels its progress updates. For Claude Code, Pi and ACP agents, AmpleFile uses assistant text before a tool call as progress when a separate final answer follows. The full text stays in the transcript. Replies without complete presentation data display their full text.

The transcript shows the request’s Work progress, including its checklist,
delegated Workers and selected result files. When delegated results are ready
for a manual follow-up, **Continue with Saved Results** starts the next turn
of the same request in the Worker Chat or the AmpleFile Agent. Work progress
shows questions below the checklist. **View Question** opens the child Chat
that needs an answer. Tab and Shift+Tab move through the choices, text
fields and **Send Answer**. Escape returns to the parent Chat. Unsent answers
and selections return when you switch back to the same open question in the
window. In questions that allow one choice, use the arrow keys to select
an option. Typing a custom answer clears the selected option. A saved answer is offered as
**Continue with Saved Answer**. [Delegated request window journey](../benchmarks/native/product-parity/request-work/README.md)

The transcript folds completed tool steps and opens recorded reasoning,
commands and edits on demand. File names in steps open the scoped file.
Available files written or edited in a reply appear in **Files from this reply**.
The latest saved reply can show a **Turn Summary** and a suggested prompt
that fills the composer. Generated pictures can be copied, opened in the
system viewer or retried when their preview fails to load.

Type `@` to address other Workers. Nested Connected Folders come first, followed by containing folders and the remaining Workers. A Worker's Role purpose appears beneath its name and updates when the Role changes. Use the arrow keys to move one Worker at a time. Page Up and Page Down move through longer lists. Home and End reach the first and last matches. Scrolling with the pointer over the list highlights the Worker beneath it. Press Return or Tab to insert the highlighted name, or Escape to close the list. The originating Worker receives the named destinations and hands off the relevant parts. Shift+Return inserts a line break.

Return steers a running turn when the harness accepts steering and the draft is plain text. Ctrl+Return queues a follow-up, with its attachments and addressed Workers, for the running turn to settle. It appears after the messages in the transcript. **Edit** or Up Arrow in an empty message box retrieves it. If another turn starts first, the follow-up waits for that turn to end. Stop in that Chat returns the draft to the composer. A Stop elsewhere holds it for editing. The host shares the queue across windows for the host session. Each Chat has its own draft. Switching Chats keeps the insertion point for unchanged text. Undo stays in the current editor. Unsent composer text survives a relaunch and is removed when its Chat is deleted.

In the sidebar’s **Chats** section, **Filter** switches between **All Chats** and Chats for the current Connected Folder. **Show Archived** includes archived Chats. Each window remembers these settings across tabs and after Quit. New windows start with all active Chats. An archived row is marked **Archived**. Open it to read the transcript and use **Restore** in place of the composer. The sidebar row menu and the folder tab also offer **Archive** or **Restore to Active**. If the request is still waiting for an answer or delegated work, **Stop** remains available after the harness finishes its turn. The work view shows the request's checklist, delegated Workers, files and any saved continuation available to use.

An ordinary reply to the Chat's latest request waiting on the person answers its open person questions and continues that request. After a continuation, the request's own outcome follows its latest turn and that turn's report. Unsettled or unsuccessful delegated work still affects the request.

A model's available token counts appear under **Context**. Use **Compact Chat** or `/compact` to compact a saved session when its adapter offers it. Pi accepts optional instructions. A successful compaction appends a notice and keeps the earlier messages available.

The preview reads the transcript when the Chat opens and draws long Chats
with a virtual list. Home and End reach the first and last available messages
in one step. Page Up and Page Down scroll through the transcript. Chat switches
can replay the last painted panel while the new Chat takes input. Work Steps
use the same inert paint when their disclosure closes. Both effects honor
the app and device Reduce Motion preferences. [Motion inventory](../benchmarks/native/product-parity/motion/inventory.md) [Worker Chat checks](../benchmarks/native/product-parity/worker-chat/README.md)

Drag across a reply to select text. The message’s Copy action copies its original Markdown. Click a filename in a Worker paragraph, list, quote or table cell to reveal the file and keep the Chat open. Inline code can name a file. Absolute paths and local file URLs must match a visible file in the Chat’s Connected Folder exactly. Fenced code stays literal. Its Copy button copies just the code, including indentation and line breaks. AmpleFile checks that the target still belongs to the Connected Folder and is unambiguous when clicked. [Chat layout and file links](../benchmarks/native/product-parity/chat-layout/README.md)

The Engine requests full filesystem access for first and resumed Codex turns. It declines Codex command, file and MCP approval requests in-band. For Claude Code, it negotiates `bypassPermissions` with the installed CLI before sending the prompt. If settings disable bypass, it tries Auto and then Default. Claude Code permission requests receive a decline with guidance to use `chat ask`. Active Copilot and Antigravity Chats use ACP’s per-call grant in full-access mode for every tool kind. The Engine selects an offered `allow_once` option for the active session. Live harness questions still appear in their owning Chat. [Installed CLI permission checks](../benchmarks/native/engine/worker-permissions/run.py)

Workers receive the release’s operations, scratch, Role and tool feedback guides, using the preview’s `amplefile-native` command. The AmpleFile Agent receives its own operations guide, including the Computer Control setup pointer. Claude Code, Codex, Pi and compatible Antigravity builds receive standing instructions through their native system-prompt appenders. Copilot receives the released `<amplefile_instructions>` block on the first prompt of a session and again after compaction, a model change or an instruction edit. The preview keeps a digest of the last accepted block beside the provider session.

The Engine adds the host clock, task and request identities, and pre-turn History coverage before the user's message. A Worker sees the Roles of its directly nested Connected Folders and the Workers named by the composer. Delegation identifies the parent with an opaque handle minted for this launch and carries the assignment and report instruction. The AmpleFile Agent receives the current registry and uses `amplefile-native` to verify it. An accepted answer identifies its question before any delegation instructions. The portable transcript stores the actual message. A byte-for-byte contract for the per-turn text comes from the [released context builders](../benchmarks/native/engine/generate-turn-context-contract.mjs).

An imported Chat, or a Chat whose saved vendor session no longer corresponds to its transcript, continues by sending settled portable user and assistant messages to a fresh harness session. The replay budget is 8 MiB of serialized message records. A Chat above that budget asks the person to start a new Chat. Lower-level transport and selected model context limits can still apply. Worker and AmpleFile Agent attachments keep their explicit references, and selected small UTF-8 files share a 64 KiB inline text budget.

Compact Chat checks the stored model selection and uses its saved session. Pi accepts custom compaction instructions. ACP sessions compact only when their loaded command list offers `/compact`.

Once a Worker reply is saved, the selected provider can name the Chat in a separate request. The sidebar and open Chat share that title. The sidebar Chat Actions menu offers **Rename…** and **Delete…**. A folder tab showing a Chat also offers **Make a Copy**. A manual title takes precedence if the provider answers later.

Expand a Chat in the sidebar to see its delegated work. Open a child to read its progress or answer a question it has asked. Back follows the same branch to its parent. The folder model applies to new Chats. A reasoning choice made inside a Chat applies to that Chat’s next turns.

If a saved Chat can’t open, **Try Again** reads the same Chat again. **Dismiss** clears the error notice. The composer keeps an unsent draft when message preparation fails.

The [Linux file window and Chat parity inventory](../benchmarks/native/product-parity/README.md) records paired observations, release model requests and remaining native work.

### AmpleFile Agent

**View → Toggle AmpleFile Agent** (⌘J on macOS, Ctrl+J on Linux) opens or closes the
400 × 560 AmpleFile Agent popover. On macOS the popover opens beneath
the menu bar icon. It accepts keyboard input while another app is in
front. Click outside it to dismiss it. Click the icon again to return.

On X11 it opens near the invoking
window's top-right corner or beside the tray pointer. With neither
anchor it uses the work-area corner nearest the desktop panel. The
popover requests exclusion from the taskbar and pager. On Wayland, a
gesture in the file window can open an xdg-shell popup below the title bar.
When a launch has no eligible Wayland gesture, the compositor places a
frameless, fixed-size window. StatusNotifier supplies no tray icon rectangle.
Click the tray icon to open the menu, then choose **AmpleFile Agent**,
**Open AmpleFile**, or **Quit AmpleFile**. The Agent menu entry uses the
current pointer on X11. When the system replaces the installed preview package,
**Settings → About** and the sidebar offer **Restart to Update**. The
offer also appears when a new window meets an older background Engine or when
the AmpleFile repository is disabled. The confirmation names running Worker
Chats and the AmpleFile Agent. Restart saves
the windows, lets the Engine settle its work, and opens the installed preview
again. The Rust packages share the 0.4.1 package and profile identity. [Linux upgrade and rollback](linux-build.md)

The X11 popover closes on focus loss or Escape. The Wayland compositor
dismisses the anchored popup. The floating Wayland Agent closes after
focus moves away. It briefly waits for a drag offer and stays open
while an external drag is over it. GNOME includes that window in its
window switcher, as it does for the 0.4.1 tray window.
Escape first closes
any open Chat actions or clears the **Search Chats** field, then returns from **Chats**
to the current Chat. Dismissing the popover keeps the Chats search and an
in-progress rename. While AmpleFile is running, the popover also remembers
your place in the conversation and the Chats list, expanded branches and
the selected child Chat. Unsent answers stay in memory for the same open
question. Reopening the popover never sends one.

In **Chats**, Search stays visible above the results. From Search,
press Down to enter the list or Up to reach the last result. Right
expands a branch or enters it. Left collapses it or returns to its parent.
Return opens the focused Chat. Changing the search starts at the top.
**New Chat** (⌘N on macOS, Ctrl+N on Linux) is available after the host
confirms a send. After the first successful reply, the selected provider can
name the AmpleFile Agent Chat from its opening request. A manual title takes
precedence. In **Chats**, search saved titles, browse date groups, and
open a Chat or its recorded children. Rows show Working, Question, Needs
Your Answer, and Draft when applicable.
The row action renames an idle Chat or moves it into Recently Deleted.
**Restore** there puts the Chat back under its original id. A Chat with
unfinished work cannot be deleted.

The Agent’s `recall` tool searches its own Chats through a profile-local
Smart Search index. It ranks by words and uses meaning when the installed
search model is available. It skips the current Chat by default. With
`includeThisChat`, it searches earlier messages in the open Chat and stops at
the current request. The first `my-chats` recall builds the index when
Smart Search is on in Settings → Search. After that, background indexing
keeps it up to date. Turning off Smart Search clears the index.

The Agent composer saves each Chat's draft. Sending clears the draft before
the host starts the turn. The host restores the draft if the message could
not be saved, including if the popover closed while the send was in progress.
The composer supports `@` Worker
mentions with Role purposes. Drop files or folders on the popover, or
paste a single HTTP or HTTPS link into its empty message box, to stage a
reference. The Linux popover can also stage HTTP and HTTPS links from a browser's
plain-text or URI-list drop. During a supported running
turn, Return steers if the composer has no staged references. The request view shows **Delegated
Work** and **Files and Connected Folders** when the request records them.

The overview is available through `amplefile-native agent overview --json`
and on-demand narration inside an Agent Chat. The popover renders the
conversation. Its window actions leave the overview seen markers as they were.

The native desktop executable takes a folder argument or `--new-window`
to open a file window. `--agent` toggles the popover for the active
preview profile and opens it if the preview has no window. `--quit`
ends that preview session.

### Tour and folder settings

The first file window offers a tour. **Settings → About → Take the Tour** reopens it over the file manager. The tour walks through making or connecting a folder. Its AI Agent Apps step shows provider readiness, offers the same setup actions as Settings, and lets the person search and save the Worker Model without leaving the tour. The Browser step follows the deferred Browser pane.

The Open step exposes the highlighted folder row inside the tour's accessible
dialog. Activating the row through AT-SPI opens that folder and advances the tour.

In **Settings → Automations**, select a Connected Folder to filter its Automations. Folder-change Automations show the watched path, extensions, watch state, pending follow-up, and catch-up found in recent runs. Open a run to see its steps and their results. **Edit with AmpleFile Agent** prepares a draft you can review before sending.
If a step's request needs an answer, the run ends at that step. The question stays in its Chat, and answering it continues the request without replaying later steps.
The Automation's title and unattended instructions reach the harness as turn context. The Chat saves the step's message, and the request records that an Automation started it.
Automation Chat steps use their Worker's before- and after-turn History checkpoints.
A created-files handoff uses checkpoints of the whole source Connected Folder. It copies the saved after-turn bytes and refuses the hop when History skipped a matching file or a directory that could contain one. A Files step with explicit paths or a tree uses the selected live source.
Later steps are recorded as skipped when a step fails or the run stops.
A partial result marks the Automation run as Partly Done. The Worker's report summary appears with the step.
A manual run requested while the same Automation is active records its own skipped run.
An unavailable model pin prevents the run from starting. Settings identifies the step that needs a model.
Turning on a one-time Automation requires a future occurrence within the ten-year horizon.
At startup, an accepted scheduled run consumes its recorded slot and settles as interrupted. AmpleFile does not replay its steps.
The Automation receipt journal rotates after 16 MiB once the runs in that segment settle.
The CLI returns the latest 500 Automation receipts newest first with `--json`. The preview’s human-readable listing prints the latest 50 in append order. Linux 0.4.1 prints the oldest 50 within that 500-receipt window. Status shows runs admitted in the current Engine session, including the latest 500 finished runs. A returned Connected Folder identity is recorded in an affected Automation's suspension details. Turning it on again requires explicit enablement.
Settings lists Automation proposals up to 64 MiB and identifies missing Connected Folders or invalid one-time dates before Turn On.
A damaged Automation authority file disables Automations. Settings shows the reason with Try Again and Limits, and command-line Automation requests that need the store report it as unavailable. The file stays in place and the other host services remain available.
On Linux, a folder watch using the default skip policy takes a fresh baseline after sleep or a failed scan.
A folder watch that opts into catch-up records whether the gap came from sleep, Turn Off, or an unavailable folder.
When another Automation is ready to run before that first scan, AmpleFile takes the baseline before its first step.
Settings and the CLI show the current folder-watch state or next scheduled time.
A rename, move, or removal attributed to a run records the file identity that left. An unrelated arrival at that vacated name can start a follow-up.
An unrelated run's admission leaves the file identities already attributed to the current observation intact.
On Linux, a logind sleep notification interrupts active Automation runs and holds admissions. After launch or wake, eligible missed slots run with a resume cause and the release’s deterministic catch-up delay.
Scheduled runs, folder-change runs and **Run Now** share 64 concurrent slots. Eligible admissions wait in arrival order. A folder removal can hold affected runs while unrelated admissions proceed. A durable queue receipt records the reviewed declaration’s digest and trigger cause before the caller sees a queued response. The executor rechecks the enablement before claiming an occurrence or starting a step. After a crash, the Engine records a skipped result for each abandoned admission. Turning off an Automation, sleep and Quit also cancel pending admissions. An unlaunched one-time slot remains eligible for catch-up when its policy is `run`, and records a skipped run and completion when its policy is `skip`. A due one-time slot that overlaps its manual copy records a skip and remains pending until that copy settles.
Removing a Connected Folder reserves it, stops the Automations that reference it, and waits for their running hops to drain before removing the registration or moving a managed folder. Other unfinished requests still prevent removal. Enabled Automations that referenced the removed folder become suspended.

**Customize Connected Folder** opens in the file window. Edit the Name, search the release’s icon catalog, and choose a color from the presets or enter a custom hex value. **Appearance Options** imports and exports version-1 appearance proposals, including the version-2 color identity. On Linux the Import picker offers JSON files. You can undo the last appearance change made in the desktop session. The Worker section offers a model override and saves Instructions when you leave the field or press Command+Return on Mac (Ctrl+Return on Linux). Name and Instructions show their save state beside the field label. Role opens as a summary with **Edit** or **Add Role**. Its editor has separate entries for Ask It For, Produces, and Accepts. An unreadable Role shows its error and can be re-read in place.
Saving a Role checks the fields edited in that window against their values when it opened. A concurrent change to one of those fields produces a conflict naming the field. Clearing a list removes that field and preserves the rest of the Role.
Escape in a Role field cancels the Role edit and returns to its summary. Ctrl+W on Linux closes Customize and leaves the file tab open. A pending save finishes before the dialog closes.

Connecting a folder with invalid identity metadata writes a valid portable manifest while leaving its content in place. Reopening or acting in a registered folder repairs missing or invalid metadata using its registered identity. Reconnecting a saved path through a symlinked ancestor requires its matching portable identity.
An explicit reconnect refuses an identity that another registration still owns. A newer portable manifest retains its version and unknown fields when AmpleFile updates its known fields.

Choose **Smart Search** in a Connected Folder’s Info panel to start indexing. Once enabled, the same tile scrolls Customize to the folder’s Smart Search controls. The section shows the index phase, Pause or Resume when applicable, the known counts, and **Read Text in Pictures and Scans**. Details can list the files needing attention in pages of 50 and reveal one in the file window. **Settings → Search** shows the status of each enabled folder and controls indexing across this computer. Both Customize and Settings show the Engine’s active phase while it checks for changes, reads files, reads Chats or prepares Smart Search. File reading shows a completed and total count. Preparation shows a time estimate after the embedding worker has reported enough progress. On Linux, **Settings → File Manager** names the current default folder handler and the previous app the preview can restore. The file picker has a preview-specific service identity. The folder default control is unavailable while the released AmpleFile owns that setting. When both pickers are enabled, the release keeps priority and each app can turn off its own picker. On startup the preview removes obsolete File Manager entries left by older previews. The picker also cleans older preview entries when turned off.

For an indexed file, **Related** in Info shows matching files from that Connected Folder. Selecting a result opens its folder and selects the file. **History** shows the newest 50 checkpoints for the folder and versions for a selected file. A Connected Folder file’s **Version History** menu entry opens its saved versions. Compare a saved version with the current file or another saved version, inspect the line changes, or open Technical Details. Saved Text, Current Text, and Raw Difference scroll in their own views. Escape and Alt+Left return from Compare to the version list. Version History, Compare, and Restore publish their controls to the window’s accessibility tree. Restoring from that dialog confirms first, then offers Undo. After a Worker changes files, its receipt can reveal them. **Done** clears the receipt and the markers on affected files and folders. [Inspector checks](../benchmarks/native/product-parity/inspector/checks.json) · [Panel parity checks](../benchmarks/native/product-parity/panel/README.md)

A restore from the History panel names the affected file or restore point in a toast. **Undo** in the toast is available for eight seconds and restores the safety checkpoint.

History records filenames it cannot safely restore in the checkpoint's skipped list and continues capturing the rest of the folder. It keeps 100 checkpoints per Connected Folder by default, controlled by `AMPLEFILE_HISTORY_MAX_CHECKPOINTS` (2–500), and collects objects the retained checkpoints no longer reference. A readable damaged checkpoint still protects the object hashes it names. An unreadable checkpoint counts toward the retention window and pauses object collection while it remains in that window. Manifests past the window are still pruned.

A full History capture on local APFS synchronizes each new object and its directory under the exclusive History lock. The Engine requests a [full device flush](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/man/man2/fcntl.2) before it can publish the checkpoint or save its cache. If that flush fails, the old checkpoints remain available. A later capture verifies an unreferenced object's bytes before using it. Repairs, objects on other volumes, targeted captures and the files saved for a restore retain individual flushes.

## Source map

| Package | Responsibility |
| --- | --- |
| `amplefile-desktop` | GPUI window, focus, folder navigation, file presentation, and Worker composer |
| `amplefile-core` | Ordinary files, Connected Folder identity, machine registry, portable Chat and History data |
| `amplefile-engine` | Harness discovery, wire protocols, session continuity, turn persistence and cancellation |
| `amplefile-host` | Per-profile Engine lifetime, private IPC, act receipts and shared domain entry points |
| `amplefile-cli` | Terminal arguments and the public JSON projection |
| `amplefile-computer` | Native accessibility, screen sharing and per-turn input on supported OS backends |
| `amplefile-platform` | OS Trash, Linux file-manager associations and the native file chooser portal |

The Engine reads request, question, result and job-reference records into typed
structures. Its journal codec preserves missing fields, explicit nulls and
release-owned fields when it compacts the log. The Host keeps existing IPC
frame tags and decodes payloads into the type requested by each client method.
Saved turn listings use a per-Chat index. The Engine snapshots active records
under its state lock and reads saved records after releasing it.

The Host builds CLI task status, request trees and Chat replies in
`amplefile-host/src/conversation/views.rs`. The same Agent placement
projection supplies status replies and Chat work rows. The projections retain
the wire's nullable fields and optional sections. The Engine keeps arbitrary
result data and newer fields in their owning journal records.

Core's `checkpoint/entries/conflicts` modules own transfer review, placement
planning, staging, execution and History capture. Its
`checkpoint/smart_search/sync` modules own file indexing, Chat indexing, chunk
storage and refresh transactions. The parent modules expose the operations
used by the Host and Desktop.

The file window composes the [file list](../crates/amplefile-desktop/src/file_list.rs), [sidebar](../crates/amplefile-desktop/src/sidebar.rs), and [toolbar](../crates/amplefile-desktop/src/toolbar.rs). The file list owns selection and keyboard movement. Its [row renderer](../crates/amplefile-desktop/src/file_list/row.rs) borrows visible entries and owns their pointer and accessibility actions. The sidebar owns folder disclosure and drive controls. See the [desktop window ownership map](../crates/amplefile-desktop/src/README.md) for the state and event boundaries.

### Shared window controls

GPUI builds the window from Rust elements. The [appearance module](../crates/amplefile-desktop/src/appearance.rs) resolves the palette, typography, and accessibility preferences for both the toolkit and app-drawn controls. [Shared controls](../crates/amplefile-desktop/src/controls.rs) provide command buttons, switch feedback, and hover and press styles for rows. A filled row blends those states with its existing surface so its selection or stripe stays visible. The button adapter keeps the toolkit's focus, selection, disabling, and popover behavior. The asset source supplies the app artwork and the toolkit icons.

The desktop [UI components](../crates/amplefile-desktop/src/ui/) use geometry
measured from the running Linux 0.4.1 renderer at Standard and Large Text
Size. Geometry lives in the UI tokens and colors come from Appearance. The
sidebar, file toolbar, Info composer, file views, Search, Trash, Recents,
Preview, folder tabs, Settings and file-window dialogs use these components.
Settings and Customize share pane chrome, rows, select triggers and field
geometry. The file-window dialog stack keeps keyboard focus, accessible names,
validation and dismissal with the owning views.
Worker Chat and the AmpleFile Agent share transcript surfaces, the composer
field, model controls, and work-step and question layouts. The
[component gallery and pilot evidence](../benchmarks/native/product-parity/design-system/README.md)
show how to regenerate the release fixture and compare rendered controls.
Run the gallery with `--settings` to see the Settings and path-sheet controls.
The [Chat parity evidence](../benchmarks/native/product-parity/ui-chat/README.md)
records the paired Chat states and the gallery's `--chat` entry.
Run `python3 -I scripts/check-ui-geometry.py` to verify that desktop geometry
comes from the UI components and tokens.

The [motion module](../crates/amplefile-desktop/src/motion.rs) owns timing and Reduce Motion behavior for the file window and Chat. The vendored GPUI patches provide paint-only transforms, inert exit replay, resolved control transitions, and Blade backdrop blur. Resolved control paint includes shadow geometry and color and brightness for vector paint and glyphs. Ordinary dialog motion shows an intermediate state in the first draw. Delayed panel draws preserve intermediate thumb positions, and Reduce Motion settles the first draw. Dialog and menu dismissal restore focus as the live controls leave. Composer popovers place and animate from the edge with more room inside their panel. Settings page motion keeps the controls at their final layout coordinates. The Tour moves the spotlight opening to its new target immediately and dissolves the outgoing content over the new step. Check interactive changes at normal and constrained widths, including the painted result, action, and accessible state. [Motion inventory and probes](../benchmarks/native/product-parity/motion/README.md)

Folder tabs, nested sidebar folders and disclosures retain a shrinking paint slot as they close. The live controls leave the accessibility tree immediately. The Info panel uses the same disclosure motion as Settings. When an expanded group is taller than the available space, the panel brings whole rows into view. Check the top and bottom actions in a short window with large text. An Automation switch moves its knob and changes its fill from the same 200 ms track. The Info and History thumb translates over the tab strip without moving either tab's hitbox. Switching List and Icons, Recents, or search results uses a 3 px rise. Folder navigation uses the directional slide. File operation meters retarget from the visible width and shorten an interrupted reversal. The file-window probes use X11 damage events to compare presented geometry and color with the tagged timing curves.

## Qualification

Use the [native scorecard](../benchmarks/native/scorecard.json) for the fixed workloads, required outcomes, statistical thresholds and release identities. The [measurement guide](../benchmarks/native/README.md) and retained release receipts describe what was actually measured. An adapter's deterministic protocol test and its connection probe answer separate questions. A live turn with a specific vendor needs its own evidence.

The [desktop quality pass](../benchmarks/native/window/quality-desktop/README.md) compares file-row paint, selection and wheel response in 10,000- and 100,000-entry folders. It records the shared glyph oracle and hashes for both desktop builds and their Engine.

The parity target includes ordinary and Connected Folder file operations, system Trash and Recently Deleted, tabs and windows, accessibility, search and previews, Chat and AmpleFile Agent turns, questions and delegation, Automations, History, packaging, and upgrading existing data. The embedded browser and its actions are the explicit scope cut. A passing slice is evidence for the behaviors exercised by that slice. The release switch requires the remaining cases in the scorecard to pass on the supported operating systems.

## Linux acceptance evidence

| Workload | Released Linux app | Native build | Evidence |
| --- | ---: | ---: | --- |
| Launch, select the first of 1,000 files and display its name and size | 1,439.7 ms | 178.7 ms | [12 paired launches with a window manager](../benchmarks/native/window/evidence-managed/launch-interval.json) |
| Whole-family memory, short idle sample with indexing off | 756.3 MiB PSS | 115.7 MiB PSS | [Six samples, raw process data](../benchmarks/native/window/evidence-managed/raw.json) |
| Indexed idle after a real hybrid search, one window and a prior Worker Chat | 524.8 and 690.0 MiB PSS | 85.3 MiB PSS | [Ten-minute process samples](../benchmarks/native/idle/README.md) |
| CLI send to Pi’s own turn-start event | 510 ms | 349 ms | [External Pi RPC observation](../benchmarks/native/engine/README.md) |
| First Pi text event to the word appearing in the open Worker Chat | 588 ms | 206 ms | [Wire, pixel and transcript evidence](../benchmarks/native/engine/README.md) |
| Start the CLI in an empty profile and return the correct context | 615.25 ms | 3.33 ms | [Released run](../benchmarks/native/linux-baseline.json), [repeat](../benchmarks/native/linux-baseline-repeat.json), [native run](../benchmarks/native/linux-rust-cli.json) |
| Launch and select in a 100,000-file folder | 2,781 ms | 515 ms | [Three quiet alternating pairs](../benchmarks/native/window/wheel/paired/summary.json) |
| Wheel input to changed filename pixels in that folder | 12.7 ms | 25.6 ms | [36 wheel inputs per build, correct end rows](../benchmarks/native/window/wheel/paired/summary.json) |

The timing results are medians from this Fedora machine. The window pilot used Xvfb and software Vulkan. The physical display, screen reader and Apple-silicon workloads each have their own checks. For indexed idle, the 60–120 second median comes from two ten-minute release sessions and one fixed native session. The native Engine released the embedding helper and served a fresh hybrid query afterward. The Linux screen-reader probe restored a saved version through the actual window, undid the restore, and verified the file bytes. [Accessibility](../benchmarks/native/accessibility/README.md) The [qualification ledger](../benchmarks/native/status.json) tracks evidence and open gates. The [command inventory](../benchmarks/native/linux-rust-command-inventory.json) compares help discovery with the released command union. Its count measures available command paths. Each command still needs its own output, effect, refusal, and recovery checks.

The Rust workspace tests use disposable profiles. To run the complete suite and the independent History reader against an installed release checkout:

```sh
cargo test --locked --workspace
AMPLEFILE_RELEASE_LOCAL_JS=/path/to/release/dist/desktop/src/local \
  cargo test --locked -p amplefile-core --test history released_app_reads -- --ignored
```

The Engine's complete suite includes the custom `harness_protocols` executable.
Its fixture gates wait for Engine records or fixture signals, with a default
60-second diagnostic deadline. Set `AMPLEFILE_TEST_TIMEOUT_SCALE` to an
integer from 1 to 100 to extend that budget on busy runners.

On Linux the native acceptance driver starts the real GPUI window and its Engine on X11, gives an independently installed Pi a local scripted model, lets the Worker create a file through the installed native CLI, quits, and reopens the same private profile. Pass the native bundle directory, the external Pi executable, and a new JSON receipt path:

```sh
cargo build --release --locked --workspace
cargo build --locked -p amplefile-host --example native_smoke
env -u WAYLAND_DISPLAY AMPLEFILE_TEST_X11_FOCUS="$(command -v xdotool)" \
  VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json xvfb-run -a -s '-screen 0 1280x800x24' \
  target/debug/examples/native_smoke target/release /path/to/pi /tmp/native-smoke.json
```

The separate `vendor_loopback` Engine example exercises real installed provider executables against scripted local model peers. Pass `--product-bin /absolute/path/to/target/release` to include Claude Code's call through the native MCP server and CLI. Its output identifies which vendors actually ran.

Managed Pi and GitHub Copilot use the Node and npm bundled beside the Linux
Engine. Assembly reads the redistributable Node and npm files and licenses
from an explicit Linux 0.4.1 Engine directory. This takes no network access.
The vendor's package and sign-in still use its normal setup path. An opt-in
loopback fixture exercises npm package installation, managed entry points and
terminal sign-in launch with only the selected runtime on PATH. The Mac
app and standalone development builds on Linux x86-64 can prepare the profile's
pinned Node and npm. On Mac, set `AMPLEFILE_TEST_NODE_ARCHIVE` for the loopback
test. It exercises the same install and launch paths with an isolated profile
and two synthetic packages served locally. The archive qualification test installs into a disposable profile, checks exactly which paths were extracted, and runs both binaries for their version. It downloads the pinned archive by default. Set `AMPLEFILE_TEST_NODE_ARCHIVE` to the absolute path of a local copy of the official archive to run without a download. Either path verifies the pinned SHA-256.

Claude Code updates run in the Engine using the installer that owns the selected executable. Settings displays the Engine's setup phase while the installer runs. Install and Sign In still use the terminal flow where offered.

```sh
cargo test -p amplefile-engine --lib --locked --offline -j 3 setup::node_runtime::tests::pinned_node_archive_contains_only_the_runtime_and_npm -- --ignored --exact
cargo test -p amplefile-engine --lib --locked --offline -j 3 setup::node_runtime::tests::bundled_npm_installs_both_managed_packages_from_a_local_registry -- --ignored --exact
```

## Computer Control on Linux

The Engine runs AT-SPI and X11 in a separate process using its exact running
executable and a versioned protocol. An interrupted or timed-out native action
can have external effects. The Engine retires the helper, rejects its old
references and asks the Worker to observe again before sending more input.

The person chooses the monitor in the desktop's Wayland chooser. Stop on a controlling turn, screen lock and a sleep notification revoke the grant. Normal turn settlement releases the input lease while the person's grant stays available. Archiving or removing the last controlling Chat, or removing its Connected Folder, revokes that grant. A malformed action or an ordinary helper refusal leaves the grant active. The model uses the current image's pixel coordinates and follows successful actions with their successor image. The tool catalog only offers a Shared Screen root in Wayland sessions. [Wayland qualification](../benchmarks/native/computer-control/wayland-parity.json)

Run the Wayland helper's lock, sleep, wake, and grant-revocation tests alongside the workspace checks:

```sh
cargo test --manifest-path native/linux-wayland/Cargo.toml --target-dir target --locked --offline -j 3
```

Application observations show a folded outline with up to 150 rendered nodes and a note about explored regions of that window. Expanding a truncated or changed region in the current observation reads the subtree in place and preserves the refs outside it. Inspection includes the element's path, actions, capabilities and annotations. On X11, fused observations of small or mostly unlabeled outlines include a screenshot. Explicit physical clicks and keypresses can activate their observed window. A click on a text field uses its observed center and a following typing or keypress action can use the focus established by that click. A coordinate action requires an image from that observation. Wayland application roots still supply an accessibility outline in visual mode. The Engine keeps up to eight recent application snapshots per turn for inspection. Live input checks that the application has not changed through another action since the snapshot. Desktop setup status ages to Last Check Passed after five minutes.

An application action batch accepts up to 20 actions, 128 drag points per drag, 32 KiB of UTF-8 text per text action, and 12 keys of at most 32 bytes per keypress. Drag points may be objects or coordinate pairs. Application scroll deltas round and clamp to ±10,000 and a scroll needs a nonzero delta. The X11 injector caps the number of scroll detents in each direction. These native limits also keep large or ambiguous input from reaching the helper. A timed-out asynchronous dispatch reports uncertain delivery and preserves earlier steps. The Linux application backend still makes synchronous X11 calls in the Engine process.

X11 pairs a native window and its accessibility root only when each is the other's unambiguous match in the same process. Ambiguous roots can still use accessibility controls. This protects screenshots and coordinate input from going to another window with the same title.

Computer Control tools refuse fields outside their advertised schema so a misspelled target field cannot change how an action is interpreted. **Take Over** in Settings → Computer Control stops the selected turn and revokes its control. Its previous references become unusable. You can continue the Chat with a new message.

## Build the Apple silicon preview

**AmpleFile Rust Development** uses its own profile under `~/Library/Application Support`, its own menu bar item and separate app, Engine and Computer Control signing identities. It can run alongside **AmpleFile**. A Connected Folder still stores portable data in the actual folder. Use disposable folders when comparing the two apps. Installed AI tools may share their vendor sign-ins.

The Mac Engine keeps a pipe open to a small reader in each provider process group and each noninteractive background job group. If the Engine crashes, the reader detects the closed pipe and stops its own group. A process that has detached into another group is outside this cleanup. Interactive jobs receive a terminal hangup. The [headless lifetime check](../benchmarks/native/engine/lifetime/README.md) tests desktop loss, reattachment and interrupted storage writes. [Automations](automations.md) use Darwin’s continuous and awake clocks to detect sleep gaps.

In **Settings → Computer Control**, choose **Check Permissions**. Choose **Allow Computer Control…** to request access for **AmpleFile Rust Development Computer**. In **System Settings → Privacy & Security**, enable it under **Accessibility** for controls and input, and under **Screen & System Audio Recording** for window images. The helper captures no audio. Return to AmpleFile and choose **Check Permissions**. A permission check can restart an idle helper after a denial. The preview has a separate identity from the released app. An ad hoc rebuild can invalidate a grant. If a switch is on and the corresponding check still fails, remove only the development helper’s old entry and request the permission again.

A Worker can open an installed app using `/usr/bin/open -a "Calculator"`, then find its window with `find_roots` in the same turn. Use `/usr/bin/open -R "/absolute/path/to/item"` to reveal a known file or app in Finder. This selects the item and leaves it closed. No app-specific Extension is needed. Start with `observe_ui` and the returned window ref. The default Mac outline uses Accessibility alone. Search it, read exposed text, wait for changes, press a button or set an editable value in the background when the app supports it.

In a macOS Open panel, use the focused dialog returned by `find_roots`. The panel can have its own window or be a sheet attached to another window. Send Command-Shift-G and observe the focused **Go to Folder** sheet. When the helper confirms that the sheet and panel belong together, `act_ui` returns a new window ref for `observe_ui`. Otherwise call `find_roots` again with the same PID. Stop if it is missing. Use Command-A and `typeText` on the focused field to replace any previous path. Check the entered path before pressing Return. Find the focused panel again and verify the selected item before pressing **Open**. The panel can close before macOS acknowledges the press. Check the receiving window for the result before considering another action. A file label can look like an editable text field. The helper treats these labels as file items when the panel supplies a file URL.

In a macOS Save panel, use **Go to Folder** for the full destination folder path. Read it back before pressing Return. The **Where** control shows the folder name, which can be shared by several paths. Enter only the filename in **Save As**. Check its extension and the destination before pressing **Save** once. Verify the result in the receiving window. Stop at an unexpected replacement prompt. The outline puts these controls ahead of the file listing in expanded panels. In column view, a long ancestor list can show just the selected and visible rows. Expand the marked list for more. Use `read_text` on **Where** to read the current displayed folder name again.

A custom picker can expose ordinary controls or draw its own rows. Observe the focused dialog, check the selected filename and confirm once. Use `press` for an accessible button. For drawn rows, inspect the window with `visualText`, check its image and use `click` on the matching `RecognizedText` ref. Recheck the selection before confirming.

A sheet replaces its covered window as an input target. A reference from the previous sheet can expire even when the host app stays open. On a sheet transition, look up the current dialog before taking the next action. The helper routes keyboard events through the foreground session for AppKit Open and Save panels and their path sheet. It checks the focused control, active app and sheet ancestry before dispatch. Other keyboard events target the chosen process directly.

Choose `mode: "visual"` to include a PNG of that window or `"visualText"` to add local Vision text recognition. The image and any recognized text are tool results that may be sent to the selected model and kept in its session. Use an image-capable model for visual work. The helper requests just the selected window and never falls back to a whole display. A recognized line is a frozen image target. Use its ref with `read_text`, `moveMouse`, `click` or `scroll`. It can be misread and does not imply the presence of a button.

Use `act_ui` with the latest `stateId`. Send `focus` before foreground input if necessary. For example, after observing a text box at pixel (230, 110) in the current window image, a batch can contain

```json
[
  {"action":"click","x":230,"y":110},
  {"action":"keypress","keys":["cmd","a"]},
  {"action":"typeText","text":"Café"}
]
```

Coordinates are pixels from the returned image’s top left, with x increasing rightward and y downward. Use the reported image dimensions even if a viewer resizes it. For a drag, send a `path` of at least two distinct points such as `[{"x":50,"y":80},{"x":160,"y":80}]`. Pointer actions use the shared Mac cursor. A right click can open a separate menu. Find it with the same PID and `kind: "menu"`, then observe that root in `visualText`. After each batch, check the returned state or find the window again if it closed. Stop on uncertain delivery and check what changed before repeating an action.

The helper checks the selected window, its geometry and the visible target before pointer input. Keyboard input requires the selected window and a confirmed focus. Secure Input and protected fields block typing. A person moving the mouse or typing invalidates an observed input state. A temporary, listen-only mouse event tap distinguishes the helper’s tagged pointer events from other input during each gesture. Before moving on to another action, it waits for the last tagged event to reach the session. Outside those gestures the helper checks event counts. It does not collect keystrokes. Stop or loss of the active turn interrupts gestures and releases held keys or buttons. Desktop-wide and cross-window drags are outside this preview.

For a button with a unique name, `act_ui` can press by its exact observed `label`. Include the observed `ref` to distinguish buttons that share a name. An ambiguous label or a mismatch with the reference stops the entire batch before input. The helper checks the label on the same button again at each press. A button that changes mid-batch stops further input. Check the earlier effects before continuing.

The Mac helper reads and writes complete messages without a fixed byte cutoff on text edits or replies. Long observations have a preview and a continuation. Use `read_text` with the returned reference and offset to keep reading. The current result stays available in full while older results may expire. On macOS, harness events and MCP calls are read to the end of each message. Saved Chats and the shared host protocol have their own size budgets. A turn still has finite resources, timeouts and the provider’s own context window.

The following instructions build the development profile. Use the [native packaging lanes](native-macos.md#choose-a-build) to qualify an installer or a signed candidate.

Use an arm64 shell with full Xcode selected, CMake, Python 3.9 or later and Rust with Cargo on the path. This build was checked with Rust 1.100.1. GPUI compiles Metal shaders at runtime.

Use Node 24 and npm 11.16.0 or later to prepare the Smart Search model. The command downloads the pinned weights into `out/index-model` and verifies them. To reuse a local copy, set `AMPLEFILE_INDEX_MODEL_SOURCE` to the full path of the GGUF file first. The packager checks the weights again and includes the licenses from this checkout.

```sh
set -e
export MACOSX_DEPLOYMENT_TARGET=14.0
export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
cargo fetch --locked --target aarch64-apple-darwin
python3 scripts/fetch-reader-models.py
npm run desktop:index-model
cargo build --release --workspace --locked --offline -j 3 \
  --features amplefile-core/llama-cpp-2 --bins --example local_candidate --example local_macos
out=$(mktemp -d "${TMPDIR:-/tmp}/amplefile-build.XXXXXX")
models="$out/index-model"
cp -R resources/index-model "$models"
weights=$(node -p 'require("./src/shared/index-embedding-model.json").file')
cp "out/index-model/$weights" "$models/"
bundle=$(target/release/examples/local_candidate target/release "$models" "$out")
app=$(target/release/examples/local_macos "$bundle" "$out")
codesign --verify --deep --strict "$app"
printf '%s\n' "$app"
```

By default the result is ad hoc signed for local testing. To give the standalone helper a consistent local signing identity, append `--sign-development-helper` to the `local_macos` command. This requires a usable, unambiguous Apple Development identity. Only the helper uses that identity. The outer app and Engine remain ad hoc signed. The app version comes from the Rust workspace. The [packaging notes](../benchmarks/native/packages/README.md#apple-silicon) describe the Engine and helper checks. Quit any running Rust preview before opening a new build. For an isolated window and CLI session, run the following in the same shell.

```sh
scratch=$(mktemp -d /private/tmp/af-dev.XXXXXX)
scratch=$(cd "$scratch" && pwd -P)
mkdir -p "$scratch/home/Documents/Sample"
export AMPLEFILE_DESKTOP_STATE_DIR="$scratch/profile"
export AMPLEFILE_CLI_STATE_DIR="$scratch/profile"
open -n -a "$app" --env "HOME=$scratch/home" \
  --env "AMPLEFILE_DESKTOP_STATE_DIR=$scratch/profile" \
  --env "AMPLEFILE_CLI_STATE_DIR=$scratch/profile" \
  --env AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1 --args "$scratch/home/Documents/Sample"
# Once the window opens
"$app/Contents/MacOS/amplefile" connected-folders list --json
"$app/Contents/MacOS/amplefile-desktop" --quit
```

Each Mac window uses its view’s display link. Once input, callbacks and animation finish, the link pauses until the next update. Run `cargo run --locked --offline -p amplefile-desktop --example frame-wake` in a graphical session to check this behavior. Leave the probe visible and untouched while it tests nested callbacks, window refresh, view updates and animation after quiet intervals. It closes when finished.

For the workspace tests, set `TMPDIR` to a short, private, physical path such as the result of `mktemp -d /private/tmp/af-test.XXXXXX`. The system temporary directory often starts with the symlink `/var`. Set `AMPLEFILE_TEST_SECOND_VOLUME` to a writable scratch directory on a separate mounted filesystem for cross-volume moves, forced interruptions, metadata checks and managed folder recovery. A disposable 256 MiB APFS disk image works. Keep Cargo’s build cache and reader model cache available if using a separate test home.

## Build a complete local Fedora bundle

See the [Linux package and installation guide](native-linux.md) for prerequisites and the release build identity.

The three application binaries run independently of Electron, Chromium, Node and a local web server. The external harness runs in its vendor-provided runtime. The isolated document reader uses Rust decoders and embedded OCR models. The embedding worker links the upstream inference library. The desktop discovers both helpers and the pinned Granite model beside the Engine. The reader indexes binary Word and PowerPoint, modern iWork text and charts, earlier iWork XML archives and package folders, and AVIF pictures including tiled grids. Offline picture OCR can check sparse or turned lettering in a second disposable reader, using the packaged PaddleOCR models. The RPM and DEB declare libsecret for image-provider secure storage, a Mesa Vulkan driver for software rendering and XDG Desktop Portal for integration.

The default workspace build includes the document reader. Run the fetch command to populate the verified model cache in `$XDG_CACHE_HOME/amplefile-build/reader-models`. The cache uses `$HOME/.cache` when `XDG_CACHE_HOME` is unset. Set `AMPLEFILE_READER_MODEL_CACHE` for both the fetch and the build to use a different location. Cargo checks the pinned sizes and digests and builds offline. The package embeds the verified models and includes their notices. [Reader model manifest](../resources/reader-models/manifest.json)

```sh
python3 scripts/fetch-reader-models.py
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --release --locked --workspace
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --release --locked -p amplefile-host --bin amplefile-engine
cargo build --release --locked --manifest-path native/linux-wayland/Cargo.toml --target-dir target --bin amplefile-wayland
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --release --locked -p amplefile-core --features llama-cpp-2 --bin amplefile-index-worker
AMPLEFILE_LINUX_RELEASE_TAG="$TAG" cargo build --release --locked -p amplefile-host --example local_candidate --example local_rpm --example local_linux_package
target/release/examples/local_candidate target/release "$RELEASE_MODEL_DIR" out/native "$RELEASE_ENGINE_DIR"
```

The last command prints the immutable bundle directory. Pass it and an output directory to `target/release/examples/local_rpm`. RPM, DEB and AppImage use the release metadata recorded by the same build. The distribution reuses `/opt/AmpleFile` and the 0.4.1 desktop entry and command. Verify the artifacts by extraction. [Linux release formats](linux-build.md)

The Fedora RPM puts each release's executable files and companions in
`/opt/AmpleFile/releases/VERSION-RELEASE`. Use the stable launchers when
qualifying desktop integration and live upgrades. The guarded signing and
repository metadata workflow is available from this checkout. [Owner release steps](linux-build.md#owner-release-steps)

A historical disposable profile fixture completed a release → Rust → release journey including Worker and task recovery. Lexical and hybrid search have separate accuracy and timing receipts on the released evaluation corpus. [Profile qualification](../benchmarks/native/profile/README.md) · [Smart Search](../benchmarks/native/search/README.md) · [Native screenshot](../benchmarks/native/window/reference/native.png)

Smart Search counts files during its folder walk and records pending reads in a
temporary SQLite table. It retains the progress total while reading files one
at a time. A file that changes between the walk and the read stays pending
until the next pass. Each finished file commits to a rebuildable WAL index
with normal synchronization and a 128-page autocheckpoint. Each file scan
uses a private scratch database with its own bounded cache. Ranked reads can
keep using their committed snapshot during a refresh. Turning off Smart Search
waits for index handles to close before erasing the cache and its sidecars.
A reader can hold an older rollback-journal index open during startup. Its
conversion to WAL waits for a later refresh. A status or ranked-search read
that cannot get a snapshot during the busy timeout reports that the index
is busy.
On Mac, Smart Search uses FSEvents for the profile and indexed Connected Folders. It filters incoming changes against the directories the index actually entered. Adding subfolders keeps the stream running. A change to the subscribed roots schedules a follow-up scan for events missed during the switch. A nested Connected Folder keeps its own subscription if its parent turns off Smart Search.

Long files write up to 250 chunks at a time and become searchable when their final group commits. An interrupted scan reuses completed files on the next pass. Lexical results are available during embedding. On Linux, the index service shares up to one eighth of the user’s inotify watch allowance across indexed folders, at most 8,192 watches including its profile watcher. When the watch budget is exhausted, the index service also polls for changes. Linux pauses background indexing in Power Saver or when a discharging battery is below 20 percent. Saved results remain searchable. Ranked results record Markdown headings, and coverage reports truncated Chat transcripts and partially indexed JSON exports.

The Linux CLI comparison checks released read, refusal and mutation responses, including file bytes, Automation copy counts and Chat archive and resume. The window also observes replies submitted by the installed CLI. A person can answer a durable question from either window showing its Worker Chat, with one continuation. [CLI contracts](../benchmarks/native/contracts/README.md) · [Window journeys](../benchmarks/native/window/journeys/receipt.json) · [Two-window questions](../benchmarks/native/window/person-questions/receipt.json)

### Reversing file-window changes

On Linux, Ctrl+C and Ctrl+X publish a file selection on the system clipboard. Ctrl+V accepts files from another file manager. A copy keeps the original and a cut moves it. The window publishes the file URI list, the GNOME copied-files format and the KDE cut marker on Wayland and X11. On Wayland, file selections and drops share the window toolkit's seat data device. [GNOME qualification](../benchmarks/native/product-parity/live-gnome/README.md) · [X11 qualification](../benchmarks/native/window/clipboard/nautilus-x11.py)

On Linux, Edit → Undo and Redo use Ctrl+Z and Ctrl+Shift+Z. On Mac, Edit → Undo and Redo use ⌘Z and ⇧⌘Z. Editing commands follow the focused text field or file list. File → Delete Selected Items acts on a file selection, while Edit → Delete edits text. A spelling-only rename such as `Draft.txt` to `draft.txt` works on case-insensitive APFS volumes and can be undone in a Connected Folder. Each file window remembers up to 50 changes in each direction across its tabs. The interactive host retains one-use inverse tokens. The installed CLI has no access to them. Undo and Redo identify the original folders and files even after the person navigates elsewhere.

**New Folder with Selection** creates **New Folder With Items** beside the selected siblings and moves them into it as one window action. In a Connected Folder, the host checks for unfinished work before it creates a safety checkpoint or a folder. The window selects the new folder and opens the Rename dialog. If placement fails after the folder was created, the window reports the failure and retains the inverse for completed moves. Undo removes the grouping folder only if its identity still matches and it is empty. The inverse is available during the Engine session.

Copy and move operations that run for at least 600 ms show progress above the path bar. The strip shows the current item and counts as the Engine stages the transfer. Stop can cancel a staged copy before publication or interrupt a same-volume move between items. A completed move remains eligible for Undo, including the completed portion of a stopped move.

On local APFS volumes, an ordinary copy synchronizes each new file and directory in its private staging folder. The Engine verifies that they share the staging device, then requests a full drive flush on the open staging directory before publishing any item. A failed check or flush stops publication. Copy errors distinguish a full or read-only destination from missing items and lost drive access. Moves that may release an original retain per-entry synchronization, as do copies on other filesystems.

On Mac, if a different local APFS volume disappears during an ordinary copy, the Engine can recognize the unfinished copy when the disk returns. At startup or before another copy to the same folder it checks the private staging folder’s marker, the parent and staging folder identities, the inventory of items it created and their change times. It keeps the folder when it cannot verify the contents, including when another file appeared inside. Cleanup is best effort. A second disconnection can leave part of a verified temporary copy on the drive. Recovery leaves moves and rollback material alone. The failed request stays failed. To copy the items again, start a new copy.

Recents uses Name, Date Modified and Where columns. Search filters Recents by name. Return opens the selected file in its default app. Folder Search groups name matches before text matches, counts a path once, and pauses after 10,000 results per run. Keep Searching resumes the saved cursor. A Connected Folder's Search can send the query to its Worker in a new Chat.

Trash opens in the current file tab. On Linux, select an item to see its original location, deletion date and size. Put Back restores the selected items. On Mac, use Finder for Put Back. The Mac app checks the home Trash and local drives. If it cannot access the home Trash, it reports the error. On both platforms, Trash lists items from drives it could check and names drives it could not check. **Try Again** rescans the drives. Delete Immediately and Empty Trash ask for confirmation. Empty Trash reads the current Trash contents after confirmation and checks the identity of each item before removing it. A running deletion can be stopped between items.

Connected Folder changes use targeted History or Recently Deleted. An ordinary file can be renamed or moved back to its original location. On Linux the host can take a new item to the system Trash and put the exact item back on Redo. A newer file occupying the original place stays in place. The window reports partial moves and retains a reverse action for the portion that succeeded. An item that Replace sent to the system Trash is recovered through Trash. A full History restore can be undone while the captured file set and contents still match the result of that restore.
Deleting a file or folder from a Connected Folder uses History when it captured all the file contents and the item has ordinary permissions. Recently Deleted retains items with private or executable modes, hard links, extended attributes, or other metadata a byte-only checkpoint cannot reproduce. It also keeps the whole item when History skips material. Files restored from a byte-only deletion checkpoint and folders it recreates use owner-only permissions. A window delete checks the selection, saves one restore point per Connected Folder, and records a receipt for each row it attempts. An ordinary Recently Deleted item can be restored while a Worker runs. The recovery destination is excluded from the Worker’s changes and from created-files handoffs. **Delete Now** asks for confirmation and records one act. Ordinary recovery uses a 65,536-entry budget for size measurement and marks over-budget trees Held when permanent deletion cannot verify them.

Renaming or moving a file within its Connected Folder works while a Worker turn is running. The rename and the command-line move leave a restore point. A move that takes an item out of the Connected Folder waits for its work to settle.

Linux uses atomic no-replace rename where available. If a Linux filesystem
rejects that operation on a single mount, window renames, transfers and
History staging claim an empty destination. AmpleFile records its identity
and checks the claim before plain rename. A move into its own descendant is
refused before claiming a name. Another process can still substitute the name between the
last check and the rename. For a folder, another process can also race
the creation and the first identity read. Other filesystems must support
the atomic operation. A crash can leave the empty placeholder behind.
Startup checks the saved parent and placeholder identities and removes an
unchanged empty claim. The check and removal are separate filesystem calls.
A crash before the identity record is durable leaves an unrecorded
placeholder for the person to inspect.

Full History restores stage in machine-local History when it shares the
Connected Folder’s mount. When History lives on another mount, the preview
uses a private stage inside the Connected Folder so rollback can rename the
original files back into place. If rollback itself is interrupted or fails,
the stage retains the originals and the error gives its location when the
Engine can report the failure. Startup and Disconnect move abandoned
stages to **Recently Deleted** as **Interrupted History Restore** folders.
Reconnect the original Connected Folder if needed, then use **Restore** to
recover the folder under a free name. A withdrawn item's matching JSON
file records its original relative path for stages created by this build.
If Recently Deleted is unavailable, Disconnect keeps the cache until
recovery can finish. Older in-folder stages created across mounts predate
the ownership record and stay in the Connected Folder.

The preview creates managed folders and new portable metadata with owner-only
permissions. The portable identity, Role and Chat directory stay private by
default, even when a linked folder's ordinary files are shared through its
filesystem permissions.

The preview requires a Connected Folder root that can round-trip through the
UTF-8 registry and CLI protocol. Connect also rejects roots in reserved
`.amplefile`, `.pi` and `.work-fold` folders, including through an alias.
This keeps hidden application and harness data outside a Worker's content scope.
A linked root keeps the absolute path selected at Connect, including symlinked
ancestors. Ownership checks also use its physical location. Reconnecting a
previously resolved preview registration through the chosen path migrates its
machine-local state and preserves its portable identity.

Window and CLI content acts refresh the Connected Folder's portable and registry timestamps. Copies retain project configuration such as `.pi/` and `.work-fold/` and omit `.amplefile/` identity. Full History captures reuse verified source and blob identities on supported local volumes. Restore checks the stored bytes. [Domain parity pass 3](../benchmarks/native/product-parity/domain3/README.md)


**Delete Connected Folder…** moves a managed folder and its machine-local History into Recently Deleted. Across filesystems, AmpleFile stages and verifies the whole folder before publishing it. If the original changes before publication, the transfer is refused. If the original changes after publication or release is interrupted, AmpleFile keeps and reports the remaining original material. Settings → Recently Deleted restores the folder and its History under its portable identity. Disconnecting or deleting a Connected Folder clears its machine-local appearance. [Managed folder recovery checks](../benchmarks/native/product-parity/folder-actions/README.md)

A managed transfer that cannot settle stays on hold. Engine startup makes one attempt at each saved transfer. In **Settings → Recently Deleted**, choose **Try Again** after the required volumes are available. The entry stays protected from permanent deletion while the transfer is unresolved.

When a Cut takes an item from a Connected Folder to another volume, AmpleFile
publishes and checks the copy before releasing the original. If History
cannot recover every part of the original, Recently Deleted keeps it whole
and the transfer result names the recovery entry. The preview leaves an
original in place when cross-volume verification cannot preserve ownership,
extended attributes, flags or hard-link identity. On Mac, a native access
control list also prevents the original from being discarded. File-window copies carry
bytes, ordinary permissions, timestamps, and link targets. A cross-volume
transfer that lands a copy without an original extended attribute retains
both paths. Recovery-store transfers still verify the original metadata.

The preview reserves `.amplefile-copy-<UUID>` for private transfer staging.
File listings and search omit these names even with Show Hidden Files, so
incomplete transfers and recovery stages cannot be selected as ordinary
content. Other hidden names with that prefix follow the ordinary visibility rule.

A cross-disk move between differently labelled SELinux mounts leaves the item
in both places when the destination's security label differs. The move
reports that the original was retained.

Linked registrations keep the written path and remember the original
directory's device, inode and resolved path. Retargeting a symlinked ancestor
leaves the original protected and the replacement unavailable to that
registration. Reconnect can repair missing portable metadata for the same
directory. A saved reconnect intent lets startup complete a History
relocation interrupted before the registry was updated.

Cross-filesystem Cut operations intentionally record their transfer state in the preview. After an interruption, the Engine uses those records to reconcile the transfer and holds an interrupted transfer when the saved identities cannot be verified.

On an explicitly selected profile copy, startup can finish a pending 0.4.1 managed deletion when the claimed folder still matches its durable identity and is inside the managed base.
In the AmpleFile Agent's **Chats** menu, **Delete Chat** moves the open Chat to Recently Deleted. Restoring puts the transcript back under its original Chat id.

### Hardware scrolling and tab switching

A private Sway/Xwayland session rendered on the Radeon 740M. Two runs per app sent 2,400 wheel inputs in total and verified 80 tab switches against the selected filename and its Info pixels. The released and native median intervals between visible filename changes were 16.64 and 16.65 ms. Their p95 intervals were 21.48 and 19.06 ms. Median tab switching took 238.98 and 18.24 ms. Native used more GPU graphics-engine time during scrolling. Xvfb software rendering showed a separate native wheel-latency regression. [Hardware evidence](../benchmarks/native/window/frames/hardware/summary.json) · [Wheel measurements](../benchmarks/native/window/wheel)

### External coding harnesses and pictures

The Engine gives each accepted harness turn a scoped connection to its product tools. Pi registers the catalog through a built-in extension attached only to that turn. The installed CLI remains available to the Worker's shell. [Pi tool registration and execution](../benchmarks/native/engine/pi-native-tools/receipt.json) A Worker can ask for a picture, add a verified Chat image to its Connected Folder, and show the resulting file. The direct OpenAI and Google image providers use machine-local OS credential storage. AI Providers manages the keys and AI Models holds the machine-wide image model choice. The installed CLI has no credential-management verbs. [Harness inventories](../benchmarks/native/engine/linux-harness-tools.json) · [Pi tool invocation](../benchmarks/native/engine/linux-pi-mcp.json) · [Picture round trip](../benchmarks/native/accessibility/picture-roundtrip.json)

Managed Pi and GitHub Copilot install with the packaged Node and npm. The
Engine uses the Pi package from npm and the Copilot package selected by the
ACP registry. The Linux registry check also opened an ACP connection to
managed Copilot and ran a Pi Worker Chat against a local model fixture.
Live Copilot needs a GitHub Copilot account. A hosted Pi turn needs a
configured Pi provider. A signed-in Claude Code Worker completed native
background waits and received AmpleFile job results after Claude Code
exited. A generated picture from the Worker appeared on its original tool
step in the Chat. [Live agent qualification](../benchmarks/native/product-parity/live-agents/README.md) · [Claude Code qualification](../benchmarks/native/product-parity/live-claude/README.md)

The private RPM upgrade and AppImage continuation have their own reproducible paths. The platform package checks and Apple-silicon build instructions live with their evidence. [Native package verification](../benchmarks/native/packages/README.md)
