# File-window parity

The release observation used the installed Linux 0.4.1 RPM with a disposable home and profile under Xvfb and a private D-Bus session. The preview window used the same 1280 × 800 size on Niri nested inside Xvfb. The journeys used real pointer and keyboard input, the GTK folder and file pickers, the preview's Engine and local folders.

| Check | Observed result |
| --- | --- |
| Standard Folders | Both windows used `Docs` from XDG user-dirs and omitted Desktop when it pointed to Home. Downloads preceded Pictures. In the preview, clicking Docs opened the relocated folder. The **+** added a folder chosen in the picker, and its row opened the folder after relaunch. Removing the row left its files intact. **Connect This Folder** registered the Standard Folder. [Release sidebar](released-sidebar.png) · [Restored sidebar](sidebar-restored.png) |
| Connected Folders and tabs | The **+** offered **New Connected Folder…** and **Connect Folder…**. Three registered levels appeared at increasing depths. A collapse survived relaunch, and opening the grandchild revealed both ancestors. Middle-click kept the current tab in front. Ctrl-click opened a front tab between it and the previously opened tab. [Nested folders](sidebar-nested.png) · [Adjacent tabs](sidebar-tabs.png) |
| Search | **All Connected Folders** returned the matching files from two independently registered roots after the same query returned neither in the current folder. The desktop regression also covers a subfolder query where **All Connected Folders** reaches a match above it. [Both results](search-scopes.png) |
| File and folder menus | Right-click selected the clicked row. **Copy Paths** placed the absolute paths of three selected files on three lines of the desktop clipboard. **Paste Here** copied the clipboard file into the clicked folder. **New Folder Here…** created a nested folder. **Connect This Folder** registered the clicked subfolder. **Show Original** opened the target's folder and selected the linked file. Double-clicking a folder link opened its target in the window. A Word document offered **Open in Word**.  [New Folder Here](new-folder-here.png) · [Selection menu](selection-menu.png) · [Link menu](link-menu.png) · [Folder link opened](link-opened.png) · [Office menu](office-menu.png) |
| Deletion wording | The Connected Folder file context menu read **Delete File**. An ordinary file's menu read **Move to Trash**. |
| Eject | The host test covers the three work refusals and a linked ancestor on a companion mount with the same display label. The indexer test covers cancellation, waiting for the current read, and resuming after eject releases the pause. Platform tests cover unlisted mounts, Linux fallback order and a busy device response. Physical USB qualification remains open. |

To replay the sidebar observations, set `XDG_DOCUMENTS_DIR="$HOME/Docs"` and `XDG_DESKTOP_DIR="$HOME"` in the private `user-dirs.dirs`. Create Desktop, Docs, Downloads and Pictures. Open Docs, add a separate ordinary folder from **+**, relaunch, open the added row and remove it. Then register two separate folders with `needle` in a filename, enter `needle` in Search from Docs and switch scopes. To replay the menu checks, start in an ordinary folder with three named files, a subfolder and a link to a file in another folder. Use the file and subfolder menus in the order shown above. Read **Copy Paths** in another focused Wayland client so the compositor delivers the text selection.

The release menu capabilities keep Attach to Chat and Add Files Here disabled. The preview omits both, and the coordinator withdrew FE-WIN-037 and FE-WIN-040. The folder and link screenshots record the earlier window run.

The Rust menu model is checked against 23 released cases. The selection cases cover ordinary and Connected Folders, including selections containing links and nested registrations. Regenerate the fixture with Node 24 from the read-only reference checkout. The extractor executes the tagged menu functions and checks the entry points for Recents and Trash.

```sh
node benchmarks/native/product-parity/file-window/extract-menu-contract.mjs /home/mat/Documents/Dev/amplefile
```

The Linux window driver checks folder links, Show Original selection, the Get Info hint, sidebar removal from multiple tabs, Ctrl+T insertion, application-menu actions, cross-folder search, and clipboard and folder-menu effects. Build the desktop and Engine alongside the example, then run it on a private display and D-Bus session with a fresh evidence directory. The X11 driver uses Openbox, xdotool, ImageMagick and Tesseract. This qualification used Niri nested inside Xvfb on a machine where the X11 client could map without painting.

```sh
cargo build --locked --offline -j 3 -p amplefile-desktop --bin amplefile-desktop --example window-smoke -p amplefile-host --bin amplefile-engine
evidence=$(mktemp -d "$PWD/target/file-navigation.XXXXXX")
TMPDIR="$PWD/target" dbus-run-session -- xvfb-run -a -s "-screen 0 1280x800x24" \
  bash benchmarks/native/window/run-with-window-manager.sh --inside-private-display \
  target/debug/examples/window-smoke --file-navigation-display "$evidence"
```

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

### Second file-window pass

The paired pilot ran one release and one preview trial per size before and after the second pass. Each trial reached the final filename with End. The first-row and selection checks used the same recalibrated glyph masks and a 97% pixel intersection threshold. Wheel latency used 12 inputs per window and an 8 ms poll. The selection column is the interval from the first-row endpoint to the selected row and matching Info.

| Files | First row, before → after | Selection to Info, before → after | Median wheel response, before → after |
| --- | ---: | ---: | ---: |
| 10,000 | 665.30 → 589.71 ms | 155.71 → 264.25 ms | 51.03 → 60.13 ms |
| 100,000 | 1,543.83 → 1,888.54 ms | 165.33 → 255.73 ms | 49.45 → 68.08 ms |

