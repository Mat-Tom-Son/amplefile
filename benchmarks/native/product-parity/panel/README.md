# Linux panel parity

Paired observations use the installed `linux-0.4.1` release and the native desktop in separate 1280 × 800 X11 sessions. Each desktop, D-Bus service, and chooser uses a disposable HOME, runtime directory, and profile under `target/`.

- [Released Info for an ordinary folder](release-info.png)
- [Native Info for an ordinary folder](native-info.png)
- [Released Customize Connected Folder](release-customize.png)
- [Native live preview after choosing an icon and a custom color](native-customize.png)
- [Native comparison against the current file](current-comparison.png)
- [Native comparison against another saved version](saved-comparison.png)

## Window checks

Run these commands from the repository root with Xvfb, D-Bus, libXtst, ImageMagick, Python 3, PyGObject, pyatspi, and the Linux AT-SPI tools available. The chooser fixture answers the real Linux portal calls using a temporary JSON file. It exercises the desktop’s menu actions and the Engine import path.

```sh
cargo build --locked --offline -j 3 -p amplefile-desktop -p amplefile-host -p amplefile-cli
bash benchmarks/native/product-parity/panel/verify.sh history
bash benchmarks/native/product-parity/panel/verify.sh customize
bash benchmarks/native/product-parity/panel/verify.sh inspector
bash benchmarks/native/product-parity/panel/verify.sh worker
```

The History journey saves two revisions through the native CLI, opens the file’s context menu, inspects both comparison targets, and verifies the exact file content before Restore, after Restore, and after Undo. The desktop tests additionally cover binary and oversized comparisons, literal diff rows, the newest 50 checkpoints, and the release’s date labels.

The Customize journey renames a real Connected Folder, discards a second edit with Escape, searches for Coffee, selects Rose, checks the pressed preset in AT-SPI, sees a malformed Role refuse editing, and retries after repairing the disposable Role. The preview and file window update together. Export returns the same Coffee and Rose preset that Import reapplies after an intervening change. The exported file also passes the `amplefile:appearance` validator. A hex edit saves `#9754b2`, and Escape closes Customize. The catalog and preset counts are 223 and 24 in the pinned tag.

The Worker journey enters Instructions and closes Customize while the field still has focus. It verifies that the window closes and the instructions are persisted under the chosen Connected Folder.

The inspector journey checks the Info and History tab group, arrow-key selection, Ctrl+I from the focused History tab, and the panel’s pressed state through AT-SPI. It also checks the connection and AI setup controls in an ordinary folder and at the filesystem root.

## Register disposition

The IDs beginning with numbers in this table are FE-PANEL findings. FE-WIN-036 and FE-SET-058 are existing duplicates of FE-PANEL-087.

| Status | IDs | Result |
| --- | --- | --- |
| Closed | 087, 088, 089, 090 | File-menu Version History, two comparison targets, line changes, explanations and details, Restore confirmation and Undo. |
| Closed | 092, 093 | Latest 50 checkpoints and release date labels, with real History store tests. |
| Closed | 109, 111, 112, 113, 114, 118, 122, 128, FE-SET-155, FE-SET-156 | Release icon search and presets, custom hex, typed proposal export and import, Name, live folder preview, Role refusal and retry, and Escape. |
| Closed | 096, 097, 098, 103, FE-WIN-079, FE-SET-134, FE-SET-135 | Connection and setup card, disk-root behavior, place-relative Where, Get Info, and tab and toggle semantics. |
| Closed | 132 | The tour’s Browser step follows the deferred Browser pane. See [Native Rust development](../../../../docs/native-rust.md#tour-and-folder-settings). |
| Partial | 106, 107, 126 | The shared phase and mark, Pause/Resume, known progress and Details, and a fixed section order are present. Live phase transitions, the estimated finish time, and a paged file-issues list still need work. |
| Closed | 120 | Instructions save on blur, shortcut, or close. The close journey verifies persisted instructions. |
| Partial | 119 | Customize has a searchable Worker model choice. A provider-backed model save still needs window verification. |
| Partial | 091 | Version History names the restore and Undo. The inline History pane still has the generic notice and persistent Undo. |
| Partial | 099, 100, 101, 102 | Info starts measurement automatically, keeps the results for the window session, and labels partial and failed reads. Forced partial and failed reads and revisiting a measured folder still need a window journey. |
| Partial | 116, 117, 125, 127 | Reset and Undo have disabled states, Import validates the file and reports refusals, and Customize closes with Escape. Window-scoped modal ownership, Undo availability after reopening, JSON filtering in the chooser, and remaining copy parity are open. |
| Partial | 129, 133, 134, 139 | The primary Set Up for Me button, empty Chats text, guided folder errors, and suggestion suppression are implemented. The full tour and Set Up for Me window journeys still need verification. |
| Partial | FE-SET-059 | Set Up AI opens AI Providers in Settings. The released Connect Your AI dialog still needs its own native surface. |
| Partial, no change | 094, 095, 104, 105, 115, 123, 124, 130, 131, 135, 136, 137, 138, 140 | The register retains the remaining receipt, panel preference, search selection, type icon, contrast, Role editor, Automation feedback, Trash Info, and tour or suggestion differences. |

The Version History dialog uses the shared file-window focus stack. The window’s accessibility publisher currently specializes tour and path-entry dialogs. Publishing the Version History dialog there would add its comparison and restore controls to the screen-reader tree. Customize uses a separate window and publishes its own tree. Embedding it in that focus stack would also need a dialog-tree publisher so its accessible fields and controls remain reachable.
