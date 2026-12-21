# Product model and roadmap

This document is the durable product brief for AmpleFile. It keeps design,
implementation, and release decisions aligned as the app grows.

## Product promise

AmpleFile makes an ordinary folder understandable as a place for getting
something done, then gives that place a capable Worker.

Many people already have the right raw material (folders, files,
cloud-synchronized directories, and repeatable ways of working) but do not
think of a folder as an environment they can return to. A **Connected
Folder** closes that gap. It adds a human mental model and a Worker without
turning the folder into a proprietary format.

AmpleFile is for general computer work. Coding is one valid use, not the
organizing metaphor.

## The nouns

| Concept | User promise | Boundary |
|---|---|---|
| **AmpleFile** | The Mac app that brings folders, conversations, materials, and Workers together. | It is not the name of each folder-backed activity. |
| **Connected Folder** | One understandable place for an activity, backed by an ordinary folder. | Connecting a folder does not move or convert it. |
| **Files** | The ordinary folder contents shown for a Connected Folder. | Files are not a separate container or proprietary format. |
| **Chats** | Conversations grounded in one Connected Folder. | A Chat does not automatically receive every file in the Connected Folder. |
| **History** | Restore points and recoverable changes for a Connected Folder. | It is distinct from Chat history. |
| **Worker** | The AI helper in a Connected Folder, run by an AI agent app on this Mac (Claude Code, Codex, Antigravity, GitHub Copilot, or Pi). | Each app keeps its own sign-in; model choices are saved separately for each Connected Folder and for the AmpleFile Agent, apart from Connected Folder content. |
| **Role** | What a Connected Folder is for: a one-line purpose and, optionally, what to ask it for, what it produces, and what it accepts. A person or the Worker writes it, and the AmpleFile Agent and a parent's Worker read it to route work. | It lives in the folder's own `.amplefile/role.json`, so it is portable, and it is the one thing a Connected Folder says about itself for others to read. It describes the folder; a person's lasting preferences for how to work there stay in Worker instructions, and a Role grants no access to anything. |
| **Computer Control** | Seeing the screen and using the mouse and keyboard, for a Worker or the AmpleFile Agent, once the person allows it in Settings → Computer Control. | It is not a continuous recorder, and its setup never happens inside a Chat. |
| **AmpleFile Agent** | The agent above all Connected Folders: one conversation scope, shown in the menu-bar popover. | It is not a Connected Folder or a second Worker ([what it is](amplefile-agent-and-cli.md#what-the-amplefile-agent-is)). |
| **Automation** | A declared, inert-until-enabled set of deterministic steps that move work between Connected Folders on a reviewed trigger. | App code runs it, never a Worker conversation, and nothing Automation-shaped is written into any Connected Folder. |
| **Recently Deleted** | The machine-local holding place for anything AmpleFile removed that History could not restore (files, folders, a managed Connected Folder's folder, and a deleted Chat), kept for a retention window and restorable from Settings or the CLI. | It is not a Connected Folder, not portable, not a backup, and never empties on a verb; only retention purges it. It is not the computer's Trash either: what is moved to the Trash from a Standard Folder, an other folder, or any app is in the window's **Trash**, which the person can empty. |

## The file manager window

AmpleFile's window is a smart file manager that looks native to macOS and
Finder. It uses the same local API, file events, and desktop bridge as every
other surface.

- **Narrow windows** temporarily reduce pane widths to keep file names and
  controls visible. The toolbar drops its duplicate title when space is tight.
  The narrowest list shows names and keeps file details in Info. Widening
  the window restores the preferred pane widths and columns.
- **Window:** a sidebar, a toolbar (Back and Forward, the folder's name,
  Icons or List, Action, the **Browser** button, Search, and the panel
  button), the folder's contents, and Finder's path bar (the disk down to
  the selected item), which carries no counts and shows only a search's
  progress; while the browser is split it waits under the folder and rises
  when the pointer is over the folder. Then the Browser pane while a
  browser tab is open, and the right panel. The panel button is the
  toolbar's last control, to the right of Search and nearest the panel: it
  hides the panel (**Hide Panel**) and shows it again (**Show Panel**). The
  toolbar's **Action** button (⋯) and right-clicking a Connected Folder in
  the sidebar offer **Customize Connected Folder**, **Organize**, **Show in
  Finder**, and **Disconnect…** (or **Delete Connected
  Folder…** for a managed one); the sidebar's also
  offers **Open Terminal Here**. The Action button shows for a Connected
  Folder; **Settings** is a row at the sidebar's foot. **Organize** opens the
  panel and starts a Chat asking that Connected Folder's Worker to organize
  it, going to that Connected Folder first when another is shown. Dragging the edge beside the
  sidebar or the panel resizes it (double-click resets it; the widths are
  kept); a narrower window takes room from the panel first, so the folder
  list keeps 360px. **Open Terminal Here** opens a new Terminal window in the
  folder shown, from **File** or the folder background menu while a folder
  (not the Trash or Recents) is shown; in a folder, from that folder's own
  menu (not a package's or a link's); and in a Standard Folder or Connected
  Folder, from its sidebar menu. Terminal is always the app used, and it is
  handed only a folder: the host checks the path under its place's rules and
  passes it in a form that names a folder alone.
- **Sidebar:** flush with the window's edges and square like the rest of the
  window. **Recents** sits at the top: files changed in the last 30 days
  across the Connected Folders and the top of Desktop, Documents, and
  Downloads, newest first, with where each lives; Return opens one and ⌘↑
  shows it in its folder. Copy and dragging to another folder both make
  copies. To rename, move, duplicate or delete a file, show it in its folder
  first. Recents cannot receive a paste or drop. **Trash** follows it (see
  **Trash**). Then
  **Standard Folders** (Desktop, Documents,
  Downloads, Pictures, the home folder by the account's name, and iCloud
  Drive), then **Connected Folders**, each drawn as a folder in its own color
  with its chosen icon, then **Drives** and **Chats**. A Standard Folder that is a Connected Folder appears
  only under Connected Folders. The folder headings have a **+** at the far right:
  beside Standard Folders it adds any folder through the folder picker (kept
  on this computer only); beside Connected Folders it offers **New Connected
  Folder…** and **Connect Folder…**. Right-clicking a Standard Folder offers
  **Open Terminal Here**, Show in Finder, **Connect This Folder**, and, for one added with +, Remove
  from Sidebar. The Recents, Trash, and drive sidebar menus also offer **Open in New Tab**. A Connected Folder's dot pulses while its Worker runs and
  turns green when a Chat has an unread reply.
- **Chats** sits below Drives and lists up to six Worker Chats across Connected
  Folders. Each row leads with its Connected Folder’s chosen symbol in the folder’s
  color, or a plain tinted folder when no symbol is chosen. The Chat title and
  folder name sit beside it. **Question**, **New Reply**, and **Working** add a
  badge at the icon’s lower right.
  The detail line shows the status in color, then a middle dot and the folder
  name. A Chat without a status shows just the folder name. The row’s tooltip
  and accessible name spell out **Asked You a Question**. Chats appear in that order,
  newest first within each group, followed by the other Chats by recency.
  Reading a Worker reply in the active window clears **New Reply** for that
  Chat across this profile’s windows and tabs. A hidden panel, background
  tab or open child Chat leaves the parent’s reply unread.
  While the pointer or keyboard focus is inside Chats, status updates appear
  in place. Rows glide into their new order once both have left.
  **Show All** expands the list in place. Folding the section shows the
  number of Chats with questions or unread replies; the window remembers
  the disclosure on this computer. The section appears with the first Chat.
  Click a Chat to open its panel in a tab showing its Connected Folder. If
  no tab shows that folder, the front tab goes to its root. The **+** starts
  a message in the Connected Folder shown. A row’s **⋯** or right-click
  menu offers **Rename…** and **Delete…**. Confirming deletion moves the Chat
  to Recently Deleted.
- **Settings:** the foot of the sidebar, below the scrolling lists, ends
  with a **Settings** row with a gear, drawn as the rows above it are and
  starting at the section headings' inset. It opens Settings. No rule is
  drawn above the foot.
- **AI agent app updates** appear in the sidebar foot. When several updates
  are available, expand **AI Updates** to see each app. Running updates and
  failures stay visible. **Update Claude Code**, for example, runs
  the update in place. The row shows progress, offers **Try Again** after a
  failure, and leaves when the update finishes. The × that appears on hover
  hides that version's row on this computer until a newer version arrives;
  Settings still offers the update. The sidebar asks the AI agent apps for
  new versions shortly after launch and every 30 minutes.
- **AmpleFile’s update** sits directly above Settings, below the AI agent app
  updates. The native Mac row has a download, restart or warning icon.
  - **Update AmpleFile** downloads and checks the ZIP. A wide sidebar also
    shows the version. **Restart to Update** requires a separate confirmation.
    The Electron release labels the offer **Update Available** and combines
    download and restart in one confirmation.
  - **Downloading** with its progress. A click opens Settings → About.
  - **Restart to Update** asks before installation.
  - **Installing…** while the native Mac installer verifies the replacement.
    The Electron release shows **Restarting to Update** while quitting.
  - A quiet **Update Failed** when a download, staging step, or install
    failed. A click opens Settings → About, which has the detail and
    **Try Again**.

  A click either uses the same updater action as Settings → About's update
  button or opens About. Before any update that ends in a restart, from
  either place, AmpleFile asks **Restart AmpleFile to Update?**. The question
  names the Worker Chats that are working, with their Connected Folders, and
  says when the AmpleFile Agent is working. Rust also lists any running
  Automations. It says that restarting stops
  that work, which is not run again, and that queued messages are dropped.
  Cancel leaves the app and the running work alone. On Mac, the native app
  shows one restart prompt across all windows. It checks on confirmation
  and again after the installer prepares the update. A new turn, even in
  the same Chat, or a new Automation run brings up the revised warning.
  Quitting before the first confirmation discards the download. After
  preparation the update installs on quit. Cancel at a revised warning
  keeps the app open. A failed transfer
  or installation stays visible in the sidebar and opens About for details.

  On Fedora, DNF installs the update. An enrolled RPM shows **Restart to
  Update** after the running package has been replaced. About explains that
  updates arrive with the system's software updates. It shows **Updates are
  not available in this build.** for a disabled repository, DEB, AppImage
  or development build.

  A failed check, with nothing being updated, appears only in Settings →
  About, and retrying it only checks again. During a check the indicator
  keeps what it showed before. A screen reader hears when an update becomes
  available, becomes ready, or fails. At the sidebar's narrowest the label
  shortens (App Update, Restart, Installing, Failed). While AmpleFile is up to
  date or has no updater, its own row is hidden. **AmpleFile >
  Check for Updates…** and Settings → About are where to check. If About cannot read the updater’s status, **Try Again** reads it again.
- **Nested Connected Folders:** a Connected Folder registered inside another
  sits under it, indented, behind a caret in the left gutter. The caret (or
  the arrow keys) shows and hides the Connected Folders inside, the sidebar
  remembers which are open, a closed parent shows its nested Connected
  Folders' activity on its own dot, and going into a nested Connected Folder
  opens its parents. A folder inside a Connected Folder made with **New
  Connected Folder** can become a nested Connected Folder too, although
  managed Connected Folders live in the app's data folder; the rest of that
  folder, and hidden folders such as `.amplefile/`, stay off limits.
- **Standard Folders** are ordinary folders, not Connected Folders: no
  Worker, History, or `.amplefile/` record. The host resolves each from the
  home folder and lists it only when it exists; macOS asks for access the
  first time one is opened. Opening, Quick Look, dragging out, Rename, and
  New Folder work as in a Connected Folder; deleting is the system's **Move
  to Trash**. Anything a registered Connected Folder owns (a Connected Folder
  inside, or a folder holding one) is changed only from that Connected
  Folder, so History keeps it. The panel's **Connect This Folder** registers
  the folder; nothing moves.
- **Other folders:** any other folder on the computer opens in the window
  too, as a plain folder under the Standard Folder rules: no Worker,
  History, or `.amplefile/` record, deleting is **Move to Trash**, and
  anything a Connected Folder owns is changed only from that Connected
  Folder. It opens from Go to Folder, the path bar, Command-Up, or a folder
  handed to AmpleFile (Finder's Open With, or a drop on the Dock icon); a file opens its folder with the file selected. The host resolves
  every path to where it really is, then to the place that holds it: inside
  a Connected Folder (the deepest one) it opens there at that folder, inside
  a Standard Folder it opens in that Standard Folder, and anything else
  opens by its path from the disk, which the path bar names first. Opening a
  folder that is a Standard Folder shows that Standard Folder. An other folder
  has no sidebar row, so no row is highlighted; Back and Forward, the path
  bar, and the toolbar's title work as anywhere else.
  Nothing is registered and nothing is kept about it: the panel offers
  **Connect This Folder** for the folder shown (never for the
  disk itself), in a card under Info. The path policy is the same as everywhere: no path through
  a symbolic link (a link can be the item an action acts on, never a folder
  a path goes through), and `.amplefile/` and `.pi/` stay hidden. The
  window never goes into `/System/Volumes/Data`, where macOS gives every
  folder on the data volume a second name that is not a link (through it a
  Connected Folder would open as a plain folder): Go to Folder, Finder, a
  folder added to the sidebar, and a folder connected by that name all use
  its usual one, and search and folder sizes never walk into it. The disk's top
  lists its links (a Mac keeps `/etc`, `/tmp`, and `/var` as links into `/private`) as
  **Symbolic links** describes. A folder the
  account may not read says so (on a Mac, as for Desktop or Documents, with
  where to allow it).
- **Drives:** the section starts with the computer's own disk
  (**Macintosh HD**), the top of the file
  system, then every mounted drive the host lists, by name; hovering one
  shows its free and total space. Each opens in the computer place at its
  mount path, so it follows the other-folder rules. An ejectable drive has an
  **Eject** button beside it. Ejecting a drive takes its whole disk, so
  everything else mounted from that disk leaves with it, shown in the list or
  not. While a Connected Folder on any of it has unfinished work, the host
  refuses before anything changes, and its reason names the drive, the
  Connected Folder, and the drive that Connected Folder is on. The check
  also follows linked ancestors of registered roots. While a file
  on the drive itself is in use, the Mac refuses and nothing changes. While a
  file on another drive of the disk is in use, the Mac has already unmounted
  the drive that was asked for when it refuses: the reason names the drives
  the disk holds, and the list shows what is left. The window shows each
  reason as it is. When the Mac cannot say which disk a drive is on, the host
  treats it as sharing the disk rather than risk ejecting it under running
  work. A drive coming or going updates the list on its own, and ejecting the
  drive shown goes back to where the window opened. A drive that has stopped
  answering (a share whose server has gone) stays in the list without its
  space, and the host does not ask it again until it has answered. The host
  reads this computer's own list of mounted drives; nothing about a drive
  leaves it. In the native Mac window, a tab on a uniquely identified
  local drive can also follow an external rename to the same ordinary
  folder. If that drive disappears or a different one takes its name,
  the tab opens the home folder. No Connected Folder registration moves
  with a drive rename. See [Mac window behavior](native-macos.md).
- **Trash:** the sidebar's **Trash** shows the computer's Trash in the list
  area: what was moved to the Trash from any app, this window's Standard
  Folders and other folders included, with Name, Original Location, Date
  Deleted, and Size, newest first and sortable. A line above the list says
  how it differs from AmpleFile's own Recently Deleted (in Settings), which
  holds what AmpleFile removes from Connected Folders. **Put Back** returns
  the selected items where they were (a taken name gets " copy"; nothing is
  replaced) and its notice's **Show** opens the folder with the item
  selected. **Delete Immediately** (or Delete, or ⌘⌫) and **Empty Trash**
  delete for good: each first asks in a dialog that names what will be lost
  (the item, or how many items and how much space, drives' Trash folders
  included) and says it cannot be undone, and nothing is deleted without a
  yes. While Empty Trash or Delete Immediately runs, the view says
  **Emptying the Trash…** (or **Deleting…**), and one that takes a moment
  shows its progress with **Stop** in the operations area, as a copy does;
  after Stop the notice says how many items were deleted and how many are
  still in the Trash. The list is read again each
  time it is shown, when the window comes back, and when this window moves
  something to the Trash. Search filters it by name. On a Mac the list needs
  Full Disk Access. If the list cannot be read, **Try Again** reads it again and the Mac app offers **Open Trash in Finder**. The list headings and deletion controls appear after a successful read. macOS keeps no record of
  where an item came from that AmpleFile can read, so Put Back there points
  to Finder and the rest works. A drive's Trash is read from a disk, never
  from a network share. The list and the Empty Trash result name drives
  whose Trash could not be checked. Their items stay where they are.
- **Contents:** list and icon views, sortable columns (Name, Date Modified,
  Size, Kind), Finder keys (arrows, Shift and Command selection, Space for
  Quick Look, Command-Down to open, Command-Up for the enclosing folder
  (from the top of a place, the folder above it, down to the disk),
  Command-Delete, Return to rename, typing to jump to a name, and the
  Copy, Cut, Paste, and Duplicate keys under **Finder's file actions**).
  Icon view wraps names to two lines and expands a selected name in full.
  When the number of columns changes, a visible selection stays in view.
  If the person has scrolled away from the selection, the grid keeps the
  place they are reading. Tabs remember that position across Quit.
  On desktops with the built-in Preview, it follows the selected file and
  reloads when the listing reports a change in its size or modification time. **Try Again** rereads a file whose preview failed.
  Shift–Arrow extends or shrinks the selection from its starting item. Repeating
  a letter cycles through matching names when no filename starts with the longer prefix.
  Double-click opens a folder here and a file in its default app; an
  archive opens in its default app too, and **Extract** is in its menu; a
  Mac package (see **Packages**) opens in its app. Dragging from empty
  space, or in the list from a row outside its icon and name, draws a
  selection rectangle that selects what it touches; Shift or Command adds
  to the selection, and the list scrolls while the pointer is near its top
  or bottom edge. Right-click uses the native menu. Icons or List and the
  sort are remembered for each folder on this computer: a Connected Folder's
  folders by its portable id and the path inside it (so a moved Connected
  Folder keeps its views), any other folder by its path on disk. A folder
  never set shows the last choice made anywhere. The window keeps a few
  hundred folders and forgets the least recently set first; nothing is
  written into a folder. Show Hidden Files stays one choice for the window.
- **Folder tabs:** the window holds folder tabs, as Finder
  does. Each tab has its own folder, Back and Forward, selection, scroll
  position, search, and whether it shows the Trash or Recents; going to
  another folder in a tab starts that tab fresh there. **New Tab** (⌘T)
  opens one right after the tab in front, at the top of the folder it shows. **Open in
  New Tab** (and **Open in New Window**) is in a folder's menu and in the sidebar's menus; ⌘-click
  a sidebar place, or ⌘-double-click a folder, opens it in a new tab in front, and a middle click opens it in a
  new tab behind. The next and previous tab are ⌃Tab and ⌃⇧Tab, or
  ⇧⌘] and ⇧⌘[. **Close Tab** (⌘W) closes the tab in front (the browser tab in front while
  the Browser pane has the keyboard) and closing the last one closes that
  window alone, which leaves AmpleFile and its other windows running. The strip sits at the top of the
  folder area and shows once there are two tabs, or always with **View → Show
  Tab Bar**. A tab's title is its folder's name (the place's own name at its
  top, **Trash**, or **Recents**); two tabs on different folders of the same
  name each add as few of the folders above as tell them apart, as **Notes —
  Lab** and **Notes — Work**, and the full path is its tooltip. Tabs reorder
  by dragging within their own window. Right-click a tab for **Close Tab**,
  **Close Other Tabs**, or **Close Tabs to the Right**. With the strip focused, Left and Right
  select adjacent tabs and Home and End select the first and last. Items dropped on a tab move or copy into its folder under the
  same rules as dropping on the list, and items held over a tab bring it to
  the front. The tabs, their folders, Back and Forward, and the one in front
  come back when the window reopens, from this computer only, each window
  with its own. A restored Recents tab reads the latest files as it opens.
  Disconnecting a Connected Folder removes it from Back and Forward across tabs
  and windows. The panel
  follows the tab in front: its Info, History, and message box are for that
  tab's folder, and each tab keeps its own open Chat. A Chat in a tab behind
  stays open out of sight, so its reply goes on and shows where it was;
  closing a tab closes its Chat without stopping a reply, which keeps running
  and stays in the Connected Folder's History. Copies, moves, and the other
  operations in progress belong to the window and keep running when the tab
  that started them closes. The Browser pane and its web tabs stay one set
  for the window.
- **Thumbnails:** icon view shows a picture's or a PDF's first page in its
  tile (PNG, JPEG, GIF, WebP, BMP, AVIF, and PDF; SVG, HEIC, TIFF, RAW, and
  video keep their icons), drawn by the host from the file and cached by its
  size and date, so a changed file gets a new one. Only the tiles near the
  view ask, a few at a time with the ones in view first, and a tile scrolled
  away withdraws its request; anything the host cannot draw keeps its icon.
  The list keeps icons. Info and a tile share a thumbnail when both ask for the
  same size. Info follows the selected file, including edits to an open SVG.
- **Get Info:** Info follows the selection, and **Get Info** (⌘I; in File,
  an item's menu, and the folder background menu) asks for
  it outright: it opens the panel if it is hidden, leaves an open Chat's view
  (the Chat keeps running), and shows Info for that item, or for the folder
  shown when nothing is selected.
- **Folder sizes:** Info measures the folder it describes (a selected folder,
  a folder selected in Search, or the folder shown), saying **Calculating…** meanwhile,
  then its size and how many items it holds. At the top of a Connected Folder
  or Standard Folder, or in an other folder, **Calculate Size** beside the item
  count starts the measurement, and the size takes its place. A size measured
  this session stays when the person leaves Info and returns, and other
  selections reuse it; a failed measurement offers **Try Again**. The host
  stops after 10 seconds or a million items; then Info says "At least …" and
  "More than … items". Why the figure is a minimum, and that some items could
  not be read or another drive attached inside is not counted, is on the Size
  row for anyone who points at it; Info prints no note of its own under the
  list. Links are not followed, and
  AmpleFile's and Pi's hidden folders are left out. A folder measured this
  session shows its size in the list’s Size column. Sorting by Size uses the
  measured byte count, including a partial count marked ≥. Browsing the list
  leaves unmeasured folders alone. The disk itself is never measured.
  [See a folder selected in Search.](images/search-folder-info.png)
- **Big folders:** a folder lists completely up to 200,000 items; one that
  holds more shows 200,000 of them with a note that some items are not
  shown. Only the
  rows (or rows of tiles) in view are drawn, so a folder of 100,000 items
  opens in about the time the host takes to list it and scrolls smoothly;
  selection, the keys, the selection rectangle, and screen readers' row
  counts cover every item, drawn or not.
- **Dragging:** files and folders drag alike. Dragging a selected item
  drags the whole selection, and an unselected item drags alone: out to
  other apps, or onto a folder row or a sidebar place in the window, where
  they move as a move by paste does (a move between places follows the
  rules under **Finder's file actions**, with the same refusals and History
  restore points). Items dragged in from Finder are copied into the folder
  shown, or the folder row they are dropped on; in a Standard Folder or an
  other folder that needs the desktop app, which knows where they are.
  Nothing drops into itself or a folder inside itself, nothing drops into a
  link, and a nested Connected Folder never drags. A link drags as the link
  itself. A drop whose names are taken asks first, as a paste does. The Rust
  preview offers local file URLs to other Mac apps as copies. A drag within
  AmpleFile follows its usual move rules. In the Mac preview, hold Option
  when dropping in another folder to make a copy. A file dragged from
  Recents always copies. On Linux an outbound drag offers
  the selected local paths to the receiving app, which controls the accepted action.
- **Show Hidden Files:** the View menu's **Show Hidden Files** (⇧⌘.)
  shows what Finder hides (names starting with a period, Finder's
  custom-icon file, the home folder's Library, and at the disk's top the
  Mac's system folders such as `usr`, `private`, and `Volumes`), dimmed, in every Connected Folder, Standard Folder, and
  other folder, the disk's top included; turning it off hides them again. It
  is one setting for the window, kept on this computer like the view, and
  the menu's check mark follows it. `.amplefile/` and `.pi/` never appear.
- **Symbolic links:** a link is listed by its own name with a small arrow on
  its icon, and its Kind says what it points to (**Link to Folder**, **Link
  to PDF document**, or **Broken Link**); Info shows the item it points to as
  **Original** (or **Missing**). Opening a link to a folder goes where that
  folder really is, as if its path were typed in Go to Folder; opening a
  link to a file opens that file in its default app; a broken link says so
  and opens nothing. **Show Original** goes to the folder holding the item
  it points to, with that item selected. Everything else acts on the link
  itself, never on what it points to, a broken link included: Rename,
  Delete (Move to Trash in a plain folder), Copy, Cut, Duplicate, Move, and
  Compress, and dragging it. A copied or moved link is made again as a link
  pointing where it did (a relative link is kept as written, so it can read
  as broken in its new folder); Compress stores it as a link, and Extract
  makes a link again when it points inside what Extract made. History keeps no
  copy of a link, so a link deleted in a Connected Folder waits in Recently
  Deleted, and History's restore point undoes its rename or move. Nothing
  is ever written through a link or into a linked folder: a link is never
  a folder a path goes through, so New Folder, Paste, a drop, or adding
  files into one is not offered, and the host refuses each. Attaching a
  link to a Chat is not offered.
- **Packages:** on a Mac, a folder Finder shows as one item is one item
  here too: an app (`.app`), a bundle or plug-in, an installer package
  stored as a folder, a Photos, Music, or TV library, an iMovie, Final Cut
  Pro, Logic Pro, or GarageBand project, a Keynote, Pages, or Numbers
  document, an `.rtfd`, an Xcode project, workspace, or playground, a sparse
  bundle, and the like (`src/shared/mac-packages.ts`; a `.framework` is a
  plain folder, as in Finder). The host marks them, and links to them, in
  every listing on macOS only. Double-click, ⌘↓, and Open open one in its
  default app through the same path a file takes, so an app launches; a
  link to one, as `/Applications/Safari.app` is, opens the app it points
  to. That path asks macOS to open it as a Finder double-click does, so
  Gatekeeper checks an app marked as downloaded, one Extract made from a
  downloaded archive included, before it first runs. Its menu offers **Show Package Contents**, which goes inside, and no
  New Folder, Paste, Open in New Tab, or Connect This Folder; a drop on it
  lands in the folder shown. Its Kind says what it is (**Application**,
  **Pages document**, **Photos library**). Copy, move, Compress, drag,
  search, and Info's size treat it as the folder it is.
- **Finder's file actions:** ⌘C copies the selection, also onto the system
  pasteboard so Finder can paste it; ⌘X cuts it:
  the items stay where they are, drawn dimmed in every window, until ⌘V in
  any window moves them, under the same rules as a move by paste in the
  window that cut them. ⌘V pastes what was copied or cut here, in another
  window, or in Finder (the desktop process reads the pasteboard and pastes;
  the window never reads the clipboard); ⌥⌘V moves what was copied; ⌘D
  duplicates. A paste that asks about taken names first then carries
  exactly what it asked about: if the pasteboard changed while the question
  was open, the paste is refused and says to paste again. A Mac's
  pasteboard has no Cut marker, so ⌘X puts the files there as Finder's Copy
  does, and the desktop app remembers the Cut by exactly what it put there.
  The Cut is forgotten, and no window draws it any more, once it is pasted;
  once **Esc** cancels it (with nothing selected, in a folder that shows a
  cut item); once any of its items is no longer where it was cut (renamed
  or deleted since, or moved by a paste that failed or was stopped partway);
  each of these leaves nothing to paste. On a Mac it is also forgotten once
  the pasteboard holds something else: a Copy here, text, or anything
  another app copies. Finder copying the same files afresh is a Copy of
  them, never the Cut, and pastes as a copy. Elsewhere the clipboard holds
  the items' paths as text, and the Cut lasts while it still does, so
  forgetting a Cut never empties text copied since. A Copy of items, a Copy
  button, or a copied address here forgets the Cut at once; anything else on
  the pasteboard is noticed when a window comes to the front or at the next
  paste. The Edit menu's Cut, Copy, and Paste do the same while the folder
  list has the keyboard.
  The right-click menu (the native menu on the Mac, the window's own with
  the same items elsewhere) adds Copy, Cut, Duplicate, Compress, **Extract**
  for an archive, New Folder with Selection, and Paste Here. Files dropped
  on a sidebar place go to its top.
  - **Progress and Stop:** a copy, move, paste, drop, Duplicate, Compress,
    or Extract that takes more than a moment shows in an operations area at
    the foot of the folder, above the path bar: what it is doing, its items
    and bytes, the item in hand, and **Stop**. A quick one never shows. The
    window stays usable meanwhile, and several run at once. Stop ends at the
    next safe point and the notice says what was done and what was not: the
    finished items stay (with their restore point), the item in hand is
    taken back, and the rest are not done; a stopped move between places
    keeps the items that had already left their source where they went, and
    the rest stay where they were, with any copy made of them across disks
    taken back (the notice names a copy that could not be). A stopped
    Compress or Extract makes nothing.
  - **Taken names:** when a copy, move, paste, drop, or Extract would land
    on names already taken, the window asks once, before anything is
    written: one clash at a time, both items' kind, size, and date, and
    **Keep Both** (the " copy" name), **Skip**, **Replace**, or for two
    folders **Merge** (with what to do about same-named items inside), with
    **Apply to All** while more wait, and **Stop**, which does nothing.
    If two transfers encounter a taken name, the window presents their
    questions in order. Each answer applies only to its transfer.
    Apply to All never replaces a folder with a file or a file with a
    folder; those are replaced only when chosen for that item. Duplicate
    always keeps both with the " copy" name. An item that is, holds, or sits
    in a nested Connected Folder is never replaced or merged into.
    **Merge** puts a folder's items into the folder already there, and its
    answer about same-named items inside is that folder's own: each one,
    however deep, is kept beside the item there, skipped, or replaces it
    under Replace's rules, and folders of the same name inside are merged
    the same way. Two folders merged in one operation each follow the answer
    given for them, and a Merge applied to all gives its answer to every
    folder it merges. The question is asked when the folders hold same-named
    items. Extract asks without a count because its check reads only enough
    to identify the item that will land. A folder whose items were all skipped is
    left as it was. After a
    Replace the notice says where the old item went: History keeps it in a
    Connected Folder (⌘Z brings it back), Recently Deleted holds what
    History could not keep, the system Trash takes it in a plain folder, and
    where no Trash can take it, it is gone and the notice says so.
  - **History and Undo:** every change keeps a History restore point in
    each Connected Folder it touches (a Standard Folder has none), and ⌘Z and
    ⇧⌘Z undo and redo the last file change. A move inside one Connected
    Folder, and every copy, is undone through History. A move between
    places, or between plain folders, is undone by moving the items back:
    each to the folder it came from, under the name it had, and a folder a
    merge emptied and removed is made again. A plain folder has no History,
    and an item renamed out of a Connected Folder is the item itself, with
    things History does not keep, so it is moved back, never made again
    from a restore point. That is a move of its own with the rules under
    **Moves**, so putting items back out of a Connected Folder waits for
    its unfinished work; ⌘Z then says so and keeps the step for when the
    work is over. That is the one case in which a step stays: anything else
    that fails is said once, in plain words, and the step ends, so an item
    that can never go back does not block the changes made before it.
    ⌘Z never says it undid a move when an item did not go back. An item
    that is no longer where the move put it (renamed or removed since) is
    named, and the others still go back. An item whose name is taken by
    now in the folder it came from is not put back: it is never given
    another name and never put in place of what is there, it stays where
    the move put it, and ⌘Z says so by name, with where it is. So it says
    of an item whose move back failed, of one that went back but is also
    still where the move put it, and of one that went back except for a
    part that could not be removed. What the move replaced in the target
    Connected Folder comes back from that folder's restore point, which
    also takes away a copy that stayed in both places. That restore point
    is run only when every item went back cleanly and the original of each
    retained copy still holds its contents, checked byte for byte along
    with modes, links, and the Mac metadata the copy holds. Otherwise ⌘Z
    keeps the copy and says History has the restore point. A copy the move left in a plain
    folder, of an item that never left its source, has no History to take
    it away: it stays, and ⌘Z says so. ⇧⌘Z does such a move again, for the
    items that went back, unless the move replaced something or merged
    folders. When a Replace sent something to the Trash or it is gone, ⌘Z
    says plainly that it cannot bring it back, and so it does when a move
    left only copies in a plain folder because nothing could leave where it
    was.
  - **Moves:** a move inside one Connected Folder is History's move. A move
    between plain folders (Standard Folders, folders added to the sidebar,
    and any other folder) is a plain move, as Finder's. A move between
    places (two Connected Folders, or a Connected Folder and a plain
    folder) takes each item out of its source under that place's rules and
    leaves a receipt for each. Out of a Connected Folder that is its
    delete, with the delete's receipt and a restore point for what leaves;
    the move refuses, before anything changes, while that Connected Folder
    has unfinished work (a running turn or a question waiting on an
    answer), and for an item that is, holds, or sits inside a nested
    Connected Folder, whichever way that one's path was written when it was
    connected (another letter case, an accent spelled the other way, or
    through a linked folder). Into a Connected Folder the arrivals get a
    restore point there, and a Replace waits for that folder's unfinished
    work, as any Replace there does; an item replaced in a plain folder
    goes to the system Trash. A plain original leaves only while no
    Connected Folder owns it or sits inside it, compared by its path as
    written and as the disk resolves it, so another letter case, an accent
    spelled the other way, or a linked folder on the way names the same
    Connected Folder; that is checked before anything changes and again as
    the item goes, inside the journaled step. Nothing goes to the Trash for
    having moved: the item is not deleted, it is in the other place. A copy
    leaves a folder's `.amplefile/` behind; a move carries it, so a
    disconnected Connected Folder keeps its identity and Chats. A plain
    folder has no Worker, so nothing there is waited for. Items taken in
    one move from more than one Connected Folder, or from a Connected
    Folder and a plain folder together, are copied, and the notice says the
    originals stay.
    - **On one disk, the item is renamed.** It goes at once and whole, the
      same item under the other folder, with everything it has: its
      resource fork, Finder tags and comments, a download's quarantine mark,
      its access rules, flags, and dates. Nothing is copied, so nothing is
      checked, nothing is in two places, and nothing is set aside in
      Recently Deleted. An item that cannot leave its folder (the folder,
      or the item when it is a folder, cannot be changed) stays where it
      was, whole, and the others still move. A drive that cannot claim the
      destination name safely leaves the original in place.
    - **Across disks, it is copied, and then the original goes.** An item
      History could not keep all of, where the copy did not carry the rest
      or the rest is a Connected Folder's identity, leaves its Connected
      Folder whole, for Recently Deleted, with whatever it holds by then.
      Every other original is erased, and only while all of this holds. It
      is still exactly the item the copy read: the same entries, each the
      same file at the same size, modification time, and change time as
      when its bytes were read (a file read within one tick of a disk's
      coarse clock, as FAT's two seconds, is compared with its copy byte
      for byte instead), every link pointing where it did, nothing added
      and nothing gone. The copy holds all of it (every folder, every file
      at the same size and date, every link, and any `.amplefile/` it
      carried). No folder in it that holds something, nor the folder it is
      in, is read-only, so that all of it can go; AmpleFile never widens an
      original's permissions to remove it. And the copy lacks nothing else
      the original has: see **What a copy carries**. The checks leave out
      `.DS_Store` inside a folder. Finder uses it to remember the folder's
      window settings. All of this is
      checked before the copy replaces anything; that the original is still
      what the copy read is checked again as it goes, and for a plain
      original so is that all of it can go. A locked file is not seen
      before its removal is tried.
    - **When an original across disks cannot go.** It stays where it was,
      whole, and its copy stays too, so the item is in both places and the
      notice names it and why; the copy then drops the `.amplefile/` the
      source still holds, and the move names any it could not drop. A copy
      that was to replace an item replaces it only once the checks have
      passed: when they refuse, the item there stays, the copy is taken
      back, and the original is only where it was. The other items still
      move. Removing a folder is not all-or-nothing, so when a removal
      fails the original is looked at again before anything is said: if
      part of it went, the item is said to have moved, because all of it is
      now only in the target, the notice names what is left where it was,
      and ⌘Z moves the item back rather than taking the copy away. An
      original that is already gone when its turn comes has nothing to
      remove; the item is where the move put it.
    - **What a copy carries.** A copy made by AmpleFile (Copy and Paste,
      Duplicate, a drop from Finder, and the copy a move across disks
      makes) carries each file's contents, permissions, and modification
      date, each folder's permissions and modification date, and each link
      as it is. It does not carry extended attributes (a resource fork,
      Finder tags and comments, a custom icon, a download's quarantine
      mark), access rules, the flags that hide or lock an item, or creation
      dates. So a copy of a text clipping is empty, and a copy of a tagged
      file has no tags; the original has them still. A move must not lose
      them, which is why it renames on one disk, and why across disks an
      original stays where it was, with the reason, when it has an extended
      attribute or a hide or lock flag its copy lacks, when it has a Mac
      access control list, or when its extra metadata could not be read.
    - **Where items go.** Nothing is copied, moved, compressed, or extracted
      into a nested Connected Folder named through its parent, or into a
      folder inside one: the window opens a nested Connected Folder as
      itself, and a request that names it through its parent is refused.
  - **Compress and Extract:** Compress writes the archive beside the items
    under a hidden working name, with the 64-bit ZIP records a large archive
    needs and with each item's Unix mode, and stores a link as a link. Compress
    and Extract support ZIP central directories up to 256 MiB, with the entry
    count limited by that directory size. Compress refuses to start, and stops,
    when the disk would keep less than 256 MB free. Compress applies
    Extract's entry-path rules before writing the archive. For a path with a
    backslash, Compress shows “The selected item has a path that cannot be
    extracted.” When a person directly selects a path with a backslash in a
    Connected Folder, the folder path check shows “Choose a content path
    inside this Connected Folder.” For an archive path that starts with a
    drive-letter prefix such as `a:b`, Compress shows “An archive entry would
    land outside its folder. Nothing was extracted.” For an archive path over
    4,096 bytes or 128 components, it shows “Archive entry path is too long.”
    **Extract** works as Finder's Archive Utility does: a
    `.zip`, `.tar`, `.tar.gz`, or `.tgz` whose whole content is one file or
    one folder, of any name, gives that item beside it, so Compress then
    Extract gives the item back; an archive of several items gives a new
    folder beside it named after it, never with a leading dot
    (`.agents.zip` gives `agents`). An archive whose one item is a link, a
    hidden item (`.env`, `.agents/`), or a file or folder named as Pi's
    project instructions (`AGENTS.md`, `AGENTS.override.md`, `CLAUDE.md`),
    and an empty archive, give that folder too, so nothing hidden or read as
    instructions lands straight in the folder unseen. Names are compared as
    a Mac volume compares them, so a look-alike (`agentſ.md`) counts, and
    once extracted the volume is asked again whether the one item opens as
    an instructions file. The resource forks and attributes a Mac stores
    beside each item (Archive Utility's `__MACOSX`, and a `._Name` file that
    is AppleDouble or sits beside its `Name`, as a Mac's `tar` writes them)
    and what Extract leaves out are not items and are not written; any other
    `._Name` file is an ordinary file. It works at any
    size and, when done, selects the item or folder it made; a taken name
    asks the name-clash question about that name (reading only enough of
    the archive to know it, and no more than 64 MB of a tar, past which a
    first item is taken as the one item; should more follow, they land in
    the folder named after the archive, keeping both names); it is the
    archive's menu item, and double-clicking an archive still opens it in
    its default app. On a Mac, an archive marked as downloaded passes that
    quarantine mark to everything Extract makes before it takes its name,
    as Archive Utility does, so an app from it gets Gatekeeper's first-open
    check; if the mark cannot be read or carried, nothing is extracted. A
    package (see **Packages**) stays whole. A Merge of its enclosing folder
    keeps a same-named package beside it, or skips it when the inner choice
    is Skip. When Extract makes a package at the top level, the name-clash
    dialog omits Merge.
    Nothing extracted is runnable beyond the execute bits the archive
    records (never setuid, setgid, or sticky); a link is made only when it
    points inside what Extract made (inside the one folder, when that is
    all the archive holds). A Merge keeps links whose targets stay inside
    a folder that arrives whole and reports the other links as skipped.
    Hard links, special files, `.amplefile/`,
    `.pi/`, and `.work-fold/` entries (and any name a Mac volume would take
    as one of them, such as `.ampleﬁle`), and entries that would land
    outside are left out or refused; and the same 256 MB disk guard applies. A
    damaged or password-protected archive says so.
- **Path bar and Go to Folder:** clicking an item in the path bar copies its
  path; double-clicking a folder opens it, above the place's top too, where
  it lives (see **Other folders**). A folder segment within the current place
  offers **Open in New Tab** and, in the desktop app, **Open in New Window**.
  A long path keeps the disk and its
  last four items whole with "…" between. The button at the bar's start, or
  ⇧⌘G, opens Go to Folder as Finder has it: a path field (a full path, "~/…",
  or a name inside the folder shown) over the names that complete it, with
  folders first and names in natural order. Tab completes a suggestion, the
  arrow keys choose, and Return opens the chosen
  path. Escape dismisses the sheet even during a lookup. Editing the path
  discards its old suggestions and shows the result of the new lookup as it arrives. A file's path opens its
  folder with the file selected. It opens any folder or file on the
  computer, completes names in any folder, and says so plainly when nothing
  is at the path or it is hidden AmpleFile or Pi data.
- **Search** reads names and contents. The toolbar entry expands when focused
  or when it contains a query. Ctrl+F focuses it and selects the query.
  **Clear Search** keeps focus in the entry. Escape from the entry clears
  the query and returns focus to the contents. A scope bar offers **All Connected
  Folders** (while any exist) or the folder shown; results list name
  matches, then text matches with the words around them, in Name, Match, and
  Connected Folder columns. In a Standard Folder or any other folder the
  host's folder search reads names and file text below the folder shown,
  and that list has a Where column; hidden items there are searched only
  while Show Hidden Files is on. Search finds everything: the host answers a
  bounded page at a time (a Connected Folder's names, links included, up to
  20,000 entries or 500 matches a page, its file text up to 200 matches a
  page), and the window asks for the next page itself until the search
  reaches its end, adding matches as they arrive, names first. While it
  runs, a note at the foot of the results says so with **Stop**, and the
  path bar counts what it has found ("Searching… 240 found"). Stopped, or
  paused after 10,000 matches so a runaway search never fills memory, it
  says so with **Keep Searching**, and the path bar counts with a plus
  ("240+ items"). The note stays in view however far down the results go,
  and the list draws only the rows in view, so thousands of results scroll
  quickly. Down Arrow moves from the search field to the results. The arrow
  keys keep the chosen result in view, and Return opens it. A Mac app or
  document bundle opens the same way it does from its folder. A file whose
  text matched first moves into the name matches when its name is found. Search says when something was skipped because it could not be
  read or changed during the search.
  In a Connected Folder, Search also shows **Best Matches** above those
  results: the index's ranked hits, each with the file's name and folder (or
  the Chat's title), where in it ("Page 3", "Lines 12–18", a heading or
  sheet), and an excerpt; opening one does what opening that file or Chat
  does elsewhere, a hit that changed since it was indexed is marked, and one
  quiet line says when the index is still catching up or files wait to be
  indexed (or "Ranking…" while
  the ranked half is still on its way)
  ([the index and ranked search](index-and-recall.md#the-window)). Best
  Matches belong to the query: they are asked for once, with the first
  page, and stay while later pages arrive, after **Stop**, and through
  **Keep Searching**. Connected Folders inside a plain
  folder are left to their own search,
  which applies their rules, and the results say so with **Search All
  Connected Folders**. Selection is accent-colored while the contents have
  focus. Where a Worker exists (in a Connected Folder, or searching all of
  them), the last row of results asks the Worker to find it by what the
  person remembers; Return with nothing chosen does the same.
- **Browser pane:** the built-in browser's tabs, under the folder's contents
  ([Built-in browser](built-in-browser.md#the-browser-pane)). The toolbar's
  **Browser** button turns it on, with a new tab if none is open, and off,
  which puts it away with its tabs still open; with no tab open the window
  has no pane. Three buttons at the strip's end choose its size, the one in
  use pressed: **Hide Folder** gives the page the whole area, **Split View**
  shows the folder above it with a slider between, and **Hide Browser** folds
  the browser down to its tab strip. The tabs belong to no Connected Folder: the sidebar and
  the panel keep the Connected Folder shown, so a Chat can be watched beside
  the page its Worker is using. A tab a Worker opens arrives as the strip
  alone, with the running dot; the page shows a **Worker in …** marker that
  opens that Chat. A site's question shows in a bar above the page with
  **Block** and **Allow**, and only the person answers it; with the page out
  of view, a notice offers **Show Page**. Pages show only here, and the
  window is there with or without a Connected Folder.
- **Right panel:** **Info** shows the selection (a picture or PDF shows its
  larger thumbnail, an SVG shows itself; files show Where, Modified, and
  Size; folders add their measured size, see **Folder sizes**; a file of a
  Connected Folder adds up to five **Related** files from the index when it
  has any). Items without a thumbnail show their icon beside their name and kind.
  In Recents and Trash, Info describes the place or the selected item. Their
  lists and search results have a fixed list view. A background click in these
  lists offers no commands for the folder previously shown.
  At a Connected Folder's top level its large icon, name, and a quiet line with
  the item count (and its size once measured) sit centered above
  two tiles side by side, **Smart Search** (its state as one
  mark: a green check when up to date, amber while it works, waits, or needs
  the person, red when search cannot open, gray when off) and **Customize**,
  followed by **Automations**: the folder's switches, including its ready-made
  Automations ([Automations](automations.md)), open by default. Its heading
  closes and opens them with a short animation, and AmpleFile remembers a
  closed section on this computer. Smart Search starts off. Choosing its tile enables indexing
  for that folder. Once enabled, choosing the tile opens Smart Search in Customize.
  **History** lists file changes, newest first, with their dates and times.
  **Show More** expands a long list, and **Try Again** retries a failed read.
  Left and Right switch between focused panel tabs. In a Chat, the title
  menu lists this Connected Folder’s Chats, newest first, with their activity
  and the current Chat checked. **New Chat** opens the message box.
  Back returns focus to the panel tab. In the window and the AmpleFile Agent popover,
  a small grey mark at the right of the Chat header identifies the AI agent app
  the Chat runs on: the running turn's app while a turn runs, otherwise the app of
  the chosen model, so it changes with the model selector; with no chosen model it
  shows the last turn's app. Hover over it for the app’s name. A delegated Chat
  shows its own. The mark appears only when the app is known. Both the Worker Chat and the AmpleFile Agent popover read the newest
  50 messages first. Opening or returning to either Chat follows the latest message
while rows finish loading. Scrolling back reveals **Latest** to return to the
end. **Load Earlier Messages** reads the preceding page
  and keeps the reader's place. A change offers **Undo** (a "Before …" restore
  point) or **Restore**; with one
  file selected, History lists that file's versions, marks the **Current**
  one, and offers **Restore** on the others. Each runs at once and leaves its
  own restore point, which the notice's **Undo** goes back to. A deleted file
  comes back this way.
- **Message box:** at the foot of the panel on both Info and History, reading
  "Work in <folder>", "Work on this file", or "Work on these N items". The
  selection goes to the Worker as path references it reads with its own
  tools (a folder too), shown as a removable chip; with nothing selected in a
  subfolder, that folder is the reference. Sending opens the Chat in the
  panel with a back button and a **Reply** field. A small row under either
  field shows the Worker's model (and, in a Chat, its context circle), or
  **Set Up AI** when no AI is connected. It is AmpleFile's ordinary Chat, so
  Stop, questions, and the Worker's steps work the same way, and a Chat left
  running keeps going while Info is shown. There are no automatic AI file
  summaries. Outside a Connected Folder there is no Worker to message and no
  message box: a card under Info says so and offers **Connect This Folder** for the folder
  shown (never the disk itself, or the Trash) and, with no AI connected,
  **Set Up AI…**.
- **Suggested requests** appear above the message box on Info. With nothing
  selected, the Connected Folder’s chosen model (or the Worker Model) writes
  up to four requests in the person’s words. The AmpleFile Engine gives it
  names and kinds from the folder shown, short excerpts from up to three text
  files, recent Chat titles and latest requests, the Role, and a bounded part
  of the Worker instructions. The same call chooses ready-made Automations
  for the card at the Connected Folder’s top level. Info waits briefly for
  navigation to settle and keeps the answer for that folder path and model
  during the session. Plain requests cover the wait, an unavailable model,
  and a selection. Choosing a request sends it to the Worker.
- **What the Worker changed:** after a Worker reply (an Automation's Chat
  step included), the files it added, moved, or changed carry a small dot in
  the list and icon view. With no selection, the Connected Folder's **History** tab shows a
  receipt above its changes, listing the first few filenames with **Undo** and
  **Done**. The receipt compares the turn's own "Before turn" and "After
  turn" restore points, so nothing changed after the reply (a paste, a move
  in, an edit) is counted as the Worker's. **Undo** puts back only those
  files, each only while it is still as the turn left it; a file changed
  again since stays as it is, and the notice says how many were kept. Undo
  takes its own restore point first, so ⇧⌘Z redoes it. **Done** clears this
  receipt and its markers in every window showing the Connected Folder.
  [See the Worker change receipt in History.](images/worker-changes-history.png)
- **Set Up for Me:** right after a folder is first connected, Info opens with a
  card at its top, **Set Up This Folder**, with **Set Up for Me** and **No
  Thanks**. Either answer closes the card for good; the card is the only
  place the window offers it ([Set Up for Me](#set-up-for-me)). With no AI
  connected, the card stays until Set Up AI is finished and the message is
  sent. A folder
  connected while the window is open brings the panel to Info, so the card
  is in view.
- **A message needs AI:** With no AI connected, sending from the message box,
  a suggestion, Organize, or Set Up for Me opens Set Up AI first and then
  sends.
- **Notices:** one card for everything the window says, errors included: an
  icon for its kind, the words, one action, and Close, stacked over the
  folder list. Errors stay longer and carry a red edge. A file operation
  still running shows instead in the operations area above the path bar, a
  row in the same card style with its progress and Stop (**Finder's file
  actions**).
- **Disconnecting a Connected Folder:** the Action menu or the sidebar's
  right-click menu offers Disconnect…; a linked folder and its files stay
  where they are, a managed one moves to Recently Deleted, and the host still
  refuses while its work needs it.
- **Settings and dialogs:** Settings (⌘, or the sidebar's Settings row), Connect AI,
  and the other dialogs open over the file manager in
  its own look. The Settings window is a sidebar of pages beside grouped
  white cards on gray: line icons, a gray pill for the page shown, the page's
  name as its toolbar, groups as headings over white cards, and choices as
  the file manager's pop-up buttons, fields, switches, and segmented
  controls. Settings →
  Appearance restyles the file manager (see
  [Application appearance](application-appearance.md)), and Settings'
  buttons open their targets in the file manager: a result file is shown
  selected where it lives. Shortcut Keys lists the file manager's keys.
- **Customize Connected Folder** has the Connected Folder's Name, Icon, and
  Color; its **Worker**, the model for the Worker's next message (the same choice
  Settings → AI Models shows in that Connected Folder's row) and the Worker
  instructions; its **Role** ([Roles](#roles));
  and its **Smart Search**. It is drawn as Settings is, a heading over a card
  for each section. A chosen icon is stamped on the Connected Folder's folder
  as macOS draws a symbol on a folder
  ([Connected Folder customization](connected-folder-customization.md)).

### Windows

In the native Mac window, **File → Close Window** (⇧⌘W) saves the window’s
folder tabs and drafts before closing it. **File → Close Tab** (⌘W) closes
one tab. Closing the last file window leaves accepted work running.
**Window** lists open windows and offers **Minimize**, **Zoom** and
**Bring All to Front**. **View → Zoom In**, **Zoom Out** and **Actual
Size** scale the contents of the file windows together. The AmpleFile
Agent keeps its own size. **Edit** applies to the focused text field or
file list. In a native Open or Save dialog, macOS handles text editing.

AmpleFile can show several file manager windows at once. **File → New
Window** (⌘N) opens another window at the folder the front
window shows, or at the home folder, a step down and to the right of it, so
two windows never sit exactly on top of each other. **Open in New Window**,
beside **Open in New Tab** in a folder's menu and the sidebar's menus, opens
that folder in a window of its own. A window opened at a folder, or handed
one as it starts, shows that folder from its first frame, never another
Connected Folder first, so its message box reaches that folder's Worker
from the start. **New Connected Folder** is ⌥⌘N.

- **Each window is its own:** its folder tabs (each with its folder,
  selection, and Chat), panel, Browser pane tabs, and size and place on the
  screen, and the Connected Folder it shows, which names the window in its
  title. The window's title, Open Recent, and **New Window** follow the tab
  in front; while that tab shows a plain folder, the computer, the Trash, or
  Recents, the window shows no Connected Folder and is titled AmpleFile. Every window sees the same Connected
  Folders, Standard Folders, drives, Trash, running Chats, running file
  operations, and Cut, so a change made in one (a rename, a new Connected
  Folder, a finished copy, items cut) shows in the others.
- **The front window:** the menus act on the window in front. A command goes
  to it, and the View menu's check marks and the items that need a Connected
  Folder follow it. Opening another window keeps menus with the current window
  until the new one receives focus. A dialog, a native menu, or a site's question opens over
  the window that asked.
- **What windows share:** Icons or List and the sort remembered for each
  folder are one set for every window, so a folder looks the same in all of
  them. The last choice of view and sort (for folders never set), Show
  Hidden Files, and the panel and sidebar widths are kept on this computer:
  each window keeps its own while it is open, and a new window starts with
  the last one changed. The Connected Folder a window shows, its folder tabs,
  and how it left its Browser pane are kept for that window alone, so two
  windows never restore or overwrite each other's tabs.
- **Folders handed to AmpleFile** (Finder's Open With, or a drop on the Dock
  icon) open in the front window, as they did with one window, so an app that asks
  again and again to show a folder never piles windows up. When one request
  names several folders (several opened from Finder at once), the first opens
  in the front window and each further one in a new window, as Finder does,
  up to eight; files in one folder share that folder's window. A window
  that comes back while such a folder is still being found waits for it,
  never showing another Connected Folder first; a folder that takes longer
  than 30 seconds to find does not open, and AmpleFile says so.
- **Browser pages** belong to the window that opened them; a page a Worker
  opens appears in the window whose tab in front shows that Worker's Connected
  Folder, else the front window ([Pages and windows](built-in-browser.md#pages-and-windows)).
- **Closing and quitting:** closing one of several windows closes only it.
  Closing the last window keeps AmpleFile and every accepted Chat turn,
  Automation, and file operation running; reopening AmpleFile (the Dock, the
  menu bar, launching it again) brings the window back. With no file window
  open, **File → New Window** also restores the last one, including its tabs,
  search, Chat and panel visibility. A hidden Chat stays hidden until the
  panel is shown. If a control in the panel has focus when the panel closes,
  the file list takes focus. Quit and Restart to Update count the work of
  every window.
- **Coming back:** the windows open when AmpleFile quit come back at the next
  launch, each where it was. A window closed while others stayed open is
  forgotten; the last window closed keeps its place for the next one.

### First run

The product tour opens once per profile over the file manager, including on
the first launch after an update from a build without the tour. A folder
handed to the app opens beneath it. **Skip**, Escape, or **Done** records
completion on this computer. **Settings → About → Take the Tour** replays it.

The tour starts with **AmpleFile**, which says what the app is, then **Connect
Any Folder**, which explains that connecting a folder gives it a Worker and
leaves its files where they are. With a Connected Folder already present, it
highlights **Connected Folders** in the sidebar. With none, **Try a Folder**
opens Documents. **Make the Folder** creates an ordinary folder named AmpleFile
there, or selects the existing folder. Double-click the folder to open it,
then click **Connect This Folder** in Info to register it in place as a linked
Connected Folder. The tour points to its sidebar row. Its Chats travel with it
in `.amplefile/conversations/`; model choices and History stay on this Mac.

**Choose Another Folder…** offers other Standard Folders and **Choose a
Folder…**. Open one and connect it through Info. **New Folder…** opens the
usual form for creating a managed Connected Folder. The same choices are
available if Documents can’t be opened or the folder can’t be made.

**AI Agent Apps** shows a searchable **Worker Model** chooser, the model every
Worker uses unless its Connected Folder has its own, above one bordered list
with a line per app, the ready apps first. Each line is the app's name and its
account, then at the right its status or a green **Ready**, then its own
**Update**, **Install**, or **Sign In**. Hover over the account for the full
sentence, over the name for the installed version, and over **Update** for the
new one. Pi waits under **Other AI Agent Apps** until it is installed. With
no app ready the chooser is absent and **Check Again** rechecks. The whole
step fits a 1280 × 720 window without scrolling. Status refreshes while setup
is open. Choose **Set Up Later** to continue without signing in. At **Message the Worker**,
clicking a suggestion ends the tour and sends the request if an app is ready.
The last four stops show **Chats**, **History**, **Browser**, and **Settings**.

With no Connected Folder the window is still a whole file manager: the
sidebar's Recents, Trash, Standard Folders, and Drives, every other folder,
Search, Info, Thumbnails, and folder sizes work as anywhere else; the
Connected Folders heading keeps its **+**, and a card under Info offers
**Connect This Folder** and, until a Worker Model is chosen, **Set Up AI…**.
Disconnecting the last Connected Folder leaves the window open,
at the home folder.

Connect Your AI asks for no provider and no key: it lists the AI agent apps
on this Mac (Claude Code, Codex, Antigravity, GitHub Copilot, Pi). One that is ready is a
single button, such as **Use Claude Code**, which saves its first model as
the Worker Model. Workers and the AmpleFile Agent follow the Worker Model
until given a model of their own. One that is not
ready shows the same setup action as Settings. With none ready the first app's
step is already open. The list checks again when the window gets focus back. **Set Up AI** under the message box opens this dialog.
Sending with no ready AI agent app opens the same setup and keeps the draft.
The CLI returns the setup instruction before accepting a turn.
Computer Control's setup works with or without a Connected Folder.

### Set Up for Me

**Set Up for Me** is offered once for each Connected Folder identity, on the
card Info shows right after the folder is first connected, whichever way it
was connected: New Connected Folder, Connect Folder, Connect This Folder, or
first run. A folder that already carries its identity is not offered it
again: one moved and connected at its new path, or disconnected and
connected again, had its offer when the identity was made. It starts a new Chat in the panel with one message, and the
Worker follows AmpleFile's `set-up-connected-folder` guide, a file its standing
instructions name and whichever harness runs the Chat reads: it looks the folder
over, organizes it when that helps (moves and renames only, never deletes,
each through a restore-pointed `amplefile files` verb that refuses to
overwrite; a deliberate structure stays; projects, app-managed folders, and
hidden files are left as they are), writes the Connected Folder's Worker
instructions, and sets an icon and a color. The Chat's own reply says what
changed and how to undo it. A request in
any Chat uses the guide too: "set up this folder" for the whole pass, or asking
only for a look, which sets the banner, icon, and color and never touches a
file.

## Chats

Every Chat belongs to one Connected Folder. A working Chat stays alive when
another Chat or folder is shown, when AmpleFile is minimized, and when the
last window closes and is recreated from the Dock. Every accepted Worker turn
has one stable request id through the transcript, kernel task, and bounded
machine-local turn journal. Retrying an uncertain delivery returns that
original acceptance rather than running the Worker twice. The live event
stream carries resumable cursors and an authoritative running and text
snapshot, so sleep, renderer reload, and short local-service disconnects
reconcile without losing or duplicating the visible response. When a settled
turn's transcript read fails, the Chat keeps its reply and steps while
retrying transient failures and shows the Worker as idle; only a successful
read for the same conversation and turn replaces the preview.

The message box in Info keeps its draft and staged file references with the
tab, Connected Folder identity and folder path where they were entered. The
native window saves these privately on this computer. Closing and reopening
the last window or quitting and reopening AmpleFile restores them, including
independent drafts in two tabs showing the same folder. Sending clears the
folder draft once its Chat takes the message. Restoring a draft never sends
it. Closing a single tab among several discards that tab's folder drafts.
A failed AI status check or closing **Connect Your AI** leaves the draft in Info.

A Chat is **Active** or **Archived**. An archived Chat opens for reading
with **Restore** in place of the composer. Restore it before sending another
message. The sidebar Chats filter switches
between **All Chats** and Chats for the current Connected Folder. Archived
Chats are hidden by default and available with **Show Archived**. Each file
window remembers its filter.

Archive and Restore append lifecycle events to the Chat's portable
`.amplefile/conversations/` log and preserve its transcript.
Older transcripts may carry `snoozedUntil`, which is ignored.
Lifecycle changes are unavailable while the Chat's turn or compaction is active. A
deleted Chat's transcript moves to Recently Deleted and can be restored from
there; the delete refuses while the Chat has a running turn or unfinished
request work. A copy of a Chat starts a new Chat in the same Connected Folder
with that Chat's history as of its last finished reply. When a copied or moved Chat has no local Engine session, its next turn includes the settled portable transcript. Archive, resume, rename, copy, and delete are act verbs
([the act ledger](act-ledger.md#chats)).

When a Worker reply mentions a file, the Chat checks its path in the Connected Folder.
Reopening the Chat checks again so a file moved within the folder can open from its new location when the name still matches.

A new Chat begins as **New Chat**. The engine titles it from the person's first message with the Chat's own harness and model,
and AmpleFile saves the title when it arrives. A queued turn can start while the title is pending. If no title
arrives, the Chat stays **New Chat** rather than presenting its first
message as a generated title; naming never fails an otherwise successful
turn. A saved title stays
authoritative, and a person-authored rename always wins, including an
intentional rename to **New Chat**. Title and lifecycle summaries may be
cached in machine-local application state; those caches are disposable and
versioned apart from the portable append-only transcript.

The composer's model chip shows the model and reasoning level. **Model for
Next Message** lists the Connected Folder's saved model first among matching models and adds search
when more than eight models are available. The menu refreshes after AI
settings change. A selection
saves the Connected Folder's choice, and a Chat reads it before every
message. When a Chat's saved model is gone, the model chip shows the available
default that will run its next message. A Worker that follows the default shows its model under
**Default**; one with a model of its own is offered **Use Default**, which
gives it up. AI agent apps that are not ready are listed quietly below the
models with their status, and choosing one opens **Settings → AI Providers**.
These links and **Use Default** stay available when no app offers models.
Its **Model Settings** link opens **Settings → AI Models** at that Connected
Folder's row. The Reasoning row lists only the levels the
model supports. Before the first send it saves a preference for that
Connected Folder and model, including when the folder follows the default. Once
the Chat exists it reads **Reasoning for This Chat**, and a level set there
holds for that Chat and model until the app restarts.

The **Context** button shows a circle that updates from what the harness reports after each step.
Its tooltip and accessible name give the reported usage. Choosing another model clears the meter until that model reports its usage. It opens a
**Context** popover with the share used, tokens of the window, tokens
processed in the Chat, and **Compact Chat**, which takes the same route as
`/compact`. It is available when the harness advertises compaction and waits for the
harness to confirm it. While a manual compaction runs, the meter says **Compacting…** and the next message waits in the composer. Pi accepts optional instructions when its command offers them. After a compaction, asked for by hand or made by
the harness, a quiet saved notice says that earlier
messages were summarized and the Chat history is still available. Cancelled
or failed compactions never claim success. An unknown count is never shown
as zero.

The Worker's steps show in the order they happened while a turn runs, with
the active one shimmering and live reasoning in a short panel; once the reply
starts, they fold into one plain line such as "Read a file, edited a file,
ran commands" that opens on click, and a "Thought" row opens its reasoning.
The folded line names completed effects and reports failed or stopped steps.
A single step appears once. A command label shows the command inside a
recognized shell launcher, or “a shell script” when its quoting is ambiguous.
Expand the step to read the command as recorded. With no final answer, progress
text stays visible with the steps. A stopped reply ends with **Response Stopped**.
Reasoning a model keeps hidden still shows as "Thought for 3s". Successful
and interrupted Worker messages save their bounded tool trail with terminal
states. A step still running at settlement is saved as interrupted. A saved
reply keeps every text segment the turn produced, joined as paragraphs in the
order it streamed. A finished reply ends with the files its write and edit
tools changed, each labelled **Saved** or **Edited** with its folder and
opening on click; files that no longer exist are left out, and past five,
**Show all** reveals the rest. A Markdown hard line break in a reply is one
line break.

A harness retries provider failures by its own rules; setup failures, stops,
and terminal failures append typed, user-safe results. Startup never reruns a Worker turn
that reached the runtime. The portable transcript is the content authority,
and the local journal supplies acceptance dedup and reconciliation.

**Attachments.** Attaching a file stages a reference to its Connected
Folder–relative path for the next message, shown as a quiet file icon,
filename, and remove control. Selecting a file in the list is not context:
the Worker is told only about what the message box carries. Once a message is
accepted, its files appear as the same chips above the sent message, opening
the file on click; a send that fails keeps them in the composer. The
composer's **+** attaches files from the Connected Folder (a searchable list
of its files, nested Connected Folders excluded) or **From This Computer**,
which copies the chosen files into the dated `Dropped/` folder and attaches
them, the same explicit act as dropping them. A pasted screenshot lands in
`Dropped/` the same way. Documents and other non-image files are not
extracted into the prompt: the Worker is told which paths the person
attached and inspects the originals with its file or document tools.
Attached PNG, JPEG, GIF, or WebP files are handed to the engine and reach
the model as image content. Missing files and invalid paths are
errors, never a successful chip.

**Steering and queued messages.** **Steer** (Return) during a turn delivers a plain-text message
to the turn shown in the Chat. The agent reads it after its current step,
and the transcript records it as sent mid-turn. If that turn ends before the
message reaches it, the message stays in the composer. **Queue** (⌘Return) queues one
follow-up message behind the running turn as a visible, editable draft
that sends when the turn settles. **Edit** or Up Arrow in the empty message box brings it back to the composer. The app
holds the queued draft (`PUT`/`DELETE …/conversations/:id/queue`, a
`queued_message` Chat event): every window on the Chat shows it, it outlives
the window that queued it, and the app sends it as an ordinary turn when the
running turn ends, with the files staged when it was queued and the Workers
it addresses with @. Stop in the current Chat returns the queued words to its composer. A message held by a Stop elsewhere appears as **Held After Stop** until the person edits it. The app numbers every queue change. A window sends the revision it
saw as `expectedRevision` when it replaces or cancels a draft. If another
window or the running turn changed the draft first, the host returns HTTP 409
with the current draft and revision. Windows also use the revision to discard
older events. Quitting AmpleFile drops it. The
AmpleFile Agent's running turn takes steering the same way in the popover;
a draft with attachments or addressed Workers stays in its composer for the next message. In a Worker Chat, **Queue** or Return queues such a draft. Shift-Return inserts a line break in either Chat.

**Addressing Workers.** Typing `@` in a Chat or in the AmpleFile Agent's
popover offers Connected Folder Workers (nested Connected Folders first) and
addresses each one named. In the Worker and command lists, the arrow keys
keep the chosen option in view. Enter or Tab inserts it. Shift–Enter adds
a line to the draft and Shift–Tab moves focus. See
[the collaboration contract](collaboration-contract.md) for what each Worker
hears.

**Settled deletion.** File deletion and Connected Folder removal refuse until
the affected Connected Folder's requests and delegated work have settled or
been stopped and drained. Running turns, compaction, and Automation file work
hold the same reservation across deletion, and a waiting question counts as
unfinished work. This applies in the window and on the CLI, including a
Worker deleting from its own running turn; a busy refusal must not be
bypassed with raw filesystem tools.

**Long tasks.** A Worker keeps a checklist for its request, which the host
hands back at the start of every later turn of that request; a done item
remains an agent claim. Workers keep temporary
working files in an ordinary `.worker/<task-id>/` folder, created only when
needed, and deliver requested files outside it; it follows normal file,
Search, History, and attachment rules and is not hidden metadata or an
automatic cleanup area. Workers can also use structured collaboration calls,
ask asynchronous questions while independent work continues, send input to
terminal jobs, and create managed Git working copies
([Worker tools](worker-tools.md)).

A Worker or the AmpleFile Agent can ask a question in its Chat using its
harness’s question tool. The Chat shows **Question**. Choose the requested
options or type an answer where offered, then select **Send Answer**. The
same turn continues. Stop ends it. If AmpleFile or the Engine restarts while
the question is open, the Chat says the question was not answered.

### Child Chats

When a Worker uses subagents, each has a row in the parent’s work trail.
Click to read its assignment, progress and result, or answer its question.
**Back to Parent Chat** returns one level. The disclosure beside a Chat in
the sidebar and Chat title menu shows the children beneath it. It starts
folded. A child’s Question or Working status stays visible on its parent.
The AmpleFile Agent offers the same child views in the menu-bar popover.
A delegated child uses the selected harness and model in the parent’s folder.
Its file changes belong to that Worker turn’s History and receipt.

## A Connected Folder is a view of a folder, not a new file format

There are two honest ways to make a Connected Folder:

1. **New Connected Folder:** AmpleFile creates a normal folder under its
   managed local content location.
2. **Connect Folder:** AmpleFile registers an existing folder in place.

Both lead to the same experience. Connecting must not move, duplicate, or
rename user files. AmpleFile adds one narrow, hidden metadata layer:
`.amplefile/connected-folder.json` keeps the Connected Folder's identity when
its folder moves, and `.amplefile/conversations/` keeps its Chats with it.
The file list, History, and search hide this directory. Folders used with an
earlier app may also contain a `.work-fold/` folder, which AmpleFile hides
the same way and never reads. Provider credentials, the Connected Folder
registry, History objects, harness sessions, ignore rules, and other
machine-specific state stay in application storage. A harness's project
configuration, such as `.pi/` or `.claude/`, is the person's own and stays
separate; what a harness loads from the folder it works in is the harness's
own behavior. Creating or connecting the Connected Folder is what lets Chats
run there, and a disconnected folder gets no more.

A new AmpleFile profile starts empty. Each AI agent app keeps its own sign-in,
image-provider API keys stay in AmpleFile's own credential store, and the
engine keeps its sessions in its own folder under the app's state root.

Deleting a managed Connected Folder moves its folder into Recently Deleted
and unregisters it; disconnecting a linked Connected Folder only
unregisters it.

A Connected Folder also has a personal look: a name, accent colors, and a
Fluent icon. These help tell Connected Folders apart inside AmpleFile and are
application state on this computer, not part of `connected-folder.json`.

A person can always reveal a Connected Folder in Finder, open its files with
other apps, back it up normally, or synchronize it with a desktop sync tool.
A Google Drive for desktop folder works because it is a local folder; that is
not the same as direct Google Drive API integration.

## Settings

Settings has **Appearance**, **AI Providers**, **AI Models**, **Computer
Control**, **Search**, **Automations**, **Command Line**, **Recently
Deleted**, **Shortcut Keys**, and **About**. It opens from the **Settings**
row at the sidebar's foot and with ⌘,. Automations
carries **Limits**, collapsed by default under a disclosure that opens to
named groups of label and value rows; **Closing the window** lives in
Appearance → Interface. **About** shows the app's icon, name, and version
centered, then one card with **Version**, **License**, and **Updates** (its
status, and its action when there is one), then **Take the Tour** and the
folded **Icon Credits**. Every disclosure in Settings and the tour is a row
with a chevron that points right while closed and turns down as it opens. **Command
Line** adds the `amplefile` command to Terminal and writes the Skill for
Claude Code or Codex, so other AI agents can use AmpleFile
([details](amplefile-agent-and-cli.md#other-ai-agents-settings--command-line)).

On Linux, **File Manager** lets a released installation answer Show in Folder
requests and become the default app for folders. It keeps the previous
handler so turning either setting off can restore it. **Show Files from Other
Apps** identifies a service pointing at another AmpleFile copy and offers to
switch it to this installation.

**Search** holds the computer-wide **Smart Search** switch, on by default. Each Connected Folder starts off until the person chooses **Smart Search** in Info. Settings lists folders with an index and shows the phase of each folder’s work. During a pass it shows how many files have been read and, while preparing results by meaning, an estimate once enough work has finished to calculate one. **Pause All** appears while work is running or scheduled, and **Resume All** appears for indexes the person paused. Turning the switch off removes this computer’s search indexes. Ordinary name and file-text search stays available.

**AI Providers** is what can run a Chat and what can make a picture.
**AI Agent Apps** lists Claude Code, Codex, Antigravity, GitHub Copilot, and Pi, one
row each with dividers between: the name over a line naming its account, then
at the right one status (a green **Ready**, or **Sign In Needed**, **Not
Installed**, or **Not Ready**), then its action in one column of equal-width
buttons. Hovering over the name shows the installed version.
**Install** downloads Codex or Antigravity through the Engine. An installed
app can go straight to **Sign In**. The row shows download progress and
offers **Cancel**. Codex and Antigravity sign in through the system browser. Codex receives the ChatGPT
callback on this Mac. When Google gives a code, enter it in the Antigravity row.
GitHub Copilot’s **Install** uses the ACP Registry and the Engine’s npm.
Its row shows **Installing…** and **Cancel** while npm runs. **Sign In** opens
the installed Copilot CLI in Terminal.
Claude Code’s **Install** opens Anthropic’s native installer in Terminal.
**Sign In** opens Claude Code there. The browser preview offers **Copy** for
Terminal actions. Under **Other AI Agent Apps**, Pi’s **Install** uses the
Engine’s npm. Once installed, Pi joins the main list and **Sign In** opens
Pi in Terminal. Settings and the tour offer **Update** for an installed app
when its installer offers a compatible release; hovering over it shows the
version. The button shows progress.
Managed Codex and Antigravity downloads also offer **Cancel** and keep the
running version available. The Engine waits for running work before an in-place update. Rows refresh
automatically and on return to the window.
**Image Providers** comes
next and serves only image generation: one row each for Google and OpenAI in
the same layout, saying **API Key Saved** (in green) or **Not Connected**,
with **Add Key** or **Change Key**. **Change Key** opens the key field with
**Remove Key**, **Cancel**, and **Save Key**. A key is optional while Codex is Ready, because Codex
makes pictures for a Chat on any AI agent app under its own sign-in
([Image generation](image-generation.md#pictures-through-codex)). A key is pasted once, kept encrypted on this computer,
and never shown again ([Image generation](image-generation.md#models-and-providers)).
Image keys and the Image Model remain available while the AmpleFile Engine
is unavailable.

**AI Models** shows what runs on which model. The **Worker Model** comes
first: every Connected Folder's Worker uses it unless that folder has a model
of its own. The **AmpleFile Agent** follows it too until given its own. Under
a **Connected Folders** heading, each Connected Folder has a row with its
symbol and color as the sidebar shows them. Each row says whether it follows
the Worker Model or uses its own model; choosing a model gives that row its
own, and **Use Default** gives it up. Giving one row its own model leaves
every other row where it was; the Worker Model changes only in its own row,
the tour, or Connect Your AI. Each model is
a dropdown: closed, it shows the chosen model; open, it starts with a search
box and lists the models of every AI agent app that is ready under the app's
name, and choosing one closes it and saves immediately. A row whose app has
since signed out keeps naming its model under that app's status. With no app
ready, or when nothing can make a picture, the page offers **Open AI Providers**.
The **Image Model** row closes the page. It holds one machine-wide choice
for every Worker and the AmpleFile Agent: **Automatic** first, then **Codex ·
ChatGPT sign-in** while Codex is Ready, then the models of each image provider
with a key. A sentence under it says what Automatic uses now: an API-key
model when a key is saved, otherwise Codex
([Image generation](image-generation.md)). Changes in app readiness and model choices
refresh the open model settings and Chat controls in other windows. Connecting,
renaming, or removing a Connected Folder refreshes the table.

**Customize Connected Folder** shows the same model for that Connected Folder
and its Worker instructions in its **Worker** section. Its model picker saves
through the same route as AI Models. If the model becomes unavailable, the
section names it and offers any available replacements in the same picker.
Worker instructions are edited only here, including while the Engine is
unavailable. Leaving Instructions or pressing ⌘Return saves the edit. Return adds a line. A background refresh preserves a draft or newer save.

Credentials are shared machine-wide, while model choices and Worker
instructions are machine-local preferences keyed by portable Connected Folder
identity; the AmpleFile Agent has its own model choice but no editable Worker
instructions. A model change reaches a Chat's next message. A Worker-instruction change reloads
that Connected Folder's idle clients and applies to subsequent turns,
including existing Chats. Worker instructions are also where a Worker
remembers: when the person states a lasting preference about working in that
folder, the Worker or the AmpleFile Agent adds it as one line with
`connected-folders worker instructions --append`, which keeps what is already
there and skips an exact repeat, and says what it saved.

**Image Providers** never changes what runs a Chat. AmpleFile keeps the keys
itself, in encrypted machine-local storage; only whether each provider has a
key reaches Settings. Removing a key updates the encrypted settings and their recovery copy.

[Application appearance](application-appearance.md) covers editable presets,
palettes and accent, interface and conversation typography, reading width and
spacing, list density, quiet messages, which Worker steps stay visible while
a turn runs, and accessibility. The window and the popover share
device-local preferences. Typed appearance files are inert data. Undo and
reset change only these preferences, never a Connected Folder's colors or
icon.

## Context is explicit

Connecting a folder is what lets Chats run in it. Agent context stays separate:

| Action | What changes | What does not happen implicitly |
|---|---|---|
| Connect a folder | The folder appears in AmpleFile, and a harness that runs a Chat there may load the folder's own project configuration. | Files are not uploaded or converted, and local code is not certified as safe. |
| Attach a file to a Chat | That file is made available to the conversation. | Other Connected Folder files are not included automatically. |
| Delete a file or folder | AmpleFile records a safety restore point; anything the restore point cannot cover moves into Recently Deleted with a manifest naming its Connected Folder, path, size, deleted-at, restore-by, and receipt. | Nothing is permanent at the moment it happens; `.amplefile/` and `.pi/` are never valid endpoints. |
| Restore from Recently Deleted | AmpleFile puts the entry back at its recorded path, or registers a deleted managed Connected Folder again, and receipts the restore. | Only the retention clock empties Recently Deleted; no agent or CLI verb does. |
| Enable an Automation | AmpleFile records an exact-digest grant over one reviewed declaration in a single receipted call. | Proposing, registering, and running once never enable standing behavior; an edited declaration returns to proposed. |
| Run an Automation | App code runs the reviewed steps in order with per-hop receipts inside the shared scheduler bounds. A declared `agent` step may message the AmpleFile Agent, and a closed set of host-resolved placeholders may fill a step's message. | No model composes the steps, an Automation never moves or deletes source files, and no Connected Folder's folder learns another Connected Folder exists. |

"Available", "in this Connected Folder", "in this Chat", and "allowed to
execute" must never collapse into one invisible state.

## Agent model

AmpleFile hosts agent harnesses instead of recreating an agent framework. A
Chat runs on Claude Code, Codex, Antigravity, GitHub Copilot, or Pi through the AmpleFile
Engine, and the harness owns its model behavior and its own file and shell
tools. AmpleFile supplies the desktop experience: setup, secure credential
storage, folder selection, the Connected Folder registry, and
the tools it adds to every Chat whichever harness runs it. There is no surface
for installing or managing Skills, Extensions, or packages.

The [tool feedback contract](tool-feedback.md) applies across general
computer work: tools return observations, and the agent uses its ordinary
loop to verify or correct its result.

**Computer Control.** A Worker or the AmpleFile Agent can see the screen and
use the mouse and keyboard once the person allows it. Setup is in
**Settings → Computer Control** with one **Allow Computer
Control** button, a checklist for Accessibility and Screen Recording that
names **AmpleFile Computer**, and **Check**. Its status is one word (Ready,
Setup Needed, Unavailable, Not Checked, or Last Check Passed), drawn from what
the helper actually reported. Opening Settings never launches the helper.
Check observes; helper repair is a separate explicit setup operation that
refuses while accepted work runs
([Computer Control](extension-foundation.md#computer-control)).

**Worker guides.** For a job the window offers, such as Set Up for Me and
Organize, AmpleFile writes a guide: a Markdown file under the app's state
root that the Worker's standing instructions name. The Worker reads it with
its own tools before starting that work
([Worker guides](extension-foundation.md#worker-guides)).

**Built-in browser.** Every Worker and the AmpleFile Agent can use AmpleFile's
own browser through the `browser_*` tools, with one persistent machine-local
profile apart from any other browser on the Mac and from every Connected
Folder. It is how an agent uses the web interactively. The person sees
and uses the same pages in the file manager window's Browser pane, where they
sign in to a site and answer a site's question. The tools come with the app. See
[Built-in browser](built-in-browser.md).

## Shared semantic layer

`AmpleFileKernel` is the shared in-process read authority above the
individual screens, so the renderer, command line, and scripts
understand the same product. It resolves actor context to the most specific
Connected Folder, exposes versioned snapshots of registered Connected
Folders and running agent work.

The installed `amplefile` command is an adapter over that layer. Its read
lane reports context, Connected Folders, and active agent turns and
compactions in human or stable JSON form, and carries no file contents, Chat text, or results; its one person-written text is each Connected Folder's Role purpose. A separately
versioned act lane, authenticated per app launch and recorded with durable
receipts, gives a shell-capable agent the product's verbs while the app is
running: Connected Folder lifecycle and appearance, per–Connected Folder
model defaults and instructions, Chats and their lifecycle, History restore
points and restores, restore-pointed file operations, content search,
Recently Deleted, background jobs, the collaboration verbs and request reads,
and the AmpleFile Agent itself. Act commands reuse the same trust, conflict,
History, and task rules as the window. Acts that widen a
standing power or destroy run immediately through the same prepare, pin,
journal-first, fenced execution path and return a receipt; destruction is
reversible through History or Recently Deleted. Provider credentials, window
state, and other application settings stay outside it. See
[the act ledger](act-ledger.md) and
[the AmpleFile Agent and CLI](amplefile-agent-and-cli.md).

The **AmpleFile Agent** is one conversation scope above all Connected
Folders and the door through which material enters them. Its transcript is
machine-local, and AmpleFile sends its instructions with its Chat. It is a full-trust agent with ordinary local
tools, taught to prefer receipted `amplefile` commands for work that touches
Connected Folders. It is reached through `amplefile agent …` and the
menu-bar popover. The popover and the file manager's Chat panel share
the same styling, and Settings → Appearance applies to both. The person's
messages are soft accent-tinted bubbles on the right and agent replies are
unboxed on the left. Progress appears alongside tool steps, and the final
reply folds the steps above it. The header shows the current Chat title
over a hairline, with icon buttons for **Chats** and **New Chat**. **Chats**
replaces the title with a back button and lists saved Chats by day in
grouped cards, with the file manager's pulsing dot for a working Chat and
its green dot for one that needs an answer. **New Chat** makes a clean
slate, creates a saved transcript on first send, and never deletes a prior
transcript. The message box is the file manager's: a rounded field with
Send inside, and the model and reasoning level in a small row beneath it.
Dragging files, folders, or links over it stages inert reference chips; the
person adds an instruction, and sending stays the explicit act. The model
button opens **Model for Next Message** with the AmpleFile Agent's models
and reasoning levels. **Model Settings** opens its row in **Settings → AI Models**. While a
turn runs, the send action becomes **Stop** and the draft stays usable. A request whose delegated
Connected Folder turn is still running shows **handed off**, never done; a
failed child fails the request, Stop names every recorded child it aborts,
and every attachment receives a final disposition. The popover can rename
and delete idle AmpleFile Agent Chats; a deleted one goes to Recently
Deleted.

The Agent has a `recall` tool: by default it searches every Connected
Folder's index, grouped by folder with each Role purpose, to find which
Worker knows about something, and it can narrow to one folder or search its
own earlier Chats. Excerpts from Connected Folders enter its machine-local
transcript and reach its model provider. Its own Chats are indexed in
machine-local state beside the transcripts (Chats only, never a Connected
Folder's files, never written into a Connected Folder); a deleted Chat leaves
that index, one in Recently Deleted is not searched, and a restored one is
searched again ([recall for the AmpleFile Agent](index-and-recall.md#recall-for-the-amplefile-agent)).

A person's ask is a **request**: one durable, machine-local record that owns
the outcome across however many turns and Connected Folders it takes
([the collaboration contract](collaboration-contract.md)). The AmpleFile
agent hands a piece of it to a Connected Folder's Worker, the Worker hands
one result shape back (a plain-language summary, optional structured
details, the files it chose, and whether it finished, finished partly, or
failed), and either side can ask a collaboration question. Its asking turn
ends, the request says
it is waiting, and one accepted answer starts exactly one continuation turn
carrying it. A parent turn never sits on a waiting child; it finishes and
says what is outstanding, and when the work it handed out settles, AmpleFile
starts at most one follow-up turn carrying the collected reports, within that
request's bounds and switchable off in Settings → Automations → Limits. A
Connected Folder that needs another asks for a handoff, and AmpleFile starts
that Chat with the message and copies of the named files through the
ordinary restore-pointed path; no model turn is needed to move a result.
What crosses into a Connected Folder Chat is only its assignment, payloads
someone deliberately released to it, and answers to its own questions. The
same verbs serve the AmpleFile Agent, a Worker, and any shell-capable agent
on the CLI, with the same receipts and the same named limits.

## Desktop shell

- macOS uses its native hidden-inset title bar and application, File, Edit,
  View, Window, and Help menus. Each window's size and position, and the
  theme, are kept, and each window's renderer recovers from a crash on its
  own ([Windows](#windows)). File → **Refresh** (⌘R) reads the folder shown
  again in any place (a Connected Folder, a Standard Folder, the disk, or
  any other folder) with the sidebar's Connected Folders and Standard
  Folders; **New Chat** waits for a Connected Folder.
- Closing one of several windows closes only it. Closing the last window
  keeps AmpleFile running; the Dock icon brings the windows back. **Quit**
  exits cleanly. Closing a window never stops an accepted turn.
- The menu-bar item opens the AmpleFile Agent popover on click; a right
  click opens a menu with **AmpleFile Agent**, **Open AmpleFile**, **Check
  for Updates...**, and **Quit AmpleFile**. View → **Toggle AmpleFile
  Agent** (⌘J) shows or hides the same popover from any window, with or
  without a Connected Folder. Files or links dropped on the
  icon become reference chips. The popover works with every window
  closed, holds drops without sending, and its Stop names the AmpleFile
  agent turn and every delegated Connected Folder turn it aborts.
- Explicit Copy actions in the window and the popover write text (and
  formatted Chat HTML when available) through a write-only native clipboard
  bridge that only trusted top-level frames can call. Copy reports success
  only after the write succeeds.
- File opening, reveal, and drag-out use safe Connected Folder–relative paths
  and never escape the Connected Folder root.
- A request from the `amplefile` command coexists with the running app and
  never opens or steals focus from the window. Adding the command to
  Terminal is reversible and never edits shell profile files.
- **Needs you** lists questions waiting for the person's answer. Questions
  appear inside their owning Chats.

## Product rails

When a design is ambiguous, prefer the option that best keeps these
properties:

1. **Local first:** core work needs no account or cloud service.
2. **Ordinary files:** user content stays portable and directly accessible.
3. **Clear language:** show the Connected Folder mental model before
   filesystem or package-manager jargon.
4. **Explicit context:** people can tell what the agent can see in the
   current Chat.
5. **Layered authorization:** connecting a folder is what lets Chats run in
   it; an AI agent app's sign-in, provider secrets, Computer Control's macOS
   permissions, and Chat context stay explicit and separate.
6. **Harness compatibility:** use each harness's standard behavior and
   formats instead of parallel AmpleFile-only systems.
7. **Tool transparency:** show Computer Control's status from what its
   helper actually reported, never from a setting alone.
8. **Provider neutrality:** cloud and model integrations use replaceable
   adapters rather than shape the core model.
9. **Receipts, not gates:** every verb executes on first call, journaled
   before and receipted after; verbs that widen a power
   or destroy keep their identity pins, effect-time rechecks, and
   at-most-once execution as attribution and recovery. No surface offers an
   authority mode, a standing rule, or an approval card
   ([the act ledger](act-ledger.md#receipts-not-gates)).
10. **Reversible destruction, setup-only secrets:** History covers ordinary
    deletion; what it cannot cover goes to Recently Deleted with a retention
    window. Emptying the computer's Trash, or deleting from it, is the
    person's own act in the window, after a dialog that says it is final;
    so is a **Replace** in a plain folder, whose old item goes to that Trash
    (or, when no Trash can take it, is removed and the window says so). Provider credentials are Settings acts with no agent or CLI verb,
    and no task waits on them. Per–Connected Folder model defaults and
    Worker instructions are configuration with narrow receipted verbs.
11. **Agency on a cadence lives in Connected Folders:** above Connected
    Folders, only declared deterministic Automations run unattended;
    enabling one is a single receipted call that pins the declaration
    digest; an Automation may message the AmpleFile Agent only through its
    declared `agent` step; work across Connected Folders never runs inside a
    Connected Folder Chat, because Connected Folder transcripts travel. The
    one bounded exception is a person-started request's follow-up turn: when
    the work it handed out settles, the host may continue that request once
    per settle batch, within the request's own limits.

## Nested Connected Folders

A Connected Folder may be registered inside another, and the deepest
containing Connected Folder is its parent. The sidebar shows the nesting.
Parent writes, creates, uploads, and copies stop at a nested Connected
Folder's root, and a folder that holds a nested Connected Folder is not
offered Rename or Delete from the parent. Deleting a managed parent requires
disconnecting its nested Connected Folders first, even when their Workers are
idle, and a pending managed deletion refuses new nested registrations before
any folder moves. History, search, and Automations treat nested Connected
Folders as separately owned.

A parent's Worker is told each nested Connected Folder's id, name, path, and
Role (when it has one), and routes work by that Role with a handoff. Tree
recall also gives the parent Worker matching nested file paths, locations
and excerpts of up to 240 characters. These enter the parent’s portable Chat
and reach its model provider. Nested Workers’ Chats stay outside that search. The AmpleFile Agent's registry snapshot and
`connected-folders list` carry each Connected Folder's Role purpose the same
way.

### Roles

A **Role** is the file `.amplefile/role.json`, beside but separate from the
identity manifest: `{ "version": 1, "purpose", "askFor", "produces",
"accepts", "updatedAt" }`. The purpose is one line of at most 280 characters;
each of the three lists holds at most 8 entries of at most 140 characters,
one line each. Every field but `version` is optional, and an empty Role is the
same as none. If a Role file is malformed, unreadable, oversized, or from a
newer version, Customize explains why it cannot be edited. Reads leave the file
in place, and both Save and Clear refuse to change it. A write is atomic. The file is portable data, hidden from the file list
and left out of History capture like the rest of `.amplefile/`.

The Role is shown and edited in **Customize Connected Folder**, under
**Role**: the purpose with **Edit** (or **Add Role**), then **Ask It For**,
**Produces**, and **Accepts**. Its ⓘ says what a Role is: what the folder is
for, read by other Workers and the AmpleFile Agent to decide what to send it,
and saved in the folder. The Worker section's **Instructions** ⓘ beside it
says what Worker instructions are: how this Worker works on every turn,
whoever asks, kept on this computer. Info does not show the Role. A purpose holds up to 280 characters
and each list holds up to eight entries of 140 characters. Save sends each edited field with its value when editing began.
Changes to other fields by a Worker or another window are preserved. If any
edited field has since changed, the writer refuses the whole save. The form
shows which field changed and keeps the draft. Cancel returns to the current
Role. Other refusals, including a busy folder, also leave the draft in place.
Customize refreshes the Role after Worker or CLI changes while the editor is closed.
If the read fails, the Role section shows the error and offers **Try Again**. The
`@` menu in the Chat composer and the AmpleFile Agent's popover shows each
Worker's Role purpose, truncated to one line, under its name; the
registry-only `GET /api/connected-folders/outline` the menu reads carries
`rolePurpose` for each folder that has one, and nothing else about the Role.

A Worker, the AmpleFile Agent, or any shell-capable agent reads and edits a
Role with `connected-folders role show|set|clear`, a receipted act whose
receipt keeps the previous Role; the local API reads and saves it for the
window (`GET`, `PUT`, and `DELETE /api/connected-folders/:id/role`). A Worker is told its own Role in its system prompt,
right after its Worker instructions and in the same manner, and keeps it true:
when the folder's job changes it updates the Role, while a person's lasting
preferences go to Worker instructions. A change takes effect for a Chat's next
turn. Setting up a Connected Folder with **Set Up for Me** also writes its
Role.

History refuses a restore that would overwrite or delete content its new
safety checkpoint cannot capture. Protected metadata and nested Connected
Folders stay outside parent recovery, and a directory once excluded from
History keeps its descendants protected even after ignore rules change.
Relinking a moved Connected Folder on the same computer relocates its
machine-local recovery state before committing the new registration. The
window shows what a restore will change; the window and the CLI hold the same
active-work reservation through restore. History is bounded local recovery,
not a complete or transactional backup.

## Roadmap and known gaps

### Shipped

- Create a Connected Folder or connect an existing folder without
  conversion; rename one, disconnect a linked folder without deleting its
  files, or delete a managed Connected Folder into Recently Deleted.
- Browse Connected Folder, Standard Folder, and any other folder's files in a
  Finder-style file manager, with or without a Connected Folder, run
  Connected Folder Chats in the panel, and view History.
- Open drives from the sidebar and eject them; see free space; browse the
  computer's Trash with Put Back, Delete Immediately, and Empty Trash.
- See picture and PDF thumbnails in icon view and in Info, and measure a
  folder's size in Info.
- See and use the built-in browser's pages in the window's Browser pane:
  watch a Worker's page, sign in to a site, and answer a site's question.
- Search a Connected Folder by name and by content inside ordinary files and
  Chat transcripts, honouring ignore rules, skipping binary content, and
  saying when a bound stopped the search; search a Standard Folder or any
  other folder by name and file text, page by page.
- Restore content-addressed History checkpoints made around file changes and
  agent turns. A full checkpoint keeps its cost proportional to the person's
  own work: it skips version-control internals, installed dependencies,
  Python virtual environments, self-declared caches (`CACHEDIR.TAG`),
  AmpleFile's hidden support directories, directories the person ignored, and
  directories a `.gitignore` excludes, while every individual file, including
  a gitignored `.env`, remains recovery material. A targeted checkpoint
  captures exactly the paths it is asked about.
- A Worker turn's captures, and the restore points taken before a file
  change, read and hash a file only when it may have changed. History keeps a
  machine-local capture cache beside its saved content (never in the folder)
  and reuses a file's hash while its device, inode, size, and modification
  and change times are exactly those of the capture that hashed it, that
  capture started more than a second after the file's last change, and the
  hashed content is still stored. A program can put back a file's size and
  modification time after rewriting it, but not its change time, and
  replacing a file gives it a new inode. The cache applies only to files on
  the Connected Folder's own local APFS volume and outside File Provider sync
  folders (`~/Library/CloudStorage`, iCloud Drive). A file on another mount
  inside the folder, on FAT, exFAT, HFS+, a network share, or a FUSE volume,
  in a sync folder, or anywhere the volume cannot be identified is hashed
  every time. A restore, an undo of a Worker's changes, and a restore preview
  never use the cache: they read every file they compare.
- Taking a restore point never reads an online-only file that a sync service
  has not downloaded, since reading it would download it. Such a file is
  found as the Smart Search index finds one (no blocks on disk, confirmed by
  the dataless flag) and recorded as skipped, `not_downloaded`. A restore
  reads, and so downloads, the online-only files it must overwrite or
  remove, as it always has, then goes ahead; a restore preview reads none
  and lists them as restored or removed. Deleting an online-only file moves
  it whole into Recently Deleted.
- A file that was online-only when a Worker turn began has no earlier version
  in History. Reading it downloads it, which keeps its size and modification
  time, so a file the turn only read is not listed. If the turn changed it —
  it has a new size, or a modification time at or after the turn began — or
  removed it, the turn's changes list it as changed or removed, and **Undo**
  leaves it as it is and says History has no earlier version to put back. A
  tool that rewrites such a file and puts back both its size and its
  modification time cannot be told apart from a download. A file the turn
  added at the size of an online-only file it removed is treated the same
  way, since it may be that file moved.
- Run Chats on an AI agent app already on the Mac (Claude Code, Codex,
  Antigravity, GitHub Copilot, or Pi) with its own sign-in and tools, and choose the model
  for everything, the AmpleFile Agent, or one Connected Folder.
- Make pictures in a Chat on any AI agent app through Codex's own picture
  tool under its sign-in, or with an OpenAI or Google API key.
- See the active model and context-window pressure during a conversation.
- Let a Worker or the AmpleFile Agent see the screen and use the mouse and
  keyboard, after allowing it in Settings → Computer Control.
- Customize each Connected Folder's name, colors, and icon; inert proposal
  import and export keep the same typed contract available to people, Codex,
  and Claude Code.
- Inspect context, registered Connected Folders, active agent and compaction
  tasks through `AmpleFileKernel` and the `amplefile`
  read lane, and operate the product from any shell-capable agent through
  the act lane while the app is running.
- Talk to the AmpleFile Agent through `amplefile agent …` and the menu-bar
  popover, with reference attachments, an explicit request and child action
  trail, and machine-local saved transcripts.
- Steer a running turn, queue one follow-up message, choose the reasoning
  level, and attach images and dropped files.
- Run an agent turn without a wall-clock cap.
- Give the agent's shell tools the person's real login-shell environment: a
  Dock, Finder, Spotlight, or `open` launch asks the login shell for its
  environment once the file manager window appears (profile-provided `PATH` entries such as
  Homebrew or nvm included) before any Chat runs, while a terminal
  launch keeps the environment it was given;
  `AMPLEFILE_DISABLE_LOGIN_SHELL_ENV=1` opts out.
- Declare deterministic Automations between Connected Folders (a schedule or
  an explicitly designated folder change driving fixed Chat, files, and agent
  steps on a separate eight-slot scheduler with per-hop receipts and
  host-resolved placeholders), and read the overview through
  `amplefile agent overview --json`.
- Drive one real turn through the local API with the `amplefile:drive`
  test driver.
- Build, Developer ID-sign, notarize, and publish the Apple-silicon Mac app,
  DMG, ZIP, blockmap, and update metadata.

### Next product layer

- Show full-width Chats inside the file manager window.
- Make Connected Folder location, storage ownership, and History coverage
  easier to inspect at a glance.
- Add Chat-scoped grants and headless execution to the act lane only if it
  ever outgrows the per-launch single-user token.
- Extend Automation triggers only through deliberate contracts for any new
  event source, handoff condition, or recovery behavior. Coordination across
  Connected Folders stays with the AmpleFile Agent; Connected Folder Chats
  stay local to their own work.
- Offer Computer Control setup in a Chat the first time a Worker
  needs it; deepen accessibility, renderer interaction tests, recovery,
  export, and diagnostics.

### Later adapters

- Add direct cloud-storage integrations behind a provider-neutral model with
  stable remote ids, offline behavior, explicit conflicts, and no surprise
  deletion.

Roadmap wording must distinguish shipped behavior from direction. Update this
section when a capability moves between layers.

## Decision test

Before adding a new top-level concept, ask:

1. Can it fit cleanly as Connected Folder content, a Chat, or a tool every
   harness can use?
2. Is its scope obvious: everywhere, one Connected Folder, or one Chat?
3. Can a person understand what it can read, change, or execute?
4. Does it keep normal folders and each harness's standard formats?
5. Would it still make sense for non-coding computer work?

If those answers are unclear, the feature needs a sharper mental model before
it needs another navigation item.
