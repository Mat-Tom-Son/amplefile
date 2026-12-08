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

The Linux window driver checks folder links, Show Original selection, the Get Info hint, sidebar removal from multiple tabs, Ctrl+T insertion, application-menu actions, cross-folder search, and clipboard and folder-menu effects. Build the desktop and Engine alongside the example, then run it on a private display and D-Bus session with a fresh evidence directory. The review run used Xvfb, Openbox and Mesa lavapipe. The driver uses xdotool, ImageMagick and Tesseract for pointer input and visible labels.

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

### Review benchmark

The first six-pair repeat put the 100,000-file median first-row time at 1,542 ms on `aa6931bc` and 1,613 ms on the review build. User CPU samples through the first-list milestone showed the cost of generating ICU collation keys. The desktop now checks whether the listing already follows its locale order before allocating a collation key for each name. The existing key sort still handles listings that need reordering.

Selection-to-Info varied between repeats. A separate profile sampled 36 alternating row selections per build in a 100,000-file Connected Folder. The Info lookup scanned the folder listing on a single selection. Info now uses the cursor when it agrees with the selection and retains the full lookup for other cases. The candidate's UI samples in path component comparison fell from 178 of 6,024 to 1 of 5,599. The base had 149 of 5,694 in the final profile.

Build the desktop and Engine together at each revision and keep both binaries fixed throughout the run. The native pair uses a private Xvfb display, Openbox, lavapipe and disposable profiles. Each size gets six timed launches per build with alternating A/B and B/A pairs in the same Connected Folder fixture. Each timed launch follows a discarded warmup of the same build. The pilot records both executable pairs, verifies their hashes after the last launch and checks that End reaches the final filename.

The final timing run used `aa6931bc` and `2e75bfc6`. The table shows medians and observed ranges in milliseconds. Selection timing starts at the first-row endpoint. The wheel column summarizes each launch's median over 12 inputs.

| Files | First row, base → review | Selection to Info, base → review | Wheel, base → review |
| --- | ---: | ---: | ---: |
| 10,000 | 526.0 (491.2–550.0) → 561.8 (451.1–644.2) | 215.8 (161.6–253.7) → 188.2 (140.0–231.9) | 58.5 (49.4–67.2) → 59.6 (58.2–64.8) |
| 100,000 | 1,457.9 (1,424.3–1,827.7) → 1,290.7 (1,275.0–1,430.4) | 199.4 (189.2–239.9) → 169.2 (131.4–234.8) | 50.6 (50.0–66.4) → 50.5 (49.8–61.0) |

All 24 windows reached the final filename. Wheel medians changed by at most 1.1 ms, within the 8 ms poll interval. The 10,000-file first-row median moved in both directions across repeats. The previous run measured 428.7 ms on the base and 410.6 ms on the candidate. No build or other test ran during timing, and the shared machine's one-minute load ranged from 5.48 to 10.81. The final Engine merge followed the timed build. [Paired trials, binary hashes and CPU profiles](filewin2-review-ab.json)

```sh
export TMPDIR="$PWD/target"
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
export AMPLEFILE_BENCH_DOCUMENT_READER="$PWD/target/debug/amplefile-document-reader"
export AMPLEFILE_WINDOW_ORACLE_FILE="$PWD/benchmarks/native/product-parity/file-window/filewin2-render-masks.json"
cargo build --manifest-path benchmarks/native/window/Cargo.toml --release --locked --offline -j 3 --target-dir target/filewin2-pilot
evidence=$(mktemp -d "$TMPDIR/filewin2-review-ab.XXXXXX")
dbus-run-session -- xvfb-run -a -s '-noreset -screen 0 1440x900x24' \
  bash benchmarks/native/window/run-with-window-manager.sh --inside-private-display \
  target/filewin2-pilot/release/amplefile-window-pilot --compare-native-large-folders \
  "$baseline/amplefile-desktop" "$candidate/amplefile-desktop" "$evidence" 6
```

### Window and host checks

The second-pass window checks exercised type-to-select and horizontal arrow navigation in Icons, a permission-denied folder and successful **Try Again**, empty Recents, and the metadata Preview for a DOCX file. An SVG with a solid red illustration kept its system SVG icon in the grid. The View menu displayed its check mark with Show Hidden Files enabled. The Help menu displayed Shortcut Keys and the preview's version. [Folder recovery](filewin2-folder-recovery.png) · [SVG tile](filewin2-svg-tile.png) · [View menu](filewin2-view-menu.png) · [Help menu](filewin2-help-menu.png)

The sidebar check used three disposable XDG folders and checked Downloads before Pictures and the two commands under the **Connected Folders** heading's **+**. The navigation driver confirmed that a background tab retained Forward history after sidebar removal, that the hidden-files setting carried to a new tab, and that Ctrl+F kept Search open. Down selected the first result in Info, single-click kept the result selected, and Return opened the folder. A separate window run reopened the disposable profile and displayed its hidden file. [Sidebar order](filewin2-sidebar-order.png) · [Connected Folders menu](filewin2-sidebar-add.png) · [Selected Search result](filewin2-search-selection.png)

The review journey selected a file, invoked File → Open Terminal Here, and verified the launched helper's working directory. It opened New Window from Recents and verified that Downloads, the folder underlying that tab, opened in the new window. It also checked the saved Open Recent order, the folder permission error and both recovery controls, Help's Shortcut Keys and About items, and the three tab close commands. A file dropped on the background Downloads tab moved to Downloads. Middle-clicking the Downloads tab closed it. Both gestures kept the current folder in front.

