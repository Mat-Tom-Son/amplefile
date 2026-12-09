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

The Rust menu model is checked against 27 released cases. The selection cases cover ordinary and Connected Folders, including selections containing links and nested registrations. Regenerate the fixture with Node 24 from the read-only reference checkout. The extractor executes the tagged menu functions and checks the entry points for Recents and Trash.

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

The host process tests group files and a folder in an ordinary folder and a Connected Folder. They check effect and receipt identity, one-use Undo and Redo, rejected collisions and preservation of a new occupant during a partial Undo. The live Worker test verifies that unfinished work leaves both the checkpoint count and the destination unchanged. The grouping inverse lasts for the Engine session. The window selects the grouped folder and opens the Rename dialog. Automatic recovery of a grouping operation interrupted by an Engine crash still needs a durable grouping intent.

### Third file-window pass

The installed 0.4.1 window was observed on a private Xvfb display and D-Bus session with a disposable Home and profile. Its Edit menu included **Paste and Match Style**, Delete showed no accelerator, and its folder-tab menu displayed **Reopen Closed Tab** disabled. The generated Edit and folder-tab fixtures preserve the released labels and order. The file-menu fixture now also covers folders-only selections and a Connected Folder subfolder without a file clipboard. The grouping command uses the same Rename dialog as the release. [Released Edit menu](filewin3-released-edit.png) · [Released folder-tab menu](filewin3-released-tab-menu.png)

The transfer fixture exercises a quick clipboard copy, a move following Cut, and a slower directory copy stopped before publication. It checks cut dimming in two windows, cancellation on the second Escape, dimming for shown dotfiles, and the thumbnail pixels before and after Cut in Icons view. The Core transfer tests cover progress counts, rollback of a staged replacement before publication and removal of the empty source folder when Stop follows the final direct move in a merge. The Engine process test holds the destination History lock during publication and checks that Stop leaves the move intact and its act receipt settles successfully. The operation strip appears after 600 ms. [Running copy](filewin3-transfer-strip.png) · [Icons before and after Cut](filewin3-icons-cut.png)

The file-window journey uses disposable Recents files, a recording default opener and a local Worker protocol fixture. It checks Search against the nested-folder boundary, the result limit and resumption, a Worker request from Search, and the grouped folder's editable name. [Recents Search](filewin3-recents-search.png) · [Search at the limit](filewin3-search-paused.png) · [Rename dialog](filewin3-group-rename.png) The AT-SPI drive journey confirmed the live Worker refusal, including both names, and checked that the drive stayed mounted until the turn settled. The fixture models a removable volume. The two-partition physical USB check remains open.

The large-folder pilot verified End in 12 timed windows across three alternating native A/B and B/A pairs per size. Each timed launch followed a warmup of the same build. The original baseline also passed an earlier A/A check. The timed candidate contains the rendering changes through `38ebc1d5`. Times below are medians in milliseconds. Selection is measured from the first visible row to the selected filename and Info. The wheel column summarizes 12 inputs per launch.

| Files | First row, baseline → candidate | Selection to Info, baseline → candidate | Wheel, baseline → candidate |
| --- | ---: | ---: | ---: |
| 10,000 | 477.6 → 433.3 | 184.3 → 159.2 | 51.5 → 52.0 |
| 100,000 | 1,284.8 → 1,328.7 | 154.3 → 185.7 | 50.4 → 53.3 |

Wheel differences were within the pilot's 8 ms poll interval. First-row and selection times improved at 10,000 files and were slower at 100,000 files. The shared system's one-minute load ranged from 4.27 to 7.42. [Raw observations and executable hashes](filewin3-render-samples.json)

The review reran the native List pilot on `a66bf45d` and `7fd5873f` after Icons began dimming the icon or thumbnail directly. All 12 timed windows reached the final filename with End. Each size used three alternating A/B and B/A pairs under Xvfb, Openbox and lavapipe, with a discarded warmup per window. The 100,000-file selection median increased by 18.3 ms. The wheel medians shifted by less than the 8 ms poll interval at both sizes. One-minute load ranged from 6.40 to 9.32. [Interleaved trials and executable hashes](filewin3-review-ab.json)

| Files | First row, baseline → review | Selection to Info, baseline → review | Wheel, baseline → review |
| --- | ---: | ---: | ---: |
| 10,000 | 435.7 → 436.5 ms | 175.8 → 178.7 ms | 50.7 → 50.3 ms |
| 100,000 | 1,370.1 → 1,365.9 ms | 166.4 → 184.7 ms | 54.3 → 58.2 ms |

