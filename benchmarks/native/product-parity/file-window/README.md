# File-window parity

The release observation used the installed Linux 0.4.1 RPM with a disposable home and profile under Xvfb and a private D-Bus session. The preview window used the same 1280 × 800 size on Niri nested inside Xvfb. The journeys used real pointer and keyboard input, the GTK folder and file pickers, the preview's Engine and local folders.

| Check | Observed result |
| --- | --- |
| Standard Folders | Both windows used `Docs` from XDG user-dirs and omitted Desktop when it pointed to Home. Downloads preceded Pictures. In the preview, clicking Docs opened the relocated folder. The **+** added a folder chosen in the picker, and its row opened the folder after relaunch. Removing the row left its files intact. **Connect This Folder** registered the Standard Folder. [Release sidebar](released-sidebar.png) · [Restored sidebar](sidebar-restored.png) |
| Connected Folders and tabs | The **+** offered **New Connected Folder…** and **Connect Folder…**. Three registered levels appeared at increasing depths. A collapse survived relaunch, and opening the grandchild revealed both ancestors. Middle-click kept the current tab in front. Ctrl-click opened a front tab between it and the previously opened tab. [Nested folders](sidebar-nested.png) · [Adjacent tabs](sidebar-tabs.png) |
| Search | **All Connected Folders** returned the matching files from two independently registered roots after the same query returned neither in the current folder. The desktop regression also covers a subfolder query where **All Connected Folders** reaches a match above it. [Both results](search-scopes.png) |
| File and folder menus | Right-click selected the clicked row. **Copy Paths** placed the absolute paths of three selected files on three lines of the desktop clipboard. **Paste Here** copied the clipboard file into the clicked folder. **New Folder Here…** created a nested folder. **Connect This Folder** registered the clicked subfolder. **Show Original** opened the target's folder and selected the linked file. Double-clicking a folder link opened its target in the window. A Word document offered **Open in Word**.  [New Folder Here](new-folder-here.png) · [Selection menu](selection-menu.png) · [Link menu](link-menu.png) · [Folder link opened](link-opened.png) · [Office menu](office-menu.png) |
| Deletion wording | The Connected Folder file context menu read **Delete File**. An ordinary file's menu read **Move to Trash**. |
| Eject | The automated host fixture refused a busy Connected Folder on a second partition reached through a linked ancestor before invoking any tool. Platform tests cover unlisted mounts, Linux fallback order and a busy device response. No removable disk was ejected during qualification. |

To replay the sidebar observations, set `XDG_DOCUMENTS_DIR="$HOME/Docs"` and `XDG_DESKTOP_DIR="$HOME"` in the private `user-dirs.dirs`. Create Desktop, Docs, Downloads and Pictures. Open Docs, add a separate ordinary folder from **+**, relaunch, open the added row and remove it. Then register two separate folders with `needle` in a filename, enter `needle` in Search from Docs and switch scopes. To replay the menu checks, start in an ordinary folder with three named files, a subfolder and a link to a file in another folder. Use the file and subfolder menus in the order shown above. Read **Copy Paths** in another focused Wayland client so the compositor delivers the text selection.

The reference does not expose Attach to Chat or Add Files Here in any context menu. The earlier findings FE-WIN-037 and FE-WIN-040 were withdrawn. The folder and link screenshots record the earlier window run. Multi-item grouping and wider application-menu parity are still open.

## Large-folder input

The existing paired window pilot ran under Xvfb and private GPU Xwayland. The preview mapped but timed out while waiting for its first frame or visible filename rows. The before/after sample below used the same pinned starting executable, a private 1280 × 800 nested Wayland display, and the window pilot's 8 ms poll, 65-pixel filename threshold, 220 ms between wheel inputs and 12 inputs per launch. Each side opened a disposable, ordinary folder with fixed-size files. The first selected filename was checked in the row and Info by OCR. These are one-launch observations per build and size. Load differed between launches.

| Files | First row, before → after | Selection to Info, before → after | Median wheel to visible filename change, before → after |
| --- | ---: | ---: | ---: |
| 10,000 | 781.56 → 861.59 ms | 84.19 → 74.59 ms | 78.65 → 72.20 ms |
| 100,000 | 2,435.14 → 1,837.92 ms | 137.34 → 102.18 ms | 78.24 → 74.24 ms |

The sample measures paint and response in software rendering. It cannot establish a performance improvement or qualify a physical X11 display. [Raw samples and desktop hashes](render-samples.json)

The review build was also sampled against the original frozen baseline with the same nested display and input cadence.

| Files | First row, baseline → review | Selection to Info, baseline → review | Median wheel to visible filename change, baseline → review |
| --- | ---: | ---: | ---: |
| 10,000 | 684.08 → 418.04 ms | 65.39 → 70.15 ms | 55.97 → 65.97 ms |
| 100,000 | 1,678.20 → 1,899.06 ms | 56.56 → 87.70 ms | 63.02 → 77.42 ms |

System load was higher and differed between launches in this repeat. The samples show slower wheel response and selection in the reviewed preview for both sizes, with mixed first-row times. [Raw events and build hashes](render-samples.json)

## Register disposition

The numbers below use the `FE-WIN-` prefix. The coordinator owns the register.

| State | IDs | Evidence or remaining work |
| --- | --- | --- |
| Closed | 001–002 | Existing XDG directory parsing and order passed the release and preview sidebar observation. |
| Closed | 003–006, 008–009, 022 | Sidebar journeys and the profile and tree regression tests. Commits `66c2de8`, `65a8e1c`, `77a1ef3`, `cfbf658`, `8a9c9dd`, `d03db41`. |
| Closed | 034, 038–039, 041–049, 051 | Single-row, multi-selection, clipboard, destination and link checks. Commits `991ad32`, `465aac5`, `7ecbc74`. |
| Closed | 065, 095, 120 | Tab order, scope switching and the corrected resize evidence. Commits `d03db41`, `b7ca5a8`, `e87ec84`. |
| Partial | 007 | Linux Standard Folder and file-item menus omit the extra generic actions. The Connected Folder sidebar menu still uses the shared place menu. |
| Partial | 013–014 | Tool selection and host reservation covered by automated fixtures in `bd85e94` and `25ac5ff`. A physical two-partition USB stick and a live Worker turn on one partition still need qualification. |
| Partial | 035 | The multi-selection menu is in place. New Folder with Selection needs a host operation that creates the folder, moves the selected entries, and records recoverable partial progress and undo. |
| Blocked | 026 | In-app Browser is deferred by the owner. |
| Open | 010–012, 015–017, 020 | Sidebar activity, free space, drive menu, drive discovery and eject navigation, Chat status qualification and update rows. |
| Open | 023–025 | Toolbar Action availability and contents, and Refresh. |
| Open | 027–030, 050, 052–054, 056, 058, 061–064 | File-list presentation, keyboard selection, pointer gestures, link metadata, hidden settings, limits and recovery. |
| Open | 055, 080–081, 083–088 | Application menus. |
| Open | 059–060 | Recents empty state and Return. |
| Open | 066–072 | Tab menus, drag behaviors, titles, keyboard navigation, middle-click close and the tab limit. |
| Open | 073–075 | New Window destination and offset, and window title. |
| Open | 089–092 | Shortcut and Escape behavior. |
| Open | 093–094, 096–108 | Search count, ranked and ordinary result presentation, keyboard and pointer behavior, paging limit, Recents and Worker entry points. |
| Open | 109, 111–117 | Trash coverage, cut highlighting, file-job strip, previews and thumbnail caching. |
