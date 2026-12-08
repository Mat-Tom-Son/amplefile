# Linux panel parity

Paired observations use the installed `linux-0.4.1` release and the native desktop in separate 1280 × 800 X11 sessions. Each desktop, D-Bus service, and chooser uses a disposable HOME, runtime directory, and profile under `target/`.

- [Released Info for an ordinary folder](release-info.png)
- [Native Info for an ordinary folder](native-info.png)
- [Released Customize Connected Folder](release-customize.png)
- [Native live preview after choosing an icon and a custom color](native-customize.png)
- [Native comparison against the current file](current-comparison.png)
- [Native comparison against another saved version](saved-comparison.png)
- [Technical Details with Saved Text scrolled to the last page](history-technical.png)

## Window checks

Run these commands from the repository root with Xvfb, D-Bus, libXtst, ImageMagick, Python 3, PyGObject, pyatspi, Node 24, and the Linux AT-SPI tools available. The chooser fixture answers the real Linux portal calls using a temporary JSON file. It exercises the desktop’s menu actions and the Engine import path.

```sh
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli
bash benchmarks/native/product-parity/panel/verify.sh history
bash benchmarks/native/product-parity/panel/verify.sh customize
bash benchmarks/native/product-parity/panel/verify.sh inspector
bash benchmarks/native/product-parity/panel/verify.sh worker
```

The History journey opens Version History from the file context menu and through AT-SPI. It operates Compare, both comparison targets, Technical Details, Restore, and Undo by role and name. It checks that Escape and Alt+Left return to Versions and compares the file contents before Restore, after Restore, and after Undo. The native tests also cover binary and oversized comparisons, bounded raw text rows, the newest 50 checkpoints, and the release’s date labels. The host test holds a Worker turn open to verify Restore refusal, Undo retry, and single-use tokens.

The Customize journey renames a Connected Folder and verifies that its portable ID and checkpoint IDs survive. It discards a second edit with Escape, searches for Coffee, selects Rose, checks the pressed preset in AT-SPI, sees a malformed Role refuse editing, and retries after repairing the disposable Role. It runs the checked-in `amplefile:appearance` validator on the exported file and imports those bytes from a file with a `.proposal` suffix. It saves `#9754b2` and checks that reopening Customize with Smile selected reveals the last icon page. The desktop contract test compares the exported bytes with a fixed `linux-0.4.1` export. The host tests check refusal messages for oversized files, symlinks, FIFOs, unsupported versions and kinds, missing names, and unknown icons.

The Worker journey enters Instructions and closes Customize while the field still has focus. It verifies that the window closes and the instructions are persisted under the chosen Connected Folder.

The inspector journey checks the Info and History tab group, arrow-key selection, Ctrl+Left leaving the focused tab selected, Ctrl+I from the focused History tab, and the panel’s pressed state through AT-SPI. It also checks the connection and AI setup controls in an ordinary folder and at the filesystem root.

## Register disposition

The IDs beginning with numbers in this table are FE-PANEL findings. FE-WIN-036 and FE-SET-058 are existing duplicates of FE-PANEL-087.

| Status | IDs | Result |
| --- | --- | --- |
| Closed | 087, 088, 089, 090, FE-WIN-036, FE-SET-058 | File-menu Version History, both comparison targets with line changes, technical metadata and virtualized raw text, Restore confirmation, and Undo. The AT-SPI journey operates the modal and verifies the Back shortcuts. |
| Closed | 092, 093 | Latest 50 checkpoints and release date labels, with real History store tests. |
| Closed | 109, 111, 112, 113, 114, 118, 122, 128, FE-SET-155, FE-SET-156 | Release icon search and presets, custom hex, typed proposal export and import, Name, live folder preview, Role refusal and retry, and Escape. |
| Closed | 096, 097, 098, 103, FE-WIN-079, FE-SET-134, FE-SET-135 | Connection and setup card, disk-root behavior, place-relative Where, Get Info, and tab and toggle semantics. |
| Closed | 132 | The tour’s Browser step follows the deferred Browser pane. See [Native Rust development](../../../../docs/native-rust.md#tour-and-folder-settings). |
| Partial | 106, 107, 126 | The shared phase and mark, Pause/Resume, known progress and Details, and a fixed section order are present. Live phase transitions, the estimated finish time, and a paged file-issues list still need work. |
| Closed | 120 | Instructions save on blur, shortcut, or close. The close journey verifies persisted instructions. |
| Partial | 119 | Customize has a searchable Worker model choice. A provider-backed model save still needs window verification. |
| Partial | 091 | Version History names the restore and Undo. The inline History pane still has the generic notice and persistent Undo. |
| Partial | 099, 100, 101, 102 | Info starts measurement automatically, keeps the results for the window session, and labels partial and failed reads. Forced partial and failed reads and revisiting a measured folder still need a window journey. |
| Partial | 116, 125, 127 | Reset and Undo have disabled states and Customize closes with Escape. Window-scoped modal ownership, Undo availability after reopening, and remaining copy parity are open. |
| Partial | 117 | Import checks the file contents and accepts valid proposals with any suffix. GPUI’s chooser still lacks the release’s `.json` filter. |
| Partial | 129, 133, 134, 139 | The primary Set Up for Me button, empty Chats text, guided folder errors, and suggestion suppression are implemented. The full tour and Set Up for Me window journeys still need verification. |
| Partial | FE-SET-059 | Set Up AI opens AI Providers in Settings. The released Connect Your AI dialog still needs its own native surface. |
| Partial, no change | 094, 095, 104, 105, 115, 123, 124, 130, 131, 135, 136, 137, 138, 140 | The register retains the remaining receipt, panel preference, search selection, type icon, contrast, Role editor, Automation feedback, Trash Info, and tour or suggestion differences. |

Version History publishes the active file-window dialog to the accessibility tree. Customize uses a separate window and publishes its own tree.