The sidebar now retains its registered-folder hierarchy, visible rows and caret focus handles across paints. Selection and wheel latency were slower in this software-rendered sample after the changes. Concurrent load varied. The private Radeon Xwayland attempt timed out at the filename oracle, leaving hardware qualification open. [Samples and executable hashes](filewin2-render-samples.json) · [Glyph masks](filewin2-render-masks.json)

Use the large-folder pilot with `AMPLEFILE_WINDOW_ORACLE_FILE=$PWD/benchmarks/native/product-parity/file-window/filewin2-render-masks.json`. Run it with software Vulkan and the native document-reader binary as described in the [large-folder qualification](../../large-folders/README.md).

The second-pass window checks exercised type-to-select and horizontal arrow navigation in Icons, a permission-denied folder and successful **Try Again**, empty Recents, and the metadata Preview for a DOCX file. An SVG with a solid red illustration kept its system SVG icon in the grid. The View menu displayed its check mark with Show Hidden Files enabled. The Help menu displayed Shortcut Keys and the preview's version. [Folder recovery](filewin2-folder-recovery.png) · [SVG tile](filewin2-svg-tile.png) · [View menu](filewin2-view-menu.png) · [Help menu](filewin2-help-menu.png)

The sidebar check used three disposable XDG folders and checked Downloads before Pictures and the two commands under the **Connected Folders** heading's **+**. The navigation driver confirmed that a background tab retained Forward history after sidebar removal, that the hidden-files setting carried to a new tab, and that Ctrl+F kept Search open. Down selected the first result in Info, single-click kept the result selected, and Return opened the folder. A separate window run reopened the disposable profile and displayed its hidden file. [Sidebar order](filewin2-sidebar-order.png) · [Connected Folders menu](filewin2-sidebar-add.png) · [Selected Search result](filewin2-search-selection.png)

The host process test groups files and a folder in an ordinary folder and a Connected Folder. It checks effect and receipt identity, one-use Undo and Redo, rejected collisions and preservation of a new occupant during a partial Undo. The grouping inverse lasts for the Engine session. The Rename prompt uses the preview's dialog. Automatic recovery of a grouping operation interrupted by an Engine crash still needs a durable grouping intent.

## First-pass register disposition

The numbers below use the `FE-WIN-` prefix. The coordinator owns the register.

| State | IDs | Evidence or remaining work |
| --- | --- | --- |
| Closed | 001, 003–004, 007–008, 022 | XDG parsing, saved sidebar folders, nested hierarchy, and the window assertions for tab gestures, removal and the Connected Folder sidebar menu. Commits `9445d20`, `cd0b6b3`, `b777407`. |
| Closed | 034, 041, 044, 046–048 | The generated menu contract checks the released labels and order for individual items. Commit `a67a235`. |
| Closed | 006, 038–039, 042, 045 | The driver checks sidebar registration, nested registration from a folder row, folder creation and paste at the clicked destination, and all three paths on the system clipboard. Commits `cfbf658`, `991ad32`, `a67a235`. |
| Closed | 043, 049, 051 | Window assertions cover Show Original, right-click selection and Info, and opening a folder link and reporting a broken link. Commits `a67a235`, `8af7d40`. |
| Closed | 065, 073, 080–081, 084, 086–088 | The driver checks Ctrl+T insertion, the New Window destination, Close Window, tab commands in View, Edit → Select All, and the removed File commands. Commits `4f2abe6`, `68b573e`. |
| Closed | 095–096, 120 | The driver indexes two Connected Folders, keeps their results when a third becomes unavailable, and checks folder attribution, saved scope, the Best Matches heading and line locations. The pane-divider inventory describes the measured behavior. Commits `3ab0359`, `00af7de`, `e87ec84`. |
| Partial | 002, 005, 009 | Ordering and the Connected Folders heading were observed. The nested caret's saved collapse and automatic reveal need regression assertions. |
| Partial | 013–014 | The host and platform fixtures cover refusal and eject behavior. Physical qualification needs a two-partition USB device and live Worker activity. Commit `7e3521c`. |
| Partial | 035 | The release model includes New Folder with Selection. The window needs a host operation that creates the folder and moves the selected entries with recoverable partial progress and undo. |
| Partial | 083, 085 | Fullscreen and Shortcut Keys appear in the application menus. Zoom and the remaining Help-menu parity need work. |
| Blocked | 026 | The owner deferred the in-app Browser. |
| Open | 010–012, 015–017, 020 | Sidebar activity, free space, drive menu, drive discovery and eject navigation, Chat status qualification and update rows. |
| Open | 023–025 | Toolbar Action availability and contents, and Refresh. |
| Open | 027–030, 050, 052–054, 056, 058, 061–064 | File-list presentation, keyboard selection, pointer gestures, link metadata, hidden settings, limits and recovery. |
| Open | 055 | Show Hidden Files needs a checked menu item. |
| Open | 059–060 | Recents empty state and Return. |
| Open | 066–072 | Tab menus, drag behaviors, titles, keyboard navigation, middle-click close and tab limit. |
| Open | 074–075 | New Window offset and window title. |
| Open | 089–092 | Shortcut and Escape behavior. |
| Open | 093–094, 097–108 | Search count, ordinary result presentation and behavior, paging limit, Recents and Worker entry points. |
| Open | 109, 111–117 | Trash coverage, cut highlighting, file-job strip, previews and thumbnail caching. |