Build the desktop, Engine and window driver with the command above. Give `--file-window-display`, `--transfer-jobs-display`, `--file-navigation-display` and `--background-menu-display` a fresh evidence directory each. A private bus with no service activation keeps portal startup out of these X11 input and OCR checks. The `--trash-display` driver can start its own window manager. The passing Trash run used `at-spi-bus-launcher --a11y=1 --screen-reader=1` on the private session bus and set `AT_SPI_BUS_ADDRESS` to a separate private D-Bus daemon, on which the driver started the real AT-SPI registry. It set `MESA_VK_WSI_PRESENT_MODE=immediate` to recover from intermittent black frames in software-rendered Xvfb. [Trash journey assertions](filewin3-trash-journey.json)

```sh
export TMPDIR="$PWD/target"
evidence=$(mktemp -d "$TMPDIR/filewin3-window.XXXXXX")
mkdir -p "$evidence"/bus/{home,config,cache,data,runtime}
chmod 700 "$evidence/bus/runtime"
export HOME="$evidence/bus/home" XDG_CONFIG_HOME="$evidence/bus/config"
export XDG_CACHE_HOME="$evidence/bus/cache" XDG_DATA_HOME="$evidence/bus/data"
export XDG_RUNTIME_DIR="$evidence/bus/runtime" GSETTINGS_BACKEND=memory XDG_SESSION_TYPE=x11
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
cat >"$evidence/bus/session.conf" <<XML
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=$TMPDIR</listen>
  <policy context="default">
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
    <allow own="*"/>
  </policy>
</busconfig>
XML
dbus-run-session --config-file="$evidence/bus/session.conf" -- xvfb-run -a -s "-screen 0 1280x800x24" \
  bash benchmarks/native/window/run-with-window-manager.sh --inside-private-display \
  target/debug/examples/window-smoke --file-window-display "$evidence"
# Repeat with the other OCR modes and a new evidence directory each time.
```

### Fourth-pass selection

A private Xvfb and Openbox session used lavapipe and the same Connected Folder fixture on both builds. Each size got six timed launches per build, with AB and BA order alternating and a discarded warmup before each timed launch. The standard pilot checked the first three rows before the click, the selected name and size in Info, 12 wheel inputs, and the final filename after End. All 48 timed launches passed. The pre-change comparison used `ed876059` and the fixed build used `b04ea613`. Both ran against `d29ca9a1`.

| Comparison | Files | First row, baseline → candidate | Selection to Info, baseline → candidate | Wheel, baseline → candidate |
| --- | ---: | ---: | ---: | ---: |
| Pre-change | 10,000 | 792.8 → 729.7 ms | 275.5 → 234.5 ms | 88.8 → 79.0 ms |
| Pre-change | 100,000 | 2,037.5 → 1,890.2 ms | 225.2 → 192.0 ms | 84.5 → 70.6 ms |
| Fixed | 10,000 | 709.1 → 710.3 ms | 252.1 → 265.1 ms | 88.7 → 82.1 ms |
| Fixed | 100,000 | 1,727.3 → 1,842.5 ms | 209.7 → 208.8 ms | 63.5 → 67.2 ms |

The first-row selection comparison at 100,000 files finished within the 8 ms polling interval on the fixed build. The pre-change run also came in ahead of the baseline on this metric. These runs show mixed first-row and wheel timings under variable shared load.

The full-list work showed up near the end of the listing. At 500 Hz, the gperftools profile of 36 alternating Up and Down selections contained 1,280 samples inside path equality under Info on the baseline and zero on the fixed build. Info now checks that its cursor points at the selected path before it reads the entry. A tab with an empty saved selection skips the listing walk during restore.

The tail-selection pilot verified both final filenames with OCR, then waited for the calibrated filename and size on every input. It collected 12 transitions per launch across six AB / BA pairs at 100,000 files. The fixed build was faster in every pair. The median of each launch's median fell from 297.8 to 246.6 ms, a 17.2% reduction. The one-minute shared load ranged from 17.02 to 27.87. [Raw paired trials, hashes, and CPU sample counts](filewin4-selection.json)

Build the desktop and Engine together at each revision and keep the binaries fixed. Run the earlier six-pair command with `--compare-native-tail-selection` in place of `--compare-native-large-folders` to repeat the tail comparison. The tail mode uses the same approved first-row oracle before moving to the final items.

The full file-window build was timed again after the rendering changes.
The first attempt recorded a 100,000-file startup timeout while the window
showed Loading and ended before the last trial. A fresh run completed all
12 timed launches with six for each build, split evenly between the two sizes.
Every timed window reached the final filename. [Both final-build runs](filewin4-selection.json)

| Files | First row, baseline → final | Selection to Info, baseline → final | Wheel, baseline → final |
| --- | ---: | ---: | ---: |
| 10,000 | 583.5 → 708.2 ms | 212.9 → 184.2 ms | 67.7 → 67.6 ms |
| 100,000 | 2,161.1 → 1,871.8 ms | 279.0 → 200.9 ms | 79.2 → 77.1 ms |

