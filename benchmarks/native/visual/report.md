# Linux visual comparison

0.4.1 is on the left. Rust is on the right. Both main windows use 1440 × 900 root pixels at 96 DPI and 100% scale. The overlay marks pixel changes in pink over a muted 0.4.1 image.

Release source `a11465b3e98b`. Rust worktree `7749d207bfc9`.

Match score = named on-screen AT-SPI pairs within tolerance divided by all named matched or one-sided rows. Pairing keeps controls within shared Sidebar and Path landmarks. A label without a name uses its AT-SPI Text. Anonymous boxes remain in the table. Font size is tested only when both nodes expose it. Pixel equality is exact RGB equality.

Compressed evidence masks local account names and full paths that contain them. Raw captures and scoring use the original pixels.

Tolerance is ±2 px position, ±2 px size and ±0 pt font size.

| Theme | State | Match | In / Out / 0.4.1 only / Rust only | Same pixels | Largest measured deltas | Evidence |
| --- | --- | ---: | ---: | ---: | --- | --- |
| dark | first-launch | 0.8% | 1 / 3 / 112 / 2 | 20.9% | AmpleFile (22 px) · Start Tour (18 px) · Skip (16 px) | [Pair](evidence/dark/first-launch-pair.png) · [Overlay](evidence/dark/first-launch-overlay.png) · [Geometry](evidence/dark/first-launch.tsv) |
| dark | list-selection | 2.8% | 6 / 32 / 131 / 44 | 73.5% | Field Brief.pdf (187 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (112 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (110 px) | [Pair](evidence/dark/list-selection-pair.png) · [Overlay](evidence/dark/list-selection-overlay.png) · [Geometry](evidence/dark/list-selection.tsv) |
| dark | icons-selection | 4.7% | 7 / 37 / 70 / 35 | 77.5% | Field Brief.pdf (187 px) · Update Pi (132 px) · Summary of observations from the northern field expedition and planning workshop.txt (126 px) | [Pair](evidence/dark/icons-selection-pair.png) · [Overlay](evidence/dark/icons-selection-overlay.png) · [Geometry](evidence/dark/icons-selection.tsv) |
| dark | sidebar | 4.6% | 7 / 37 / 74 / 35 | 77.5% | Field Brief.pdf (187 px) · Update Pi (132 px) · Summary of observations from the northern field expedition and planning workshop.txt (126 px) | [Pair](evidence/dark/sidebar-pair.png) · [Overlay](evidence/dark/sidebar-overlay.png) · [Geometry](evidence/dark/sidebar.tsv) |
| dark | folder-tabs | 1.7% | 3 / 53 / 88 / 34 | 66.5% | Folder Tabs (1032 px) · Project Notes (228 px) · Research Atlas (221 px) | [Pair](evidence/dark/folder-tabs-pair.png) · [Overlay](evidence/dark/folder-tabs-overlay.png) · [Geometry](evidence/dark/folder-tabs.tsv) |
| dark | info-file | 2.8% | 6 / 32 / 131 / 44 | 73.5% | Field Brief.pdf (187 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (112 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (110 px) | [Pair](evidence/dark/info-file-pair.png) · [Overlay](evidence/dark/info-file-overlay.png) · [Geometry](evidence/dark/info-file.tsv) |
| dark | info-folder | 2.7% | 6 / 31 / 138 / 46 | 71.1% | Drafts (187 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (112 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (110 px) | [Pair](evidence/dark/info-folder-pair.png) · [Overlay](evidence/dark/info-folder-overlay.png) · [Geometry](evidence/dark/info-folder.tsv) |
| dark | info-connected | 7.2% | 10 / 43 / 58 / 28 | 74.5% | Update Pi (132 px) · View (78 px) · Field Studies (77 px) | [Pair](evidence/dark/info-connected-pair.png) · [Overlay](evidence/dark/info-connected-overlay.png) · [Geometry](evidence/dark/info-connected.tsv) |
| dark | info-standard | 4.7% | 7 / 37 / 70 / 35 | 77.5% | Field Brief.pdf (187 px) · Update Pi (132 px) · Summary of observations from the northern field expedition and planning workshop.txt (126 px) | [Pair](evidence/dark/info-standard-pair.png) · [Overlay](evidence/dark/info-standard-overlay.png) · [Geometry](evidence/dark/info-standard.tsv) |
| dark | history | 7.7% | 10 / 34 / 56 / 30 | 79.6% | Update Pi (132 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (87 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (85 px) | [Pair](evidence/dark/history-pair.png) · [Overlay](evidence/dark/history-overlay.png) · [Geometry](evidence/dark/history.tsv) |
| dark | customize | 1.0% | 1 / 60 / 30 / 7 | 12.9% | Use Beach Icon (534 px) · Use Indigo Color (485 px) · Customize Connected Folder (160 px) | [Pair](evidence/dark/customize-pair.png) · [Overlay](evidence/dark/customize-overlay.png) · [Geometry](evidence/dark/customize.tsv) |
| dark | worker-chat | 3.5% | 7 / 45 / 110 / 38 | 72.8% | Review the Field Notes and Prepare a Long Summary for the Planning Meeting (253 px) · Update Pi (132 px) · Send Answer (129 px) | [Pair](evidence/dark/worker-chat-pair.png) · [Overlay](evidence/dark/worker-chat-overlay.png) · [Geometry](evidence/dark/worker-chat.tsv) |
| dark | message-suggestions | 7.5% | 10 / 42 / 54 / 28 | 74.5% | Update Pi (132 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (87 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (85 px) | [Pair](evidence/dark/message-suggestions-pair.png) · [Overlay](evidence/dark/message-suggestions-overlay.png) · [Geometry](evidence/dark/message-suggestions.tsv) |
| dark | model-picker | 6.6% | 10 / 46 / 62 / 34 | 68.3% | Update Pi (132 px) · Default (97 px) · Field Notes Model (94 px) | [Pair](evidence/dark/model-picker-pair.png) · [Overlay](evidence/dark/model-picker-overlay.png) · [Geometry](evidence/dark/model-picker.tsv) |
| dark | context-control | 4.1% | 7 / 44 / 87 / 33 | 74.8% | Review the Field Notes and Prepare a Long Summary for the Planning Meeting (253 px) · Update Pi (132 px) · Copy Message (97 px) | [Pair](evidence/dark/context-control-pair.png) · [Overlay](evidence/dark/context-control-overlay.png) · [Geometry](evidence/dark/context-control.tsv) |
| dark | settings-appearance | 4.6% | 3 / 12 / 36 / 14 | 39.2% | Appearance (757 px) · AI Models (3 px) · AI Providers (3 px) | [Pair](evidence/dark/settings-appearance-pair.png) · [Overlay](evidence/dark/settings-appearance-overlay.png) · [Geometry](evidence/dark/settings-appearance.tsv) |
| dark | settings-ai-providers | 3.6% | 3 / 14 / 48 / 18 | 35.9% | Image Providers (531 px) · AI Providers (119 px) · AI Agent Apps (6 px) | [Pair](evidence/dark/settings-ai-providers-pair.png) · [Overlay](evidence/dark/settings-ai-providers-overlay.png) · [Geometry](evidence/dark/settings-ai-providers.tsv) |
| dark | settings-ai-models | 5.0% | 3 / 13 / 37 / 7 | 39.0% | Open AI Providers (373 px) · AI Models (161 px) · AI Models (3 px) | [Pair](evidence/dark/settings-ai-models-pair.png) · [Overlay](evidence/dark/settings-ai-models-overlay.png) · [Geometry](evidence/dark/settings-ai-models.tsv) |
| dark | settings-computer-control | 10.7% | 3 / 13 / 9 / 3 | 41.8% | Computer Control (496 px) · Check Accessibility (33 px) · AI Models (3 px) | [Pair](evidence/dark/settings-computer-control-pair.png) · [Overlay](evidence/dark/settings-computer-control-overlay.png) · [Geometry](evidence/dark/settings-computer-control.tsv) |
| dark | settings-search | 10.3% | 3 / 13 / 12 / 1 | 44.7% | Search (487 px) · Smart Search (6 px) · AI Models (3 px) | [Pair](evidence/dark/settings-search-pair.png) · [Overlay](evidence/dark/settings-search-overlay.png) · [Geometry](evidence/dark/settings-search.tsv) |
| dark | settings-automations | 11.5% | 3 / 13 / 9 / 1 | 45.5% | Automations (481 px) · Limits (6 px) · AI Models (3 px) | [Pair](evidence/dark/settings-automations-pair.png) · [Overlay](evidence/dark/settings-automations-overlay.png) · [Geometry](evidence/dark/settings-automations.tsv) |
| dark | settings-command-line | 6.1% | 3 / 14 / 28 / 4 | 39.2% | Command Line (245 px) · Show Skill (71 px) · Copy Skill (47 px) | [Pair](evidence/dark/settings-command-line-pair.png) · [Overlay](evidence/dark/settings-command-line-overlay.png) · [Geometry](evidence/dark/settings-command-line.tsv) |
| dark | settings-file-manager | 5.5% | 3 / 12 / 27 / 13 | 38.3% | File Manager (233 px) · AI Models (3 px) · AI Providers (3 px) | [Pair](evidence/dark/settings-file-manager-pair.png) · [Overlay](evidence/dark/settings-file-manager-overlay.png) · [Geometry](evidence/dark/settings-file-manager.tsv) |
| dark | settings-recently-deleted | 9.7% | 3 / 12 / 13 / 3 | 45.4% | Recently Deleted (496 px) · AI Models (3 px) · AI Providers (3 px) | [Pair](evidence/dark/settings-recently-deleted-pair.png) · [Overlay](evidence/dark/settings-recently-deleted-overlay.png) · [Geometry](evidence/dark/settings-recently-deleted.tsv) |
| dark | settings-shortcut-keys | 2.7% | 3 / 14 / 72 / 24 | 40.6% | Shortcut Keys (1259 px) · File Actions (6 px) · Files (6 px) | [Pair](evidence/dark/settings-shortcut-keys-pair.png) · [Overlay](evidence/dark/settings-shortcut-keys-overlay.png) · [Geometry](evidence/dark/settings-shortcut-keys.tsv) |
| dark | settings-about | 8.1% | 3 / 14 / 16 / 4 | 43.8% | About (262 px) · Take the Tour (14 px) · Icon Credits (7 px) | [Pair](evidence/dark/settings-about-pair.png) · [Overlay](evidence/dark/settings-about-overlay.png) · [Geometry](evidence/dark/settings-about.tsv) |
| dark | rename | 9.1% | 1 / 5 / 5 / 0 | 37.9% | Rename (60 px) · Name (60 px) · Cancel (51 px) | [Pair](evidence/dark/rename-pair.png) · [Overlay](evidence/dark/rename-overlay.png) · [Geometry](evidence/dark/rename.tsv) |
| dark | new-folder | 9.1% | 1 / 5 / 5 / 0 | 38.1% | Cancel (60 px) · New Folder (60 px) · Name (60 px) | [Pair](evidence/dark/new-folder-pair.png) · [Overlay](evidence/dark/new-folder-overlay.png) · [Geometry](evidence/dark/new-folder.tsv) |
| dark | delete | 11.1% | 1 / 3 / 5 / 0 | 44.4% | Delete Archives? (60 px) · Cancel (42 px) · Delete Folder (27 px) | [Pair](evidence/dark/delete-pair.png) · [Overlay](evidence/dark/delete-overlay.png) · [Geometry](evidence/dark/delete.tsv) |
| dark | go-to-folder | 6.7% | 1 / 4 / 6 / 4 | 66.4% | Go to Folder (880 px) · Folder or file path (25 px) · Completions (20 px) | [Pair](evidence/dark/go-to-folder-pair.png) · [Overlay](evidence/dark/go-to-folder-overlay.png) · [Geometry](evidence/dark/go-to-folder.tsv) |
| dark | context-menu | 2.7% | 6 / 46 / 130 / 41 | 64.7% | Compress “Meeting Notes.txt” (231 px) · Copy File Path (231 px) · Copy “Meeting Notes.txt” (231 px) | [Pair](evidence/dark/context-menu-pair.png) · [Overlay](evidence/dark/context-menu-overlay.png) · [Geometry](evidence/dark/context-menu.tsv) |
| dark | action-menu | 5.4% | 9 / 39 / 85 / 34 | 76.0% | Update Pi (132 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (88 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (86 px) | [Pair](evidence/dark/action-menu-pair.png) · [Overlay](evidence/dark/action-menu-overlay.png) · [Geometry](evidence/dark/action-menu.tsv) |
| dark | search | 3.7% | 5 / 34 / 63 / 34 | 75.1% | Search Project Notes (631 px) · Update Pi (132 px) · Connect This Folder (131 px) | [Pair](evidence/dark/search-pair.png) · [Overlay](evidence/dark/search-overlay.png) · [Geometry](evidence/dark/search.tsv) |
| dark | agent-popover | 0.9% | 2 / 45 / 130 / 51 | 46.8% | Folder Tabs (1032 px) · Runs on Pi (514 px) · Chats (512 px) | [Pair](evidence/dark/agent-popover-pair.png) · [Overlay](evidence/dark/agent-popover-overlay.png) · [Geometry](evidence/dark/agent-popover.tsv) |
| dark | trash | 4.2% | 5 / 31 / 61 / 22 | 82.3% | Update Pi (132 px) · Trash (109 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (84 px) | [Pair](evidence/dark/trash-pair.png) · [Overlay](evidence/dark/trash-overlay.png) · [Geometry](evidence/dark/trash.tsv) |
| dark | recents | 3.9% | 5 / 29 / 70 / 25 | 80.5% | Update Pi (132 px) · Date Modified (96 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (84 px) | [Pair](evidence/dark/recents-pair.png) · [Overlay](evidence/dark/recents-overlay.png) · [Geometry](evidence/dark/recents.tsv) |
| dark | tour | 0.6% | 1 / 3 / 170 / 2 | 19.4% | AmpleFile (39 px) · Start Tour (35 px) · Skip (33 px) | [Pair](evidence/dark/tour-pair.png) · [Overlay](evidence/dark/tour-overlay.png) · [Geometry](evidence/dark/tour.tsv) |
| light | first-launch | 0.8% | 1 / 3 / 112 / 2 | 48.3% | AmpleFile (22 px) · Start Tour (18 px) · Skip (16 px) | [Pair](evidence/light/first-launch-pair.png) · [Overlay](evidence/light/first-launch-overlay.png) · [Geometry](evidence/light/first-launch.tsv) |
| light | list-selection | 2.8% | 6 / 32 / 131 / 44 | 77.4% | Field Brief.pdf (187 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (112 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (110 px) | [Pair](evidence/light/list-selection-pair.png) · [Overlay](evidence/light/list-selection-overlay.png) · [Geometry](evidence/light/list-selection.tsv) |
| light | icons-selection | 4.7% | 7 / 37 / 70 / 35 | 79.7% | Field Brief.pdf (187 px) · Update Pi (132 px) · Summary of observations from the northern field expedition and planning workshop.txt (126 px) | [Pair](evidence/light/icons-selection-pair.png) · [Overlay](evidence/light/icons-selection-overlay.png) · [Geometry](evidence/light/icons-selection.tsv) |
| light | sidebar | 4.7% | 7 / 37 / 70 / 35 | 79.7% | Field Brief.pdf (187 px) · Update Pi (132 px) · Summary of observations from the northern field expedition and planning workshop.txt (126 px) | [Pair](evidence/light/sidebar-pair.png) · [Overlay](evidence/light/sidebar-overlay.png) · [Geometry](evidence/light/sidebar.tsv) |
| light | folder-tabs | 1.6% | 3 / 53 / 88 / 38 | 75.3% | Folder Tabs (1032 px) · Project Notes (228 px) · Research Atlas (221 px) | [Pair](evidence/light/folder-tabs-pair.png) · [Overlay](evidence/light/folder-tabs-overlay.png) · [Geometry](evidence/light/folder-tabs.tsv) |
| light | info-file | 2.8% | 6 / 32 / 131 / 44 | 77.4% | Field Brief.pdf (187 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (112 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (110 px) | [Pair](evidence/light/info-file-pair.png) · [Overlay](evidence/light/info-file-overlay.png) · [Geometry](evidence/light/info-file.tsv) |
| light | info-folder | 2.8% | 6 / 31 / 134 / 46 | 75.8% | Drafts (187 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (112 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (110 px) | [Pair](evidence/light/info-folder-pair.png) · [Overlay](evidence/light/info-folder-overlay.png) · [Geometry](evidence/light/info-folder.tsv) |
| light | info-connected | 7.4% | 10 / 43 / 54 / 28 | 82.6% | Update Pi (132 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (88 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (86 px) | [Pair](evidence/light/info-connected-pair.png) · [Overlay](evidence/light/info-connected-overlay.png) · [Geometry](evidence/light/info-connected.tsv) |
| light | info-standard | 4.7% | 7 / 37 / 70 / 35 | 79.7% | Field Brief.pdf (187 px) · Update Pi (132 px) · Summary of observations from the northern field expedition and planning workshop.txt (126 px) | [Pair](evidence/light/info-standard-pair.png) · [Overlay](evidence/light/info-standard-overlay.png) · [Geometry](evidence/light/info-standard.tsv) |
| light | history | 7.7% | 10 / 34 / 56 / 30 | 87.1% | Update Pi (132 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (87 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (85 px) | [Pair](evidence/light/history-pair.png) · [Overlay](evidence/light/history-overlay.png) · [Geometry](evidence/light/history.tsv) |
| light | customize | 1.0% | 1 / 60 / 30 / 7 | 24.0% | Use Beach Icon (534 px) · Use Indigo Color (485 px) · Customize Connected Folder (160 px) | [Pair](evidence/light/customize-pair.png) · [Overlay](evidence/light/customize-overlay.png) · [Geometry](evidence/light/customize.tsv) |
| light | worker-chat | 3.4% | 7 / 45 / 110 / 42 | 80.9% | Review the Field Notes and Prepare a Long Summary for the Planning Meeting (253 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (146 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (144 px) | [Pair](evidence/light/worker-chat-pair.png) · [Overlay](evidence/light/worker-chat-overlay.png) · [Geometry](evidence/light/worker-chat.tsv) |
| light | message-suggestions | 7.5% | 10 / 42 / 54 / 28 | 82.9% | Update Pi (132 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (87 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (85 px) | [Pair](evidence/light/message-suggestions-pair.png) · [Overlay](evidence/light/message-suggestions-overlay.png) · [Geometry](evidence/light/message-suggestions.tsv) |
| light | model-picker | 6.6% | 10 / 46 / 62 / 34 | 76.1% | Update Pi (132 px) · Default (97 px) · Field Notes Model (94 px) | [Pair](evidence/light/model-picker-pair.png) · [Overlay](evidence/light/model-picker-overlay.png) · [Geometry](evidence/light/model-picker.tsv) |
| light | context-control | 4.1% | 7 / 44 / 87 / 33 | 84.1% | Review the Field Notes and Prepare a Long Summary for the Planning Meeting (253 px) · Update Pi (132 px) · Copy Message (94 px) | [Pair](evidence/light/context-control-pair.png) · [Overlay](evidence/light/context-control-overlay.png) · [Geometry](evidence/light/context-control.tsv) |
| light | settings-appearance | 4.6% | 3 / 12 / 36 / 14 | 42.3% | Appearance (757 px) · AI Models (3 px) · AI Providers (3 px) | [Pair](evidence/light/settings-appearance-pair.png) · [Overlay](evidence/light/settings-appearance-overlay.png) · [Geometry](evidence/light/settings-appearance.tsv) |
| light | settings-ai-providers | 3.6% | 3 / 14 / 48 / 18 | 39.0% | Image Providers (531 px) · AI Providers (119 px) · AI Agent Apps (6 px) | [Pair](evidence/light/settings-ai-providers-pair.png) · [Overlay](evidence/light/settings-ai-providers-overlay.png) · [Geometry](evidence/light/settings-ai-providers.tsv) |
| light | settings-ai-models | 5.0% | 3 / 13 / 37 / 7 | 43.0% | Open AI Providers (373 px) · AI Models (161 px) · AI Models (3 px) | [Pair](evidence/light/settings-ai-models-pair.png) · [Overlay](evidence/light/settings-ai-models-overlay.png) · [Geometry](evidence/light/settings-ai-models.tsv) |
| light | settings-computer-control | 10.7% | 3 / 13 / 9 / 3 | 44.1% | Computer Control (496 px) · Check Accessibility (33 px) · AI Models (3 px) | [Pair](evidence/light/settings-computer-control-pair.png) · [Overlay](evidence/light/settings-computer-control-overlay.png) · [Geometry](evidence/light/settings-computer-control.tsv) |
| light | settings-search | 10.3% | 3 / 13 / 12 / 1 | 46.9% | Search (487 px) · Smart Search (6 px) · AI Models (3 px) | [Pair](evidence/light/settings-search-pair.png) · [Overlay](evidence/light/settings-search-overlay.png) · [Geometry](evidence/light/settings-search.tsv) |
| light | settings-automations | 11.5% | 3 / 13 / 9 / 1 | 47.9% | Automations (481 px) · Limits (6 px) · AI Models (3 px) | [Pair](evidence/light/settings-automations-pair.png) · [Overlay](evidence/light/settings-automations-overlay.png) · [Geometry](evidence/light/settings-automations.tsv) |
| light | settings-command-line | 6.1% | 3 / 14 / 28 / 4 | 42.2% | Command Line (245 px) · Show Skill (71 px) · Copy Skill (47 px) | [Pair](evidence/light/settings-command-line-pair.png) · [Overlay](evidence/light/settings-command-line-overlay.png) · [Geometry](evidence/light/settings-command-line.tsv) |
| light | settings-file-manager | 5.5% | 3 / 12 / 27 / 13 | 41.0% | File Manager (233 px) · AI Models (3 px) · AI Providers (3 px) | [Pair](evidence/light/settings-file-manager-pair.png) · [Overlay](evidence/light/settings-file-manager-overlay.png) · [Geometry](evidence/light/settings-file-manager.tsv) |
| light | settings-recently-deleted | 9.7% | 3 / 12 / 13 / 3 | 47.8% | Recently Deleted (496 px) · AI Models (3 px) · AI Providers (3 px) | [Pair](evidence/light/settings-recently-deleted-pair.png) · [Overlay](evidence/light/settings-recently-deleted-overlay.png) · [Geometry](evidence/light/settings-recently-deleted.tsv) |
| light | settings-shortcut-keys | 2.7% | 3 / 14 / 72 / 24 | 43.3% | Shortcut Keys (1259 px) · File Actions (6 px) · Files (6 px) | [Pair](evidence/light/settings-shortcut-keys-pair.png) · [Overlay](evidence/light/settings-shortcut-keys-overlay.png) · [Geometry](evidence/light/settings-shortcut-keys.tsv) |
| light | settings-about | 8.1% | 3 / 14 / 16 / 4 | 46.0% | About (262 px) · Take the Tour (14 px) · Icon Credits (7 px) | [Pair](evidence/light/settings-about-pair.png) · [Overlay](evidence/light/settings-about-overlay.png) · [Geometry](evidence/light/settings-about.tsv) |
| light | rename | 9.1% | 1 / 5 / 5 / 0 | 39.5% | Rename (60 px) · Name (60 px) · Cancel (51 px) | [Pair](evidence/light/rename-pair.png) · [Overlay](evidence/light/rename-overlay.png) · [Geometry](evidence/light/rename.tsv) |
| light | new-folder | 9.1% | 1 / 5 / 5 / 0 | 39.7% | Cancel (60 px) · New Folder (60 px) · Name (60 px) | [Pair](evidence/light/new-folder-pair.png) · [Overlay](evidence/light/new-folder-overlay.png) · [Geometry](evidence/light/new-folder.tsv) |
| light | delete | 11.1% | 1 / 3 / 5 / 0 | 46.8% | Delete Archives? (60 px) · Cancel (42 px) · Delete Folder (27 px) | [Pair](evidence/light/delete-pair.png) · [Overlay](evidence/light/delete-overlay.png) · [Geometry](evidence/light/delete.tsv) |
| light | go-to-folder | 6.7% | 1 / 4 / 6 / 4 | 73.9% | Go to Folder (880 px) · Folder or file path (25 px) · Completions (20 px) | [Pair](evidence/light/go-to-folder-pair.png) · [Overlay](evidence/light/go-to-folder-overlay.png) · [Geometry](evidence/light/go-to-folder.tsv) |
| light | context-menu | 2.6% | 6 / 46 / 130 / 45 | 69.4% | Compress “Meeting Notes.txt” (231 px) · Copy File Path (231 px) · Copy “Meeting Notes.txt” (231 px) | [Pair](evidence/light/context-menu-pair.png) · [Overlay](evidence/light/context-menu-overlay.png) · [Geometry](evidence/light/context-menu.tsv) |
| light | action-menu | 5.3% | 9 / 39 / 85 / 38 | 83.5% | Sort the Quarterly Research Notes by Date and Topic — Research Atlas (142 px) · Review the Field Notes and Prepare a Long Summary for the Planning Meeting — Research Atlas (140 px) · Update Pi (132 px) | [Pair](evidence/light/action-menu-pair.png) · [Overlay](evidence/light/action-menu-overlay.png) · [Geometry](evidence/light/action-menu.tsv) |
| light | search | 3.7% | 5 / 34 / 63 / 34 | 81.2% | Search Project Notes (631 px) · Update Pi (132 px) · Connect This Folder (131 px) | [Pair](evidence/light/search-pair.png) · [Overlay](evidence/light/search-overlay.png) · [Geometry](evidence/light/search.tsv) |
| light | agent-popover | 1.6% | 3 / 59 / 93 / 38 | 57.3% | Folder Tabs (1032 px) · Runs on Pi (514 px) · Chats (512 px) | [Pair](evidence/light/agent-popover-pair.png) · [Overlay](evidence/light/agent-popover-overlay.png) · [Geometry](evidence/light/agent-popover.tsv) |
| light | trash | 4.2% | 5 / 31 / 61 / 22 | 89.9% | Update Pi (132 px) · Trash (109 px) · Draft Follow-up Questions for the Field Research Interviews — Field Studies (84 px) | [Pair](evidence/light/trash-pair.png) · [Overlay](evidence/light/trash-overlay.png) · [Geometry](evidence/light/trash.tsv) |
| light | recents | 3.8% | 5 / 29 / 70 / 29 | 88.8% | Draft Follow-up Questions for the Field Research Interviews — Field Studies (142 px) · Compare the North and South Field Studies Before the Workshop — Field Studies (140 px) · Sort the Quarterly Research Notes by Date and Topic — Research Atlas (138 px) | [Pair](evidence/light/recents-pair.png) · [Overlay](evidence/light/recents-overlay.png) · [Geometry](evidence/light/recents.tsv) |
| light | tour | 0.6% | 1 / 3 / 170 / 2 | 40.3% | AmpleFile (39 px) · Start Tour (35 px) · Skip (33 px) | [Pair](evidence/light/tour-pair.png) · [Overlay](evidence/light/tour-overlay.png) · [Geometry](evidence/light/tour.tsv) |

## The 30 largest paired geometry differences

Deltas are Rust minus 0.4.1 in pixels. Rank is the largest absolute x, y, width or height delta. The Go to Folder dialog role spans the full overlay in 0.4.1 and the inner sheet in Rust. Its delta describes the accessibility extents.

| Theme | State | Role | Name | Δ x | Δ y | Δ width | Δ height | Max |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| dark | settings-shortcut-keys | scroll pane | Shortcut Keys | -24 | -6 | 58 | -1259 | 1259 |
| light | settings-shortcut-keys | scroll pane | Shortcut Keys | -24 | -6 | 58 | -1259 | 1259 |
| dark | folder-tabs | page tab list | Folder Tabs | -233 | -58 | 1032 | -1 | 1032 |
| dark | agent-popover | page tab list | Folder Tabs | -233 | -58 | 1032 | -1 | 1032 |
| light | folder-tabs | page tab list | Folder Tabs | -233 | -58 | 1032 | -1 | 1032 |
| light | agent-popover | page tab list | Folder Tabs | -233 | -58 | 1032 | -1 | 1032 |
| dark | go-to-folder | dialog | Go to Folder | 440 | 72 | -880 | -726 | 880 |
| light | go-to-folder | dialog | Go to Folder | 440 | 72 | -880 | -726 | 880 |
| dark | settings-appearance | scroll pane | Appearance | -24 | -6 | 58 | -757 | 757 |
| light | settings-appearance | scroll pane | Appearance | -24 | -6 | 58 | -757 | 757 |
| dark | search | entry | Search Project Notes | -590 | 49 | 631 | -6 | 631 |
| light | search | entry | Search Project Notes | -590 | 49 | 631 | -6 | 631 |
| dark | customize | toggle button | Use Beach Icon | -534 | 29 | -7 | -6 | 534 |
| light | customize | toggle button | Use Beach Icon | -534 | 29 | -7 | -6 | 534 |
| dark | settings-ai-providers | heading | Image Providers | 0 | 49 | 531 | 5 | 531 |
| light | settings-ai-providers | heading | Image Providers | 0 | 49 | 531 | 5 | 531 |
| dark | agent-popover | image | Runs on Pi | -514 | 125 | 0 | -1 | 514 |
| light | agent-popover | image | Runs on Pi | -514 | 125 | 0 | -1 | 514 |
| dark | agent-popover | button | Chats | -512 | 125 | -3 | -2 | 512 |
| dark | agent-popover | button | New Chat | -512 | 125 | -3 | -2 | 512 |
| light | agent-popover | button | Chats | -512 | 125 | -3 | -2 | 512 |
| light | agent-popover | button | New Chat | -512 | 125 | -3 | -2 | 512 |
| dark | agent-popover | frame | AmpleFile Agent | -508 | 124 | 0 | 0 | 508 |
| dark | agent-popover | heading | New Chat | -508 | 122 | -5 | 4 | 508 |
| light | agent-popover | frame | AmpleFile Agent | -508 | 124 | 0 | 0 | 508 |
| light | agent-popover | heading | New Chat | -508 | 122 | -5 | 4 | 508 |
| dark | settings-computer-control | scroll pane | Computer Control | -24 | -6 | 58 | 496 | 496 |
| dark | settings-recently-deleted | scroll pane | Recently Deleted | -24 | -6 | 58 | 496 | 496 |
| light | settings-computer-control | scroll pane | Computer Control | -24 | -6 | 58 | 496 | 496 |
| light | settings-recently-deleted | scroll pane | Recently Deleted | -24 | -6 | 58 | 496 | 496 |

## Capture retries

- Recaptured both dark Folder Tabs frames together after the release added Working to the Research Atlas sidebar accessible name while its Worker waited for an answer. The driver now recognizes that name.

## Controls raised in the visual review

Boxes are x, y, width, height in root pixels.

| Theme | State | Control | 0.4.1 box | Rust box |
| --- | --- | --- | --- | --- |
| dark | first-launch | AmpleFile | 542, 344, 356, 212 | 542, 366, 356, 208 |
| dark | first-launch | Start Tour | 793, 507, 85, 29 | 794, 525, 83, 28 |
| dark | sidebar | Update Pi | 10, 832, 207, 28 | 11, 826, 75, 19 |
| dark | sidebar | Add a Connected Folder | 195, 318, 20, 20 | 186, 350, 22, 26 |
| dark | sidebar | Add a Folder to the Sidebar | 195, 120, 20, 20 | 190, 133, 18, 18 |
| dark | folder-tabs | Project Notes | 236, 101, 177, 28 | 8, 44, 205, 26 |
| dark | folder-tabs | New Tab | 645, 102, 26, 26 | 426, 44, 26, 26 |
| dark | folder-tabs | Sidebar | 0, 40, 228, 860 | 0, 74, 228, 826 |
| dark | worker-chat | Review the Field Notes and Prepare a Long Summary for the Planning Meeting | 1167, 55, 241, 26 | 1167, 54, 494, 26 |
| dark | message-suggestions | Weekly Tidy-Up | 1138, 372, 285, 37 | 1137, 392, 287, 32 |
| dark | message-suggestions | Compare the north and south plots | 1133, 712, 295, 32 | 1131, 707, 299, 31 |
| light | first-launch | AmpleFile | 542, 344, 356, 212 | 542, 366, 356, 208 |
| light | first-launch | Start Tour | 793, 507, 85, 29 | 794, 525, 83, 28 |
| light | sidebar | Update Pi | 10, 832, 207, 28 | 11, 826, 75, 19 |
| light | sidebar | Add a Connected Folder | 195, 318, 20, 20 | 186, 350, 22, 26 |
| light | sidebar | Add a Folder to the Sidebar | 195, 120, 20, 20 | 190, 133, 18, 18 |
| light | folder-tabs | Project Notes | 236, 101, 177, 28 | 8, 44, 205, 26 |
| light | folder-tabs | New Tab | 645, 102, 26, 26 | 426, 44, 26, 26 |
| light | folder-tabs | Sidebar | 0, 40, 228, 860 | 0, 74, 228, 826 |
| light | worker-chat | Review the Field Notes and Prepare a Long Summary for the Planning Meeting | 1167, 55, 241, 26 | 1167, 54, 494, 26 |
| light | message-suggestions | Weekly Tidy-Up | 1138, 372, 285, 37 | 1137, 392, 287, 32 |
| light | message-suggestions | Compare the north and south plots | 1133, 712, 295, 32 | 1131, 707, 299, 31 |

**Tolerance violations on selected elements: 8072.**


## Suggestion cache on return to Info

- dark, release, written request at 357 ms.
- dark, rust, written request at 1235 ms, generic request at 887 ms alongside the generic Automation list.
- light, release, written request at 384 ms.
- light, rust, written request at 1053 ms, generic request at 555 ms alongside the generic Automation list.

[Suggestion-loading investigation](suggestions.md)

## Executables

- 0.4.1 executable SHA-256 `575c503ea13451a6c7f583edba9fe75fee7002c49eda3e40951a7608cdf86c20`
- Rust desktop SHA-256 `8c77cfc48140b84148c2e5dcca08005f717e5c17a22d2731c6bf7122dfcfaec3`
- 0.4.1 app.asar SHA-256 `3ac6b9818c3018c73af076ddaa8855fb3894c327293d3f2c878b7245f6143b27`
- Rust amplefile-engine SHA-256 `38feabdd35fc3ffaac6e4965276c1283f7d33de38924457b1b38c26d721bf675`
- Rust amplefile SHA-256 `14315b44cff6487b69e467940a46cf628ac2cf96ce97772c4aba61dba5f03811`
