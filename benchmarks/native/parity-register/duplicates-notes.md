# Cross-slice duplicate groups (canonical first, then duplicates)

- BE-ENG-001 <- BE-PLAT-031: KWallet-held 0.4.1 image keys cannot be restored (same closeWhen)
- BE-PLAT-001 <- BE-DOM-001: default profile/state root is 'AmpleFile Rust Development', not ~/.config/AmpleFile
- BE-PLAT-029 <- FE-WIN-077: closing the last window quits the process on Linux instead of keeping host alive
- BE-PLAT-078 <- FE-WIN-119: rebuild docs claim the last window closing keeps the app alive; code quits (doc-vs-code pair)
- FE-WIN-033 <- BE-PLAT-030: no Open With chooser in the file menu (BE-PLAT-092, Other Application picker, kept separate)
- FE-PANEL-004 <- FE-WIN-082: Ctrl+J / View > Toggle AmpleFile Agent missing on Linux
- FE-PANEL-087 <- FE-WIN-036, FE-SET-058: Version History menu item/dialog with Compare and Restore missing
- BE-PLAT-103 <- FE-SET-007: About -> Updates is static text with no status or update/restart action
- BE-PLAT-100 <- FE-WIN-021: no Restart to Update indicator in the sidebar foot
- BE-PLAT-003 <- FE-SET-006: version is 0.1.0, below the released 0.4.1 (About shows it)
- BE-PLAT-090 <- FE-SET-091: picker portal service Exec points into the temporary AppImage mount
- BE-PLAT-035 <- FE-SET-103: window app_id is the development id, not the released identity (desktop entry/WM class)
- FE-SET-102 <- FE-WIN-118, BE-PLAT-188: title-bar window buttons ignore the desktop button layout
- FE-SET-110 <- BE-PLAT-187: desktop accent/contrast changes apply only on window reactivation, not live
- BE-PLAT-104 <- FE-SET-035: Settings -> Command Line offers Add to Terminal on Linux where 0.4.1 does not
- BE-PLAT-199 <- FE-SET-036: Add Skill offered for Claude Code/Codex that are not installed (FE-SET-036 also mentions outdated-Skill removal, which is BE-PLAT-106, kept separate)
- FE-SET-017 <- BE-ENG-123: Computer Control Settings lacks the Wayland screen-sharing guidance text and states
- BE-ENG-129 <- FE-SET-019: rust-only Take Over buttons in Settings -> Computer Control
- FE-SET-096 <- FE-PANEL-110: Connected Folder icons: only about nine names drawn, others show plain folder
- FE-WIN-096 <- FE-PANEL-108: search shows Best Matches as row prefixes, not a section with locations/excerpts
- BE-PLAT-162 <- FE-WIN-076: no cap of 8 windows for a multi-folder open request
- BE-PLAT-184 <- FE-WIN-078: File > Open Recent / recent-connected-folders.json missing
- FE-WIN-017 <- FE-PANEL-045: sidebar Chat rows have no New Reply status
- FE-WIN-018 <- FE-PANEL-046: sidebar Chats section cannot be folded / no attention count (identical closeWhen)
- FE-WIN-019 <- FE-PANEL-050: Chats heading shown before any Chat exists
- FE-PANEL-006 <- FE-PANEL-026: overview digest shown in Agent window; the doc says no surface requests it (same decision resolves both)
- FE-PANEL-041 <- FE-PANEL-043: archived/snoozed Chat still accepts messages; needs banner, Restore and hidden composer
- BE-DOM-014 <- FE-PANEL-121: Role save has no per-field original-value conflict check
- BE-DOM-045 <- BE-DOM-011: managed Connected Folder deletion refused when on another volume from Recently Deleted
- BE-DOM-038 <- BE-PLAT-056: failure writing the outcome receipt after the effect reports the act as failed
- BE-DOM-076 <- BE-PLAT-086: Smart Search indexing does not pause on battery / power saver
- BE-DOM-114 <- BE-PLAT-084, BE-PLAT-085: no suspend/wake handling for Automations (interrupt on suspend, hold admissions, catch-up on resume)
- BE-PLAT-023 <- BE-DOM-109: help automations lacks the Automation authoring guide
- BE-PLAT-070 <- BE-DOM-137: rust-only automations restore verb / restorable deleted Automations