#### Independent review reruns

The same List pilot timed six alternating pairs per size in each rerun.
Selection starts immediately after the first three rows become visible and
ends when the selected filename and size appear in Info. The paired column
takes the median of candidate minus baseline within each alternating pair.

| Comparison with `d29ca9a1` | Files | Baseline → candidate | Median paired change |
| --- | ---: | ---: | ---: |
| Original `b04ea613` run | 10,000 | 252.1 → 265.1 ms | +15.6 ms |
| Exact same executables, rerun | 10,000 | 181.6 → 192.1 ms | +5.4 ms |
| Merged preview before review fixes | 10,000 | 264.5 → 262.2 ms | −35.0 ms |
| Review build | 10,000 | 265.4 → 195.2 ms | −38.7 ms |
| Original `b04ea613` run | 100,000 | 209.7 → 208.8 ms | +0.7 ms |
| Exact same executables, rerun | 100,000 | 187.5 → 223.8 ms | +9.9 ms |
| Merged preview before review fixes | 100,000 | 245.0 → 264.0 ms | −13.0 ms |
| Review build | 100,000 | 322.1 → 321.3 ms | +23.7 ms |

At 10,000 files, five UI-thread profiles sampled 36 alternating selections
between the first two files at 500 Hz. Window drawing accounted for 3,309–6,506
samples per launch. Selection accounted for 14–30 and Info for 30–54.
The baseline had four samples comparing paths inside Info in one launch and
zero in the other. The other builds had zero. The exact historical repeat's
paired increase fits inside an 8 ms polling interval, and the review build
improved in five of six 10,000-file pairs. The draws and refresh loop dominated
the profiles. The traces did not isolate a reproducible selection or Info
regression. [Timings, load, binary hashes and profile summaries](filewin4-selection.json)

The final file-window build passed the five targeted walks on a private AT-SPI
session. The broader window walk also exercised application menus, toolbar
order, tab focus, Search, scroll without losing the selection, and a copy
conflict. [Targeted window assertions and binary hashes](filewin4-window-checks.json)

### Multi-selection Info after merging rust-rebuild

Info looks up selected paths in the current listing and displays the first
eight in visible order. Worker attachments use the same index for the full
selection. Folder loads build the index in the background. Folder watch updates
keep it in sync when a row moves, appears or disappears.

The baseline is the merge at `e9a1be4b`. In a 100,000-file Connected Folder,
three alternating pairs per selection count each sent six Shift+Down inputs.
The endpoint was the rendered Info count, calibrated with OCR before measuring.
The window column gives the median of the three launch medians and their range.
The lookup column isolates the former scan and the indexed lookup, with 16
interleaved samples of each. All times are in milliseconds.

| Selected | Shift+Down to Info, before → after | Summary lookup, before → after |
| ---: | ---: | ---: |
| 2 | 175.2 [151.2–231.4] → 108.3 [96.2–112.0] | 10.420 → 0.013 |
| 1,000 | 179.9 [179.3–196.2] → 109.4 [94.4–126.3] | 22.420 → 0.879 |

Run [the window timing driver](multi-selection-window.py) inside private Xvfb
and D-Bus with a 1440×900 display, the baseline desktop, the candidate desktop,
a fresh output path and a pair count. Each desktop needs its sibling Engine and
document reader. The CPU comparison runs with
`cargo test -p amplefile-desktop --locked --offline -j 2 large_listing_selection_timing -- --ignored --nocapture`.
[Raw timings and executable hashes](filewin4-multi-selection.json)

### Worker activity during a turn

The release aggregates activity when it receives Chat updates. Running turns
take priority over unread replies, and a folded parent includes its descendants.
The preview now updates its folder activity when Chat snapshots or read markers
change. A 400 ms timer steps the Working dot, and Reduce Motion leaves it steady.

The same parked nested Worker ran in each of three alternating A/B pairs.
Over six seconds without input or screenshots, median desktop CPU fell from
153.2% to 19.5% of one core on Xvfb and lavapipe. Before releasing each Worker,
the walk checked the visible pulse. After completion it checked the green
unread dot and its movement to the child when the parent was opened.
`AMPLEFILE_ACTIVITY_CPU_SAMPLE` gives the `folder-activity` AT-SPI walk an
output path for the CPU sample. [Raw samples and executable hashes](filewin4-worker-cpu.json)

## Register disposition