The host process tests group files and a folder in an ordinary folder and a Connected Folder. They check effect and receipt identity, one-use Undo and Redo, rejected collisions and preservation of a new occupant during a partial Undo. The live Worker test verifies that unfinished work leaves both the checkpoint count and the destination unchanged. The grouping inverse lasts for the Engine session. The Rename prompt uses the preview's dialog. Automatic recovery of a grouping operation interrupted by an Engine crash still needs a durable grouping intent.

## Register disposition

The numbers below use the `FE-WIN-` prefix. The coordinator owns the register.

| State | IDs | Evidence or remaining work |
| --- | --- | --- |
| Closed | 001, 003–004, 007–008, 022 | XDG parsing, saved sidebar folders, nested hierarchy, and the window assertions for tab gestures, removal and the Connected Folder sidebar menu. Commits `9445d20`, `cd0b6b3`, `b777407`. |
| Closed | 034, 041, 044, 046–048 | The generated menu contract checks the released labels and order for individual items. Commit `a67a235`. |
| Closed | 006, 038–039, 042, 045 | The driver checks sidebar registration, nested registration from a folder row, folder creation and paste at the clicked destination, and all three paths on the system clipboard. Commits `cfbf658`, `991ad32`, `a67a235`. |
| Closed | 043, 049, 051 | Window assertions cover Show Original, right-click selection and Info, and opening a folder link and reporting a broken link. Commits `a67a235`, `8af7d40`. |
| Closed | 065, 073, 080–081, 084, 086–088 | The driver checks Ctrl+T insertion, the New Window destination, Close Window, tab commands in View, Edit → Select All, and the removed File commands. Commits `4f2abe6`, `68b573e`. |
| Closed | 095–096, 120 | The driver indexes two Connected Folders, keeps their results when a third becomes unavailable, and checks folder attribution, saved scope, the Best Matches heading and line locations. The pane-divider inventory describes the measured behavior. Commits `3ab0359`, `00af7de`, `e87ec84`. |
| Closed | 002, 005 | The isolated sidebar run asserted Downloads before Pictures and both commands under the Connected Folders **+**. |
| Closed | 028–029, 053 | The isolated controls run asserted icon arrow navigation, type-to-select and hidden files after relaunch. The file-navigation driver also checks hidden files in a newly opened tab. |
| Closed | 058 | The file-navigation driver enters a permission-denied folder, checks its error and both recovery buttons, restores permission and opens the listing with **Try Again**. |
| Closed | 066, 068, 071 | The driver checks the three close commands, moves a file by dropping it on a background tab and closes that tab with the middle mouse button. |
| Closed | 085 | The driver checks the Help menu's **Shortcut Keys** and **About AmpleFile** items. |
| Closed | 101–102, 108 | The file-navigation driver checks Down to select, then Return to open, single-click selection, and Ctrl+F keeping Search open. |
| Closed | 115–116 | The binary Preview and SVG test checks the fallback path and the separate thumbnail policy. The isolated controls run also checked the DOCX metadata and SVG tile. |
| Partial | 009 | The nested caret's saved collapse and automatic reveal still need a regression assertion. |
| Partial | 013–014 | The host and platform fixtures cover refusal and eject behavior. Physical qualification needs a two-partition USB device and live Worker activity. Commit `7e3521c`. |
| Partial | 023–025 | The toolbar uses the Connected Folder Action menu and Refresh is in the File menu. Dedicated assertions for the released items and their availability remain open. |
| Partial | 035 | The host operation and one-step inverse pass the grouping and rollback checks. Recovery after an Engine crash and the inline Rename field remain open. |
| Partial | 055 | The View check mark was observed. A regression assertion for the rendered checked state remains open. |
| Partial | 059–060 | The recents empty wording and Return handling are in place. The checked-in journey lacks an empty-Recents assertion and a Return-to-default-app check. |
| Partial | 083 | Fullscreen appears in View. Zoom remains open. |
| Partial | 093–094, 097, 099–100, 106 | Search has progress and empty wording, keeps accepted ranked results on Stop, separates ordinary names from text and pauses after about 10,000 results. Those behaviors need dedicated regression assertions. |
| Partial | 105 | Search filters Recents by name and keeps its current run when the listing is unchanged. An assertion for filtering in Recents remains open. |
| Partial | 107 | Ranked search can include Chat hits. A regression assertion that ordinary results exclude them remains open. |
| Partial | 112–113 | The 600 ms delay and the current-item row above the path bar cover existing archive jobs. Copy and move progress and corresponding assertions remain open. |
| Blocked | 026 | The owner deferred the in-app Browser. |
| Open | 010–012, 015–017, 020 | Sidebar activity, free space, drive menu, drive discovery and eject navigation, Chat status qualification and update rows. |
| Open | 027, 030, 050, 052, 054, 056, 061–064 | File-list presentation, pointer gestures, link metadata, hidden styling and limits. |
| Open | 067, 069–070, 072 | Tab reordering, titles, keyboard navigation and tab limit. |
| Open | 074–075 | New Window offset and window title. |
| Open | 089–092 | Shortcut and Escape behavior. |
| Open | 098, 103–104 | Ordinary result columns, the ask-the-Worker row and nested-folder Search wording. |
| Open | 109, 111, 114, 117 | Trash coverage, cut highlighting, PDF Preview and thumbnail caching. |