# Severity disagreements inside a group (suggested canonical severity)

- BE-ENG-001: BE-ENG-001 P0, BE-PLAT-031 P1 -> P0
- BE-PLAT-078: BE-PLAT-078 P2, FE-WIN-119 P3 -> P2
- FE-PANEL-004: FE-PANEL-004 P1, FE-WIN-082 P2 -> P1
- FE-PANEL-087: FE-PANEL-087 P1, FE-WIN-036 P2, FE-SET-058 P2 -> P1
- BE-PLAT-103: BE-PLAT-103 P2, FE-SET-007 P1 -> P1
- BE-PLAT-003: BE-PLAT-003 P0, FE-SET-006 P2 -> P0
- BE-PLAT-090: BE-PLAT-090 P2, FE-SET-091 P1 -> P1
- BE-PLAT-035: BE-PLAT-035 P1, FE-SET-103 P2 -> P1
- FE-SET-102: FE-SET-102 P2, FE-WIN-118 P3, BE-PLAT-188 P3 -> P2
- BE-PLAT-104: BE-PLAT-104 P2, FE-SET-035 P3 -> P2
- FE-SET-017: FE-SET-017 P2, BE-ENG-123 P3 -> P2
- FE-WIN-018: FE-WIN-018 P3, FE-PANEL-046 P2 -> P2
- FE-PANEL-006: FE-PANEL-006 P2, FE-PANEL-026 P3 -> P2
- BE-PLAT-070: BE-PLAT-070 P2, BE-DOM-137 P3 -> P2

# Looked at and deliberately not merged

- Doc findings are only merged with another doc finding. A doc finding that code would also close (BE-DOM-031/032, BE-ENG-044/077/106/107/115, BE-PLAT-170, FE-PANEL-025) stays separate from its code finding, because editing the doc closes only the doc one.
- BE-ENG-012 (operations guide) is an umbrella over BE-ENG-028/029/030/031/097; each has its own closeWhen, so they stay separate.
- BE-ENG-114 bundles BE-PLAT-179 and BE-PLAT-180 (keyring behavior) but has a combined closeWhen; kept separate. BE-ENG-015 (save new keys without Secret Service) kept separate from BE-ENG-001/BE-PLAT-031.
- Backend/UI layer pairs where each layer needs its own fix: FE-WIN-104/BE-DOM-071, FE-PANEL-058/BE-ENG-042, FE-PANEL-053/BE-ENG-040, FE-SET-025..027/BE-DOM-125, FE-SET-037/BE-PLAT-173, FE-PANEL-131/BE-DOM-058, FE-WIN-003/BE-PLAT-093, FE-PANEL-088/087 (diff engine vs dialog; 088 is the line-diff detail), FE-SET-115/FE-WIN-070.
- Agent vs Worker surfaces: FE-PANEL-017/027 (@ mentions), FE-PANEL-018/030 (steer), FE-PANEL-014/039 (drafts).
- Related but different closeWhen: BE-PLAT-037/101 (restart offer, confirmation), BE-PLAT-081 (tray) vs 029, BE-PLAT-036/087/088 (desktop id and handlers), FE-SET-072 (chooser window id) vs FE-SET-103, FE-PANEL-128 vs FE-SET-110, FE-WIN-083 vs FE-SET-159 (full screen vs zoom), BE-DOM-106/115/116/BE-PLAT-170 (baseline, reasons) vs BE-DOM-114, BE-PLAT-074/077 (two different /tmp sockets), BE-DOM-004/017 (different intent phases), BE-DOM-034/035 (different verbs), BE-PLAT --parent-task series (one finding per verb).