The fifth pass has its own [file-window qualification report](filewin5.md).
The table below records the prior passes.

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
| Closed | 009 | The AT-SPI journey folds both levels, reopens the focused parent with Right, closes it with Left, verifies the disclosure after Quit, and opens both ancestors by visiting the nested folder. A table covers the already-open and already-closed keys, modifiers and caret activation. |
| Closed | 014 | The AT-SPI drive fixture checks a live Worker refusal naming both the Connected Folder and drive. The mounted fixture remains available until the turn completes. Commit `9ccac2e5`. |
| Blocked | 013 | The host and platform fixtures cover whole-disk eject behavior. Final qualification needs a physical two-partition USB device. |
| Closed | 023–025 | The AT-SPI journey asserts the order of the toolbar controls, the absence of Action and Refresh from an ordinary folder toolbar, and all three linked Connected Folder Action entries in order. |
| Closed | 035 | The window driver groups three files, types into the Rename dialog and confirms that the renamed folder contains all three originals. Host tests cover grouping, partial rollback, and the one-step inverse. Recovery after an Engine crash still needs a durable grouping intent. |
| Closed | 055 | The AT-SPI window driver asserts both checkbox states and toggles the command through View. |
| Closed | 059–060, 105 | The window driver checks the empty wording, the fixed result columns, name filtering, and Return to a recording default opener both with and without Search. |
| Partial | 083 | Unmodified F11 entered and exited full screen in both 0.4.1 and the merged preview under X11. Whole-window zoom remains open. [X11 checks and measured release zoom](filewin4-view.json) |
| Closed | 093–094, 098–100, 104, 106–107 | Search assertions cover the count states, result headers, promotion of duplicate text hits, the 10,000-result pause, resumption to 10,003, nested-folder wording and scope, empty results, and exclusion of Chats from ordinary matches. |
| Closed | 097 | Stop keeps published Best Matches and cancels outstanding ranked work, as in 0.4.1. The deterministic test delivers an old reply after Stop and again after Keep Searching has retried that folder. Only the new reply changes Best Matches. |
| Closed | 103 | The AT-SPI journey uses the first Connected Folder from a new plain-folder window, then the last one shown, and checks Return in Connected Folder Search. It restores an unavailable destination and checks that the failed Ask stays canceled. |
| Closed | 112–113 | Transfer progress uses the existing window strip. The isolated driver checks fast copy, a Cut move, and a slow copy with its current item and Stop above the path bar. Core and Engine process tests cover both sides of publication, merge cleanup and the act receipt. Commits `60b7778d`, `7fd5873f`. |
| Blocked | 026 | The owner deferred the in-app Browser. |
| Partial | 017 | New Reply appeared with its badge after a local Worker request. The three-status order still needs a dedicated window assertion. |
| Closed | 010 | A disposable nested Worker makes its closed parent's dot pulse, then marks the unread reply in green. Opening the parent moves the mark to the child. The table-driven test covers archive and Working priority. |
| Closed | 012 | The mounted drive menu's enabled commands match the [released contract](drive-menu-contract.json). The window opens File System in a new tab. Commit `a1beb719`. |
| Open | 011, 015–016, 020 | Drive free space, drive discovery, eject navigation and update rows. |
| Closed | 050, 054 | The window drivers check foreground and background folder-row gestures and compare hidden-file text pixels against their ordinary appearance. |
| Closed | 061 | Privately observed 0.4.1 centering Path copied over the list and stacking repeats. AT-SPI walks verify centered error, ordinary and success cards, independent dismissal, hover-paused timeout, a dismissed folder warning after reload, and Trash Put Back → Show selecting the restored file. |
| Open | 027, 030, 052, 056, 062–064 | File-list presentation, selection rectangle, link metadata, measured sizes and view memory. |
| Open | 067, 069–070, 072 | Tab reordering, titles, keyboard navigation and tab limit. |
| Open | 074–075 | New Window offset and window title. |
| Closed | 089–092, 111 | The window drivers exercise the retired Linux key aliases, the two Escape steps, clipboard movement after the first Escape, and cut dimming in two windows. |
| Open | 109, 114, 117 | Trash coverage, PDF Preview and thumbnail caching. |

### View zoom

In 0.4.1, **Zoom In** enlarged the sidebar and the other file-window content
while the client stayed 1280×800. The content boundary beside the sidebar
moved from x=228 to x=250. GPUI 0.2.2 exposes the display scale as a getter.
`Window::set_rem_size` changes rem units. The file window also uses fixed
logical pixels for control sizes, list rows and panel widths. Resizing the
window changes its bounds. Matching **Actual Size**, **Zoom In** and **Zoom
Out** requires a per-window logical scale applied to layout, painting, pointer
coordinates and accessibility bounds together.

The [F11 driver](fullscreen-x11.py) sends the raw X11 keycode and checks the
window manager's fullscreen state in both directions. Name-based key
synthesis added Alt to F11 on the isolated Xvfb keymap.
