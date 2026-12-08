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
bash benchmarks/native/product-parity/panel/verify.sh search
bash benchmarks/native/product-parity/panel/verify.sh announcements
bash benchmarks/native/product-parity/panel/verify.sh pictures
```

The History journey opens Version History from the file context menu and through AT-SPI. It operates Compare, both comparison targets, Technical Details, Restore, and Undo by role and name. It checks that Escape and Alt+Left return to Versions and compares the file contents before Restore, after Restore, and after Undo. The native tests also cover binary and oversized comparisons, bounded raw text rows, the newest 50 checkpoints, and the release’s date labels. The host test holds a Worker turn open to verify Restore refusal, Undo retry, and single-use tokens.

The Customize journey renames a Connected Folder and verifies that its portable ID and checkpoint IDs survive. It discards a second Name edit with Escape, searches for Coffee, selects Rose, checks the pressed preset in AT-SPI, and retries after repairing a malformed Role. Escape in Purpose returns to the Role summary and keeps Customize open. The journey reopens the Role, saves a new list entry, and finds the notes for Instructions and Role. It runs the checked-in `amplefile:appearance` validator on the export and verifies the portal requests a JSON filter with a fresh token for each import. The fixture returns the same valid bytes with a `.proposal` suffix to exercise content validation. The journey saves a hex color, checks the contrast warning, and reopens Customize to the selected icon’s catalog page. With two file tabs open, Ctrl+W dismisses the dialog while preserving both tabs. The journey tests the initial focus and the dialog card. The desktop contract test compares the exported bytes with a fixed `linux-0.4.1` export. The host tests check refusal messages for oversized files, symlinks, FIFOs, unsupported versions and kinds, missing names, and unknown icons.

The Worker journey enters Instructions and closes Customize while the field still has focus. It checks the dialog and the instructions persisted under the chosen Connected Folder.

The inspector journey checks the Info and History tab group, arrow-key selection, Ctrl+Left leaving the focused tab selected, Ctrl+I from the focused History tab, and the panel’s pressed state through AT-SPI. It also checks the connection and AI setup controls in an ordinary folder and at the filesystem root.

The Search journey holds the disposable Connected Folder’s index refresh lease, refreshes Info, and opens Customize from the **Reading Files** tile. It operates **Pause**, **Details**, and **Resume** through AT-SPI. The announcement journey holds one Pi reply, opens its Chat, checks the harness mark, and then observes **The Worker replied.**, **The Worker is working.**, and **The Worker has a question for you.** once each through AT-SPI. The desktop tests cover the remaining outcome wording and the silent initial state.

The picture journey opens a saved picture with its local bytes temporarily missing. **Try Again** loads the restored picture, **Copy** shows **Copied**, and a separate GTK clipboard reader retrieves the PNG at its original dimensions.

## Earlier panel results

The IDs beginning with numbers in this table are FE-PANEL findings. FE-WIN-036 and FE-SET-058 are existing duplicates of FE-PANEL-087.

| Status | IDs | Result |
| --- | --- | --- |
| Closed | 087, 088, 089, 090, FE-WIN-036, FE-SET-058 | File-menu Version History, both comparison targets with line changes, technical metadata and virtualized raw text, Restore confirmation, and Undo. The AT-SPI journey operates the modal and verifies the Back shortcuts. |
| Closed | 092, 093 | Latest 50 checkpoints and release date labels, with real History store tests. |
| Closed | 109, 111, 112, 113, 114, 118, 122, 128, FE-SET-155, FE-SET-156 | Release icon search and presets, custom hex, typed proposal export and import, Name, live folder preview, Role refusal and retry, and Escape. |
| Closed | 096, 097, 098, 103, FE-WIN-079, FE-SET-134, FE-SET-135 | Connection and setup card, disk-root behavior, place-relative Where, Get Info, and tab and toggle semantics. |
| Closed | 132 | The tour’s Browser step follows the deferred Browser pane. See [Native Rust development](../../../../docs/native-rust.md#tour-and-folder-settings). |
| Closed | 120 | Instructions save on blur, shortcut, or close. The close journey verifies persisted instructions. |
| Verified again in panel3 | 099, 100, 101, 102 | Selected folders measure automatically. The current folder waits for Calculate Size. Selection changes cancel stale walks and at most two walks run across windows. The window journey covers cache reuse, partial counts, failed reads and retry. |
| Verified again in panel3 | 119, 133, 137 | The real window saves a fixture Worker model. The returning tour paints its empty Chats and Settings steps. |
| Partial | FE-SET-059 | Set Up AI opens AI Providers in Settings. The released Connect Your AI dialog still needs its own native surface. |

Version History and Customize publish controls in the file window’s active dialog.

## Panel3 disposition

The register contained 48 open FE-PANEL findings at the start of this lane, including the two platform blockers. IDs below use the FE-PANEL prefix.

| Status | IDs | Evidence or remaining work |
| --- | --- | --- |
| Closed | 035, 048, 049 | The Work journey checks the running composer and status, Sidebar Rename and Delete, and the full question tooltip. [Continued Work](panel3/continued-work.json) |
| Closed | 052, 078 | AT-SPI finds **Runs on Pi** for the active Chat and receives each expected reply, working, and question announcement once. [Announcements](panel3/announcements.json) |
| Closed | 055, 063, 064 | The window opens the recorded thought and file links, reads the saved command and edit, expands the reply’s file list, and checks the Context count and tooltip. [Work steps](panel3/work-steps.json) |
| Closed | 066, 067 | The latest reply shows its Turn Summary and a suggested prompt fills the composer. [Turn Summary](panel3/turn-summary.json) |
| Closed | 079 | A saved picture reports its missing bytes, loads them after Try Again, and shows Copied after putting the PNG on the X11 clipboard. [Clipboard receipt](panel3/picture.json) · [Copied check](panel3/picture-copied.png) |
| Closed | 082, 084, 086 | The preview keeps scoped file drops in the Chat and opening generated pictures in the system viewer. Long Chats load their saved transcript and use a virtual list. Home, End, and Latest work with 2,000 saved replies. [Native Rust development](../../../../docs/native-rust.md#file-window-and-worker-chats) · [Long Chat](panel3/transcript-navigation.json) |
| Closed | 106, 126 | The Info tile shows the phase mark and name. Its shortcut opens the same Customize dialog at Smart Search with the section order intact. [Reading tile](panel3/search-tile-reading.png) · [Paused search](panel3/search-paused.png) |
| Closed | 115, 117, 123, 124, 125 | The Customize window journey checks contrast, the JSON filter, Role recovery and entry edits, both notes, and Escape. The host tests check invalid proposal refusals. [Contrast warning](panel3/customize-contrast-warning.png) |
| Closed | 129, 135, 136 | The first tour shows the Standard Folders and advances from file-row activation and Connect in Info. The window then paints the primary Set Up for Me action. [First tour](panel3/first-tour.json) · [Setup card](panel3/setup-offer.png) |
| Partial | 036, 051, 069, 070, 072 | Still need isolated checks for Stop settling, the title menu status words, the clipboard label after copying, the missing-Chat transition, and transient retry and dismissal. |
| Partial | 075, 077 | The Work journey verifies draft retention. Saved-answer recovery, the timed Answer Sent notice, and the follow-on count still need window checks. |
| Partial | 080, 081, 085 | Delegated and native Child Chat steps and routing during the initial Chat read have implementation changes. Open checks cover child rows for a running reply with no recorded activity, native-child command and edit detail, and steering or queuing as a Chat opens. |
| Partial | 091, 094, 105 | The Version History dialog verifies Restore and Undo. Inline Undo expiry, the full Worker receipt including overflow, and a Related-result row with its file-type icon still need window checks. A removed file counts as Changed and does not offer an open action. |
| Partial | 107, 116, 127 | Search Pause, Resume, and Details work in the fixture. Live progress, its estimate, and the second page of file issues still need a run. Customize still needs a disabled Undo and Reset check on reopening and a copy review of all save states. |
| Partial | 130, 131, 134 | The Automation error and retry and the Trash Info note still need individual window checks. The first-tour fixture exercises the create failure. Browse, missing-folder, and connect failures remain. |
| Partial | 138, 139, 140 | The tour uses the last suggestions read for the same folder and path, and suppresses new reads. The host chooses the saved model or returns empty suggestions. Live suggestions at the Message step and the request trace during the tour still need verification. |
| Blocked | 001, 015 | Agent window placement under Wayland and link drops on the GPUI Agent surface remain platform blockers. |

## Panel3 receipts

- [Released Info before Calculate Size](panel3/release-info-unmeasured.png)
- [Manual and automatic folder size, cache, partial reads and retry](panel3/folder-size.json)
- [Reasoning, work-step links and reply files](panel3/work-steps.json)
- [Turn Summary and suggested prompt](panel3/turn-summary.json)
- [Interrupted reply continuation](panel3/interrupted-reply.json)
- [Question draft, Sidebar actions, and one continuation across two windows](panel3/continued-work.json)
- [Reply, working, and question announcements through AT-SPI](panel3/announcements.json)
- [Navigation through 2,000 saved replies](panel3/transcript-navigation.json)
- [Worker model saved from the file-window dialog](panel3/customize-model.json)
- [Custom color contrast warning](panel3/customize-contrast-warning.png)
- [Smart Search tile while reading files](panel3/search-tile-reading.png) and [Customize with Search paused](panel3/search-paused.png)
- [First tour with folder choices, file-row activation, Connect, and setup](panel3/first-tour.json)
