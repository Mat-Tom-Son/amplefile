# Linux visual comparison

0.4.1 is on the left. Rust is on the right. Both main windows use 1440 × 900 root pixels at 96 DPI and 1× Text Size. The overlay marks pixel changes in pink over a muted 0.4.1 image.

Release source `a11465b3e98b`. Rust worktree `963c87a5e293`.

Match score = named on-screen AT-SPI pairs within tolerance divided by all named matched or one-sided rows. Pairing keeps controls within shared Sidebar and Path landmarks. A label without a name uses its AT-SPI Text. Anonymous boxes remain in the table. Font size is tested only when both nodes expose it. Pixel equality is exact RGB equality.

Compressed evidence masks local account names, paths that contain them, and mounted volume labels. Raw captures and scoring use the original pixels.

Tolerance is ±2 px position, ±2 px size and ±0 pt font size.

| Theme | State | Match | In / Out / 0.4.1 only / Rust only | Same pixels | Largest measured deltas | Evidence |
| --- | --- | ---: | ---: | ---: | --- | --- |
| dark | first-launch | 3.4% | 4 / 0 / 112 / 2 | 27.7% | — | [Pair](evidence/dark/first-launch-pair.png) · [Overlay](evidence/dark/first-launch-overlay.png) · [Geometry](evidence/dark/first-launch.tsv) |
| dark | list-selection | 33.8% | 68 / 14 / 90 / 29 | 74.7% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/dark/list-selection-pair.png) · [Overlay](evidence/dark/list-selection-overlay.png) · [Geometry](evidence/dark/list-selection.tsv) |
| dark | icons-selection | 33.6% | 46 / 12 / 57 / 22 | 80.1% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/dark/icons-selection-pair.png) · [Overlay](evidence/dark/icons-selection-overlay.png) · [Geometry](evidence/dark/icons-selection.tsv) |
| dark | sidebar | 35.8% | 58 / 11 / 67 / 26 | 74.2% | Action (44 px) · View (44 px) · Icons (44 px) | [Pair](evidence/dark/sidebar-pair.png) · [Overlay](evidence/dark/sidebar-overlay.png) · [Geometry](evidence/dark/sidebar.tsv) |
| dark | folder-tabs | 47.1% | 74 / 14 / 54 / 15 | 76.7% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/folder-tabs-pair.png) · [Overlay](evidence/dark/folder-tabs-overlay.png) · [Geometry](evidence/dark/folder-tabs.tsv) |
| dark | connected-folder-kind | 35.9% | 61 / 13 / 70 / 26 | 79.0% | Field Studies (131 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/connected-folder-kind-pair.png) · [Overlay](evidence/dark/connected-folder-kind-overlay.png) · [Geometry](evidence/dark/connected-folder-kind.tsv) |
| dark | info-file | 33.8% | 68 / 14 / 90 / 29 | 73.2% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/dark/info-file-pair.png) · [Overlay](evidence/dark/info-file-overlay.png) · [Geometry](evidence/dark/info-file.tsv) |
| dark | info-folder | 34.5% | 70 / 13 / 91 / 29 | 76.5% | Drafts (179 px) · View (44 px) · Icons (44 px) | [Pair](evidence/dark/info-folder-pair.png) · [Overlay](evidence/dark/info-folder-overlay.png) · [Geometry](evidence/dark/info-folder.tsv) |
| dark | info-connected | 46.4% | 70 / 12 / 54 / 15 | 79.0% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/info-connected-pair.png) · [Overlay](evidence/dark/info-connected-overlay.png) · [Geometry](evidence/dark/info-connected.tsv) |
| dark | info-standard | 40.9% | 47 / 12 / 42 / 14 | 81.1% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/dark/info-standard-pair.png) · [Overlay](evidence/dark/info-standard-overlay.png) · [Geometry](evidence/dark/info-standard.tsv) |
| dark | history | 42.5% | 62 / 13 / 55 / 16 | 79.9% | Action (44 px) · View (44 px) · Icons (44 px) | [Pair](evidence/dark/history-pair.png) · [Overlay](evidence/dark/history-overlay.png) · [Geometry](evidence/dark/history.tsv) |
| dark | customize | 31.2% | 29 / 34 / 28 / 2 | 48.0% | All (31 px) · Instructions (30 px) · Work (27 px) | [Pair](evidence/dark/customize-pair.png) · [Overlay](evidence/dark/customize-overlay.png) · [Geometry](evidence/dark/customize.tsv) |
| dark | worker-chat | 34.6% | 63 / 22 / 77 / 20 | 74.6% | Copy Message (83 px) · Copy Message (82 px) · Which plot should the next field visit prioritize? (47 px) | [Pair](evidence/dark/worker-chat-pair.png) · [Overlay](evidence/dark/worker-chat-overlay.png) · [Geometry](evidence/dark/worker-chat.tsv) |
| dark | worker-chat-media | 39.1% | 66 / 18 / 64 / 21 | 76.1% | Copy Message (190 px) · Copy Message (93 px) · Action (44 px) | [Pair](evidence/dark/worker-chat-media-pair.png) · [Overlay](evidence/dark/worker-chat-media-overlay.png) · [Geometry](evidence/dark/worker-chat-media.tsv) |
| dark | worker-chat-header | 39.0% | 62 / 19 / 60 / 18 | 77.0% | Copy Message (93 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/worker-chat-header-pair.png) · [Overlay](evidence/dark/worker-chat-header-overlay.png) · [Geometry](evidence/dark/worker-chat-header.tsv) |
| dark | message-suggestions | 46.4% | 70 / 12 / 54 / 15 | 79.0% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/message-suggestions-pair.png) · [Overlay](evidence/dark/message-suggestions-overlay.png) · [Geometry](evidence/dark/message-suggestions.tsv) |
| dark | model-picker | 40.0% | 68 / 13 / 66 / 23 | 75.0% | Field Notes Model (60 px) · Default (60 px) · Action (44 px) | [Pair](evidence/dark/model-picker-pair.png) · [Overlay](evidence/dark/model-picker-overlay.png) · [Geometry](evidence/dark/model-picker.tsv) |
| dark | context-control | 40.8% | 64 / 16 / 59 / 18 | 76.7% | Copy Message (93 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/context-control-pair.png) · [Overlay](evidence/dark/context-control-overlay.png) · [Geometry](evidence/dark/context-control.tsv) |
| dark | settings-appearance | 21.5% | 14 / 1 / 36 / 14 | 42.7% | Appearance (757 px) | [Pair](evidence/dark/settings-appearance-pair.png) · [Overlay](evidence/dark/settings-appearance-overlay.png) · [Geometry](evidence/dark/settings-appearance.tsv) |
| dark | settings-ai-providers | 17.5% | 14 / 3 / 48 / 15 | 41.7% | AI Agent Apps (542 px) · Image Providers (531 px) · AI Providers (119 px) | [Pair](evidence/dark/settings-ai-providers-pair.png) · [Overlay](evidence/dark/settings-ai-providers-overlay.png) · [Geometry](evidence/dark/settings-ai-providers.tsv) |
| dark | settings-ai-models | 23.3% | 14 / 2 / 37 / 7 | 43.9% | AI Models (161 px) · Open AI Providers (8 px) | [Pair](evidence/dark/settings-ai-models-pair.png) · [Overlay](evidence/dark/settings-ai-models-overlay.png) · [Geometry](evidence/dark/settings-ai-models.tsv) |
| dark | settings-computer-control | 53.6% | 15 / 1 / 9 / 3 | 47.4% | Computer Control (496 px) | [Pair](evidence/dark/settings-computer-control-pair.png) · [Overlay](evidence/dark/settings-computer-control-overlay.png) · [Geometry](evidence/dark/settings-computer-control.tsv) |
| dark | settings-search | 44.1% | 15 / 2 / 14 / 3 | 45.4% | Details (535 px) · Search (387 px) | [Pair](evidence/dark/settings-search-pair.png) · [Overlay](evidence/dark/settings-search-overlay.png) · [Geometry](evidence/dark/settings-search.tsv) |
| dark | settings-automations | 53.8% | 14 / 2 / 9 / 1 | 47.6% | Automations (481 px) · Limits (6 px) | [Pair](evidence/dark/settings-automations-pair.png) · [Overlay](evidence/dark/settings-automations-overlay.png) · [Geometry](evidence/dark/settings-automations.tsv) |
| dark | settings-command-line | 28.6% | 14 / 3 / 28 / 4 | 41.6% | Command Line (245 px) · Show Skill (73 px) · Copy Skill (48 px) | [Pair](evidence/dark/settings-command-line-pair.png) · [Overlay](evidence/dark/settings-command-line-overlay.png) · [Geometry](evidence/dark/settings-command-line.tsv) |
| dark | settings-file-manager | 25.0% | 14 / 1 / 27 / 14 | 43.6% | File Manager (233 px) | [Pair](evidence/dark/settings-file-manager-pair.png) · [Overlay](evidence/dark/settings-file-manager-overlay.png) · [Geometry](evidence/dark/settings-file-manager.tsv) |
| dark | settings-recently-deleted | 35.7% | 15 / 3 / 19 / 5 | 45.1% | Recently Deleted (451 px) · Retired Note.txt (26 px) · Save (3 px) | [Pair](evidence/dark/settings-recently-deleted-pair.png) · [Overlay](evidence/dark/settings-recently-deleted-overlay.png) · [Geometry](evidence/dark/settings-recently-deleted.tsv) |
| dark | settings-shortcut-keys | 12.4% | 14 / 3 / 72 / 24 | 43.4% | Shortcut Keys (1259 px) · File Actions (3 px) · Files (3 px) | [Pair](evidence/dark/settings-shortcut-keys-pair.png) · [Overlay](evidence/dark/settings-shortcut-keys-overlay.png) · [Geometry](evidence/dark/settings-shortcut-keys.tsv) |
| dark | settings-about | 40.5% | 15 / 2 / 16 / 4 | 47.0% | About (262 px) · Icon Credits (6 px) | [Pair](evidence/dark/settings-about-pair.png) · [Overlay](evidence/dark/settings-about-overlay.png) · [Geometry](evidence/dark/settings-about.tsv) |
| dark | rename | 63.6% | 7 / 0 / 4 / 0 | 41.8% | — | [Pair](evidence/dark/rename-pair.png) · [Overlay](evidence/dark/rename-overlay.png) · [Geometry](evidence/dark/rename.tsv) |
| dark | new-folder | 63.6% | 7 / 0 / 4 / 0 | 41.3% | — | [Pair](evidence/dark/new-folder-pair.png) · [Overlay](evidence/dark/new-folder-overlay.png) · [Geometry](evidence/dark/new-folder.tsv) |
| dark | new-connected-folder | 54.5% | 6 / 1 / 4 / 0 | 41.2% | New Connected Folder (3 px) | [Pair](evidence/dark/new-connected-folder-pair.png) · [Overlay](evidence/dark/new-connected-folder-overlay.png) · [Geometry](evidence/dark/new-connected-folder.tsv) |
| dark | delete | 50.0% | 5 / 0 / 4 / 1 | 46.5% | — | [Pair](evidence/dark/delete-pair.png) · [Overlay](evidence/dark/delete-overlay.png) · [Geometry](evidence/dark/delete.tsv) |
| dark | go-to-folder | 26.7% | 4 / 1 / 6 / 4 | 72.9% | Go to Folder (880 px) | [Pair](evidence/dark/go-to-folder-pair.png) · [Overlay](evidence/dark/go-to-folder-overlay.png) · [Geometry](evidence/dark/go-to-folder.tsv) |
| dark | copy-conflict | 25.0% | 5 / 2 / 13 / 0 | 48.7% | “Meeting Notes.txt” already exists in Drafts (223 px) · Keep Both (3 px) | [Pair](evidence/dark/copy-conflict-pair.png) · [Overlay](evidence/dark/copy-conflict-overlay.png) · [Geometry](evidence/dark/copy-conflict.tsv) |
| dark | move-conflict | 25.0% | 5 / 2 / 13 / 0 | 48.7% | “Meeting Notes.txt” already exists in Drafts (223 px) · Keep Both (3 px) | [Pair](evidence/dark/move-conflict-pair.png) · [Overlay](evidence/dark/move-conflict-overlay.png) · [Geometry](evidence/dark/move-conflict.tsv) |
| dark | connect-ai | 23.5% | 8 / 0 / 23 / 3 | 43.2% | — | [Pair](evidence/dark/connect-ai-pair.png) · [Overlay](evidence/dark/connect-ai-overlay.png) · [Geometry](evidence/dark/connect-ai.tsv) |
| dark | recently-deleted-confirmation | 50.0% | 5 / 0 / 4 / 1 | 4.7% | — | [Pair](evidence/dark/recently-deleted-confirmation-pair.png) · [Overlay](evidence/dark/recently-deleted-confirmation-overlay.png) · [Geometry](evidence/dark/recently-deleted-confirmation.tsv) |
| dark | context-menu | 31.6% | 67 / 22 / 90 / 33 | 71.3% | Meeting Notes.txt (109 px) · View (44 px) · Icons (44 px) | [Pair](evidence/dark/context-menu-pair.png) · [Overlay](evidence/dark/context-menu-overlay.png) · [Geometry](evidence/dark/context-menu.tsv) |
| dark | action-menu | 34.9% | 58 / 14 / 67 / 27 | 72.5% | Action (44 px) · Customize Connected Folder (44 px) · Disconnect… (44 px) | [Pair](evidence/dark/action-menu-pair.png) · [Overlay](evidence/dark/action-menu-overlay.png) · [Geometry](evidence/dark/action-menu.tsv) |
| dark | folder-menu | 41.8% | 77 / 12 / 74 / 21 | 75.4% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/dark/folder-menu-pair.png) · [Overlay](evidence/dark/folder-menu-overlay.png) · [Geometry](evidence/dark/folder-menu.tsv) |
| dark | drive-menu | 40.9% | 74 / 12 / 74 / 21 | 74.5% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/dark/drive-menu-pair.png) · [Overlay](evidence/dark/drive-menu-overlay.png) · [Geometry](evidence/dark/drive-menu.tsv) |
| dark | chat-menu | 42.0% | 63 / 14 / 55 / 18 | 78.9% | Action (44 px) · View (44 px) · Icons (44 px) | [Pair](evidence/dark/chat-menu-pair.png) · [Overlay](evidence/dark/chat-menu-overlay.png) · [Geometry](evidence/dark/chat-menu.tsv) |
| dark | path-completions | 36.4% | 4 / 1 / 4 / 2 | 73.2% | Go to Folder (880 px) | [Pair](evidence/dark/path-completions-pair.png) · [Overlay](evidence/dark/path-completions-overlay.png) · [Geometry](evidence/dark/path-completions.tsv) |
| dark | notice | 34.0% | 69 / 13 / 90 / 31 | 74.1% | Meeting Notes.txt (109 px) · View (44 px) · Icons (44 px) | [Pair](evidence/dark/notice-pair.png) · [Overlay](evidence/dark/notice-overlay.png) · [Geometry](evidence/dark/notice.tsv) |
| dark | tooltip | 42.2% | 62 / 13 / 56 / 16 | 79.8% | Action (44 px) · View (44 px) · Icons (44 px) | [Pair](evidence/dark/tooltip-pair.png) · [Overlay](evidence/dark/tooltip-overlay.png) · [Geometry](evidence/dark/tooltip.tsv) |
| dark | search | 33.6% | 39 / 10 / 51 / 16 | 81.3% | Connect This Folder (21 px) · Minimize (14 px) · Restore (12 px) | [Pair](evidence/dark/search-pair.png) · [Overlay](evidence/dark/search-overlay.png) · [Geometry](evidence/dark/search.tsv) |
| dark | best-matches | 20.7% | 40 / 11 / 106 / 36 | 68.7% | Connected Folder (247 px) · Match (247 px) · Name (247 px) | [Pair](evidence/dark/best-matches-pair.png) · [Overlay](evidence/dark/best-matches-overlay.png) · [Geometry](evidence/dark/best-matches.tsv) |
| dark | agent-popover | 47.9% | 81 / 14 / 58 / 16 | 77.9% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/agent-popover-pair.png) · [Overlay](evidence/dark/agent-popover-overlay.png) · [Geometry](evidence/dark/agent-popover.tsv) |
| dark | agent-model-picker | 45.5% | 81 / 17 / 62 / 18 | 73.2% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/agent-model-picker-pair.png) · [Overlay](evidence/dark/agent-model-picker-overlay.png) · [Geometry](evidence/dark/agent-model-picker.tsv) |
| dark | trash | 35.5% | 39 / 7 / 49 / 15 | 82.8% | Trash (107 px) · Minimize (14 px) · Restore (12 px) | [Pair](evidence/dark/trash-pair.png) · [Overlay](evidence/dark/trash-overlay.png) · [Geometry](evidence/dark/trash.tsv) |
| dark | recents | 33.6% | 40 / 13 / 49 / 17 | 81.2% | Recents (45 px) · Field notes.txt (27 px) · Old map.txt (25 px) | [Pair](evidence/dark/recents-pair.png) · [Overlay](evidence/dark/recents-overlay.png) · [Geometry](evidence/dark/recents.tsv) |
| dark | preview | 35.6% | 73 / 13 / 91 / 28 | 64.0% | Meeting Notes.txt (109 px) · View (44 px) · Icons (44 px) | [Pair](evidence/dark/preview-pair.png) · [Overlay](evidence/dark/preview-overlay.png) · [Geometry](evidence/dark/preview.tsv) |
| dark | tour | 2.3% | 4 / 0 / 168 / 2 | 27.9% | — | [Pair](evidence/dark/tour-pair.png) · [Overlay](evidence/dark/tour-overlay.png) · [Geometry](evidence/dark/tour.tsv) |
| dark | tour-intro | 2.3% | 4 / 0 / 168 / 2 | 27.7% | — | [Pair](evidence/dark/tour-intro-pair.png) · [Overlay](evidence/dark/tour-intro-overlay.png) · [Geometry](evidence/dark/tour-intro.tsv) |
| dark | tour-model | 1.1% | 2 / 2 / 171 / 13 | 21.6% | Update Pi (1302 px) · AI Agent Apps (3 px) | [Pair](evidence/dark/tour-model-pair.png) · [Overlay](evidence/dark/tour-model-overlay.png) · [Geometry](evidence/dark/tour-model.tsv) |
| dark | toolbar-search | 33.0% | 59 / 21 / 75 / 24 | 75.5% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/dark/toolbar-search-pair.png) · [Overlay](evidence/dark/toolbar-search-overlay.png) · [Geometry](evidence/dark/toolbar-search.tsv) |
| dark | toolbar-search-focused | 33.0% | 59 / 21 / 75 / 24 | 75.4% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/dark/toolbar-search-focused-pair.png) · [Overlay](evidence/dark/toolbar-search-focused-overlay.png) · [Geometry](evidence/dark/toolbar-search-focused.tsv) |
| dark | toolbar-search-query | 22.2% | 26 / 19 / 52 / 20 | 81.2% | Actions for Compare the North and South Field Studies Before the Workshop in Field Studies (27 px) · Actions for Draft Follow-up Questions for the Field Research Interviews in Field Studies (27 px) · Actions for Review the Field Notes and Prepare a Long Summary for the Planning Meeting in Research Atlas (27 px) | [Pair](evidence/dark/toolbar-search-query-pair.png) · [Overlay](evidence/dark/toolbar-search-query-overlay.png) · [Geometry](evidence/dark/toolbar-search-query.tsv) |
| dark | file-table | 27.7% | 56 / 24 / 91 / 31 | 76.3% | Field Budget.xlsx (115 px) · View (44 px) · Icons (44 px) | [Pair](evidence/dark/file-table-pair.png) · [Overlay](evidence/dark/file-table-overlay.png) · [Geometry](evidence/dark/file-table.tsv) |
| dark | custom-color | 31.2% | 29 / 34 / 28 / 2 | 48.3% | All (31 px) · Instructions (30 px) · Work (27 px) | [Pair](evidence/dark/custom-color-pair.png) · [Overlay](evidence/dark/custom-color-overlay.png) · [Geometry](evidence/dark/custom-color.tsv) |
| dark | custom-color-open | 29.0% | 29 / 34 / 35 / 2 | 42.6% | All (31 px) · Instructions (30 px) · Work (27 px) | [Pair](evidence/dark/custom-color-open-pair.png) · [Overlay](evidence/dark/custom-color-open-overlay.png) · [Geometry](evidence/dark/custom-color-open.tsv) |
| dark | older-chat | 40.5% | 62 / 16 / 58 / 17 | 78.6% | Copy Message (93 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/older-chat-pair.png) · [Overlay](evidence/dark/older-chat-overlay.png) · [Geometry](evidence/dark/older-chat.tsv) |
| dark | older-chat-steps | 39.0% | 62 / 18 / 61 / 18 | 78.5% | Copy Message (93 px) · Action (44 px) · View (44 px) | [Pair](evidence/dark/older-chat-steps-pair.png) · [Overlay](evidence/dark/older-chat-steps-overlay.png) · [Geometry](evidence/dark/older-chat-steps.tsv) |
| light | first-launch | 3.4% | 4 / 0 / 112 / 2 | 54.4% | — | [Pair](evidence/light/first-launch-pair.png) · [Overlay](evidence/light/first-launch-overlay.png) · [Geometry](evidence/light/first-launch.tsv) |
| light | list-selection | 33.8% | 68 / 14 / 90 / 29 | 92.7% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/light/list-selection-pair.png) · [Overlay](evidence/light/list-selection-overlay.png) · [Geometry](evidence/light/list-selection.tsv) |
| light | icons-selection | 33.6% | 46 / 12 / 57 / 22 | 93.8% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/light/icons-selection-pair.png) · [Overlay](evidence/light/icons-selection-overlay.png) · [Geometry](evidence/light/icons-selection.tsv) |
| light | sidebar | 35.8% | 58 / 11 / 67 / 26 | 88.7% | Action (44 px) · View (44 px) · Icons (44 px) | [Pair](evidence/light/sidebar-pair.png) · [Overlay](evidence/light/sidebar-overlay.png) · [Geometry](evidence/light/sidebar.tsv) |
| light | folder-tabs | 47.1% | 74 / 14 / 54 / 15 | 93.7% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/folder-tabs-pair.png) · [Overlay](evidence/light/folder-tabs-overlay.png) · [Geometry](evidence/light/folder-tabs.tsv) |
| light | connected-folder-kind | 35.9% | 61 / 13 / 70 / 26 | 94.1% | Field Studies (131 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/connected-folder-kind-pair.png) · [Overlay](evidence/light/connected-folder-kind-overlay.png) · [Geometry](evidence/light/connected-folder-kind.tsv) |
| light | info-file | 33.8% | 68 / 14 / 90 / 29 | 92.7% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/light/info-file-pair.png) · [Overlay](evidence/light/info-file-overlay.png) · [Geometry](evidence/light/info-file.tsv) |
| light | info-folder | 34.5% | 70 / 13 / 91 / 29 | 93.0% | Drafts (179 px) · View (44 px) · Icons (44 px) | [Pair](evidence/light/info-folder-pair.png) · [Overlay](evidence/light/info-folder-overlay.png) · [Geometry](evidence/light/info-folder.tsv) |
| light | info-connected | 46.4% | 70 / 12 / 54 / 15 | 94.1% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/info-connected-pair.png) · [Overlay](evidence/light/info-connected-overlay.png) · [Geometry](evidence/light/info-connected.tsv) |
| light | info-standard | 40.9% | 47 / 12 / 42 / 14 | 94.6% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/light/info-standard-pair.png) · [Overlay](evidence/light/info-standard-overlay.png) · [Geometry](evidence/light/info-standard.tsv) |
| light | history | 42.5% | 62 / 13 / 55 / 16 | 95.0% | Action (44 px) · View (44 px) · Icons (44 px) | [Pair](evidence/light/history-pair.png) · [Overlay](evidence/light/history-overlay.png) · [Geometry](evidence/light/history.tsv) |
| light | customize | 31.2% | 29 / 34 / 28 / 2 | 41.6% | All (31 px) · Instructions (30 px) · Work (27 px) | [Pair](evidence/light/customize-pair.png) · [Overlay](evidence/light/customize-overlay.png) · [Geometry](evidence/light/customize.tsv) |
| light | worker-chat | 34.6% | 63 / 22 / 77 / 20 | 90.1% | Copy Message (83 px) · Copy Message (82 px) · Which plot should the next field visit prioritize? (47 px) | [Pair](evidence/light/worker-chat-pair.png) · [Overlay](evidence/light/worker-chat-overlay.png) · [Geometry](evidence/light/worker-chat.tsv) |
| light | worker-chat-media | 39.1% | 66 / 18 / 64 / 21 | 93.0% | Copy Message (190 px) · Copy Message (93 px) · Action (44 px) | [Pair](evidence/light/worker-chat-media-pair.png) · [Overlay](evidence/light/worker-chat-media-overlay.png) · [Geometry](evidence/light/worker-chat-media.tsv) |
| light | worker-chat-header | 39.0% | 62 / 19 / 60 / 18 | 88.9% | Copy Message (93 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/worker-chat-header-pair.png) · [Overlay](evidence/light/worker-chat-header-overlay.png) · [Geometry](evidence/light/worker-chat-header.tsv) |
| light | message-suggestions | 46.4% | 70 / 12 / 54 / 15 | 94.1% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/message-suggestions-pair.png) · [Overlay](evidence/light/message-suggestions-overlay.png) · [Geometry](evidence/light/message-suggestions.tsv) |
| light | model-picker | 40.0% | 68 / 13 / 66 / 23 | 89.4% | Field Notes Model (60 px) · Default (60 px) · Action (44 px) | [Pair](evidence/light/model-picker-pair.png) · [Overlay](evidence/light/model-picker-overlay.png) · [Geometry](evidence/light/model-picker.tsv) |
| light | context-control | 40.8% | 64 / 16 / 59 / 18 | 91.1% | Copy Message (93 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/context-control-pair.png) · [Overlay](evidence/light/context-control-overlay.png) · [Geometry](evidence/light/context-control.tsv) |
| light | settings-appearance | 21.5% | 14 / 1 / 36 / 14 | 43.1% | Appearance (757 px) | [Pair](evidence/light/settings-appearance-pair.png) · [Overlay](evidence/light/settings-appearance-overlay.png) · [Geometry](evidence/light/settings-appearance.tsv) |
| light | settings-ai-providers | 17.5% | 14 / 3 / 48 / 15 | 41.9% | AI Agent Apps (542 px) · Image Providers (531 px) · AI Providers (119 px) | [Pair](evidence/light/settings-ai-providers-pair.png) · [Overlay](evidence/light/settings-ai-providers-overlay.png) · [Geometry](evidence/light/settings-ai-providers.tsv) |
| light | settings-ai-models | 23.3% | 14 / 2 / 37 / 7 | 44.7% | AI Models (161 px) · Open AI Providers (8 px) | [Pair](evidence/light/settings-ai-models-pair.png) · [Overlay](evidence/light/settings-ai-models-overlay.png) · [Geometry](evidence/light/settings-ai-models.tsv) |
| light | settings-computer-control | 53.6% | 15 / 1 / 9 / 3 | 47.1% | Computer Control (496 px) | [Pair](evidence/light/settings-computer-control-pair.png) · [Overlay](evidence/light/settings-computer-control-overlay.png) · [Geometry](evidence/light/settings-computer-control.tsv) |
| light | settings-search | 44.1% | 15 / 2 / 14 / 3 | 45.2% | Details (535 px) · Search (387 px) | [Pair](evidence/light/settings-search-pair.png) · [Overlay](evidence/light/settings-search-overlay.png) · [Geometry](evidence/light/settings-search.tsv) |
| light | settings-automations | 53.8% | 14 / 2 / 9 / 1 | 47.4% | Automations (481 px) · Limits (6 px) | [Pair](evidence/light/settings-automations-pair.png) · [Overlay](evidence/light/settings-automations-overlay.png) · [Geometry](evidence/light/settings-automations.tsv) |
| light | settings-command-line | 28.6% | 14 / 3 / 28 / 4 | 41.7% | Command Line (245 px) · Show Skill (73 px) · Copy Skill (48 px) | [Pair](evidence/light/settings-command-line-pair.png) · [Overlay](evidence/light/settings-command-line-overlay.png) · [Geometry](evidence/light/settings-command-line.tsv) |
| light | settings-file-manager | 25.0% | 14 / 1 / 27 / 14 | 43.4% | File Manager (233 px) | [Pair](evidence/light/settings-file-manager-pair.png) · [Overlay](evidence/light/settings-file-manager-overlay.png) · [Geometry](evidence/light/settings-file-manager.tsv) |
| light | settings-recently-deleted | 35.7% | 15 / 3 / 19 / 5 | 45.3% | Recently Deleted (451 px) · Retired Note.txt (26 px) · Save (3 px) | [Pair](evidence/light/settings-recently-deleted-pair.png) · [Overlay](evidence/light/settings-recently-deleted-overlay.png) · [Geometry](evidence/light/settings-recently-deleted.tsv) |
| light | settings-shortcut-keys | 12.4% | 14 / 3 / 72 / 24 | 43.1% | Shortcut Keys (1259 px) · File Actions (3 px) · Files (3 px) | [Pair](evidence/light/settings-shortcut-keys-pair.png) · [Overlay](evidence/light/settings-shortcut-keys-overlay.png) · [Geometry](evidence/light/settings-shortcut-keys.tsv) |
| light | settings-about | 40.5% | 15 / 2 / 16 / 4 | 46.8% | About (262 px) · Icon Credits (6 px) | [Pair](evidence/light/settings-about-pair.png) · [Overlay](evidence/light/settings-about-overlay.png) · [Geometry](evidence/light/settings-about.tsv) |
| light | rename | 63.6% | 7 / 0 / 4 / 0 | 44.0% | — | [Pair](evidence/light/rename-pair.png) · [Overlay](evidence/light/rename-overlay.png) · [Geometry](evidence/light/rename.tsv) |
| light | new-folder | 63.6% | 7 / 0 / 4 / 0 | 40.5% | — | [Pair](evidence/light/new-folder-pair.png) · [Overlay](evidence/light/new-folder-overlay.png) · [Geometry](evidence/light/new-folder.tsv) |
| light | new-connected-folder | 54.5% | 6 / 1 / 4 / 0 | 40.2% | New Connected Folder (3 px) | [Pair](evidence/light/new-connected-folder-pair.png) · [Overlay](evidence/light/new-connected-folder-overlay.png) · [Geometry](evidence/light/new-connected-folder.tsv) |
| light | delete | 50.0% | 5 / 0 / 4 / 1 | 46.7% | — | [Pair](evidence/light/delete-pair.png) · [Overlay](evidence/light/delete-overlay.png) · [Geometry](evidence/light/delete.tsv) |
| light | go-to-folder | 26.7% | 4 / 1 / 6 / 4 | 87.2% | Go to Folder (880 px) | [Pair](evidence/light/go-to-folder-pair.png) · [Overlay](evidence/light/go-to-folder-overlay.png) · [Geometry](evidence/light/go-to-folder.tsv) |
| light | copy-conflict | 25.0% | 5 / 2 / 13 / 0 | 50.8% | “Meeting Notes.txt” already exists in Drafts (223 px) · Keep Both (3 px) | [Pair](evidence/light/copy-conflict-pair.png) · [Overlay](evidence/light/copy-conflict-overlay.png) · [Geometry](evidence/light/copy-conflict.tsv) |
| light | move-conflict | 25.0% | 5 / 2 / 13 / 0 | 50.8% | “Meeting Notes.txt” already exists in Drafts (223 px) · Keep Both (3 px) | [Pair](evidence/light/move-conflict-pair.png) · [Overlay](evidence/light/move-conflict-overlay.png) · [Geometry](evidence/light/move-conflict.tsv) |
| light | connect-ai | 23.5% | 8 / 0 / 23 / 3 | 42.4% | — | [Pair](evidence/light/connect-ai-pair.png) · [Overlay](evidence/light/connect-ai-overlay.png) · [Geometry](evidence/light/connect-ai.tsv) |
| light | recently-deleted-confirmation | 50.0% | 5 / 0 / 4 / 1 | 9.0% | — | [Pair](evidence/light/recently-deleted-confirmation-pair.png) · [Overlay](evidence/light/recently-deleted-confirmation-overlay.png) · [Geometry](evidence/light/recently-deleted-confirmation.tsv) |
| light | context-menu | 31.6% | 67 / 22 / 90 / 33 | 85.7% | Meeting Notes.txt (109 px) · View (44 px) · Icons (44 px) | [Pair](evidence/light/context-menu-pair.png) · [Overlay](evidence/light/context-menu-overlay.png) · [Geometry](evidence/light/context-menu.tsv) |
| light | action-menu | 34.9% | 58 / 14 / 67 / 27 | 85.2% | Action (44 px) · Customize Connected Folder (44 px) · Disconnect… (44 px) | [Pair](evidence/light/action-menu-pair.png) · [Overlay](evidence/light/action-menu-overlay.png) · [Geometry](evidence/light/action-menu.tsv) |
| light | folder-menu | 41.8% | 77 / 12 / 74 / 21 | 88.7% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/light/folder-menu-pair.png) · [Overlay](evidence/light/folder-menu-overlay.png) · [Geometry](evidence/light/folder-menu.tsv) |
| light | drive-menu | 40.9% | 74 / 12 / 74 / 21 | 89.0% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/light/drive-menu-pair.png) · [Overlay](evidence/light/drive-menu-overlay.png) · [Geometry](evidence/light/drive-menu.tsv) |
| light | chat-menu | 42.0% | 63 / 14 / 55 / 18 | 90.3% | Action (44 px) · View (44 px) · Icons (44 px) | [Pair](evidence/light/chat-menu-pair.png) · [Overlay](evidence/light/chat-menu-overlay.png) · [Geometry](evidence/light/chat-menu.tsv) |
| light | path-completions | 36.4% | 4 / 1 / 4 / 2 | 87.8% | Go to Folder (880 px) | [Pair](evidence/light/path-completions-pair.png) · [Overlay](evidence/light/path-completions-overlay.png) · [Geometry](evidence/light/path-completions.tsv) |
| light | notice | 34.0% | 69 / 13 / 90 / 31 | 90.6% | Meeting Notes.txt (109 px) · View (44 px) · Icons (44 px) | [Pair](evidence/light/notice-pair.png) · [Overlay](evidence/light/notice-overlay.png) · [Geometry](evidence/light/notice.tsv) |
| light | tooltip | 42.2% | 62 / 13 / 56 / 16 | 94.9% | Action (44 px) · View (44 px) · Icons (44 px) | [Pair](evidence/light/tooltip-pair.png) · [Overlay](evidence/light/tooltip-overlay.png) · [Geometry](evidence/light/tooltip.tsv) |
| light | search | 33.6% | 39 / 10 / 51 / 16 | 94.9% | Connect This Folder (21 px) · Minimize (14 px) · Restore (12 px) | [Pair](evidence/light/search-pair.png) · [Overlay](evidence/light/search-overlay.png) · [Geometry](evidence/light/search.tsv) |
| light | best-matches | 20.7% | 40 / 11 / 106 / 36 | 82.0% | Connected Folder (247 px) · Match (247 px) · Name (247 px) | [Pair](evidence/light/best-matches-pair.png) · [Overlay](evidence/light/best-matches-overlay.png) · [Geometry](evidence/light/best-matches.tsv) |
| light | agent-popover | 47.9% | 81 / 14 / 58 / 16 | 94.6% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/agent-popover-pair.png) · [Overlay](evidence/light/agent-popover-overlay.png) · [Geometry](evidence/light/agent-popover.tsv) |
| light | agent-model-picker | 45.5% | 81 / 17 / 62 / 18 | 87.9% | Weekly Tidy-Up (118 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/agent-model-picker-pair.png) · [Overlay](evidence/light/agent-model-picker-overlay.png) · [Geometry](evidence/light/agent-model-picker.tsv) |
| light | trash | 35.5% | 39 / 7 / 49 / 15 | 96.2% | Trash (107 px) · Minimize (14 px) · Restore (12 px) | [Pair](evidence/light/trash-pair.png) · [Overlay](evidence/light/trash-overlay.png) · [Geometry](evidence/light/trash.tsv) |
| light | recents | 33.6% | 40 / 13 / 49 / 17 | 96.1% | Recents (45 px) · Field notes.txt (27 px) · Old map.txt (25 px) | [Pair](evidence/light/recents-pair.png) · [Overlay](evidence/light/recents-overlay.png) · [Geometry](evidence/light/recents.tsv) |
| light | preview | 35.6% | 73 / 13 / 91 / 28 | 64.2% | Meeting Notes.txt (109 px) · View (44 px) · Icons (44 px) | [Pair](evidence/light/preview-pair.png) · [Overlay](evidence/light/preview-overlay.png) · [Geometry](evidence/light/preview.tsv) |
| light | tour | 2.3% | 4 / 0 / 168 / 2 | 50.7% | — | [Pair](evidence/light/tour-pair.png) · [Overlay](evidence/light/tour-overlay.png) · [Geometry](evidence/light/tour.tsv) |
| light | tour-intro | 2.3% | 4 / 0 / 168 / 2 | 50.6% | — | [Pair](evidence/light/tour-intro-pair.png) · [Overlay](evidence/light/tour-intro-overlay.png) · [Geometry](evidence/light/tour-intro.tsv) |
| light | tour-model | 1.1% | 2 / 2 / 171 / 13 | 63.0% | Update Pi (1302 px) · AI Agent Apps (3 px) | [Pair](evidence/light/tour-model-pair.png) · [Overlay](evidence/light/tour-model-overlay.png) · [Geometry](evidence/light/tour-model.tsv) |
| light | toolbar-search | 33.0% | 59 / 21 / 75 / 24 | 93.2% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/light/toolbar-search-pair.png) · [Overlay](evidence/light/toolbar-search-overlay.png) · [Geometry](evidence/light/toolbar-search.tsv) |
| light | toolbar-search-focused | 33.0% | 59 / 21 / 75 / 24 | 93.1% | View (44 px) · Icons (44 px) · List (44 px) | [Pair](evidence/light/toolbar-search-focused-pair.png) · [Overlay](evidence/light/toolbar-search-focused-overlay.png) · [Geometry](evidence/light/toolbar-search-focused.tsv) |
| light | toolbar-search-query | 22.2% | 26 / 19 / 52 / 20 | 94.6% | Actions for Compare the North and South Field Studies Before the Workshop in Field Studies (27 px) · Actions for Draft Follow-up Questions for the Field Research Interviews in Field Studies (27 px) · Actions for Review the Field Notes and Prepare a Long Summary for the Planning Meeting in Research Atlas (27 px) | [Pair](evidence/light/toolbar-search-query-pair.png) · [Overlay](evidence/light/toolbar-search-query-overlay.png) · [Geometry](evidence/light/toolbar-search-query.tsv) |
| light | file-table | 27.7% | 56 / 24 / 91 / 31 | 92.5% | Field Budget.xlsx (115 px) · View (44 px) · Icons (44 px) | [Pair](evidence/light/file-table-pair.png) · [Overlay](evidence/light/file-table-overlay.png) · [Geometry](evidence/light/file-table.tsv) |
| light | custom-color | 31.2% | 29 / 34 / 28 / 2 | 42.6% | All (31 px) · Instructions (30 px) · Work (27 px) | [Pair](evidence/light/custom-color-pair.png) · [Overlay](evidence/light/custom-color-overlay.png) · [Geometry](evidence/light/custom-color.tsv) |
| light | custom-color-open | 29.0% | 29 / 34 / 35 / 2 | 38.4% | All (31 px) · Instructions (30 px) · Work (27 px) | [Pair](evidence/light/custom-color-open-pair.png) · [Overlay](evidence/light/custom-color-open-overlay.png) · [Geometry](evidence/light/custom-color-open.tsv) |
| light | older-chat | 40.5% | 62 / 16 / 58 / 17 | 93.9% | Copy Message (93 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/older-chat-pair.png) · [Overlay](evidence/light/older-chat-overlay.png) · [Geometry](evidence/light/older-chat.tsv) |
| light | older-chat-steps | 39.0% | 62 / 18 / 61 / 18 | 93.8% | Copy Message (93 px) · Action (44 px) · View (44 px) | [Pair](evidence/light/older-chat-steps-pair.png) · [Overlay](evidence/light/older-chat-steps-overlay.png) · [Geometry](evidence/light/older-chat-steps.tsv) |

## The 30 largest paired geometry differences

Deltas are Rust minus 0.4.1 in pixels. Rank is the largest absolute x, y, width or height delta. The Go to Folder dialog role spans the full overlay in 0.4.1 and the inner sheet in Rust. Its delta describes the accessibility extents.

| Theme | State | Role | Name | Δ x | Δ y | Δ width | Δ height | Max |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| dark | tour-model | button | Update Pi | 1302 | -239 | -131 | -2 | 1302 |
| light | tour-model | button | Update Pi | 1302 | -239 | -131 | -2 | 1302 |
| dark | settings-shortcut-keys | scroll pane | Shortcut Keys | -24 | -6 | 58 | -1259 | 1259 |
| light | settings-shortcut-keys | scroll pane | Shortcut Keys | -24 | -6 | 58 | -1259 | 1259 |
| dark | go-to-folder | dialog | Go to Folder | 440 | 72 | -880 | -716 | 880 |
| dark | path-completions | dialog | Go to Folder | 440 | 72 | -880 | -772 | 880 |
| light | go-to-folder | dialog | Go to Folder | 440 | 72 | -880 | -716 | 880 |
| light | path-completions | dialog | Go to Folder | 440 | 72 | -880 | -772 | 880 |
| dark | settings-appearance | scroll pane | Appearance | -24 | -6 | 58 | -757 | 757 |
| light | settings-appearance | scroll pane | Appearance | -24 | -6 | 58 | -757 | 757 |
| dark | settings-ai-providers | heading | AI Agent Apps | 0 | 0 | 542 | 3 | 542 |
| light | settings-ai-providers | heading | AI Agent Apps | 0 | 0 | 542 | 3 | 542 |
| dark | settings-search | button | Details | -535 | 1 | 8 | 5 | 535 |
| light | settings-search | button | Details | -535 | 1 | 8 | 5 | 535 |
| dark | settings-ai-providers | heading | Image Providers | 0 | 22 | 531 | 2 | 531 |
| light | settings-ai-providers | heading | Image Providers | 0 | 22 | 531 | 2 | 531 |
| dark | settings-computer-control | scroll pane | Computer Control | -24 | -6 | 58 | 496 | 496 |
| light | settings-computer-control | scroll pane | Computer Control | -24 | -6 | 58 | 496 | 496 |
| dark | settings-automations | scroll pane | Automations | -24 | -6 | 58 | 481 | 481 |
| light | settings-automations | scroll pane | Automations | -24 | -6 | 58 | 481 | 481 |
| dark | settings-recently-deleted | scroll pane | Recently Deleted | -24 | -6 | 58 | 451 | 451 |
| light | settings-recently-deleted | scroll pane | Recently Deleted | -24 | -6 | 58 | 451 | 451 |
| dark | settings-search | scroll pane | Search | -24 | -6 | 58 | 387 | 387 |
| light | settings-search | scroll pane | Search | -24 | -6 | 58 | 387 | 387 |
| dark | settings-about | scroll pane | About | -24 | -6 | 58 | 262 | 262 |
| light | settings-about | scroll pane | About | -24 | -6 | 58 | 262 | 262 |
| dark | best-matches | column header | Connected Folder | -8 | -247 | 0 | -1 | 247 |
| dark | best-matches | column header | Match | -8 | -247 | 0 | -1 | 247 |
| dark | best-matches | column header | Name | -8 | -247 | -1 | -1 | 247 |
| light | best-matches | column header | Connected Folder | -8 | -247 | 0 | -1 | 247 |

## Controls raised in the visual review

Boxes are x, y, width, height in root pixels.

| Theme | State | Control | 0.4.1 box | Rust box |
| --- | --- | --- | --- | --- |
| dark | first-launch | AmpleFile | 542, 344, 356, 212 | 542, 345, 356, 210 |
| dark | first-launch | Start Tour | 793, 507, 85, 29 | 793, 508, 85, 28 |
| dark | sidebar | Add a Connected Folder | 195, 318, 20, 20 | 195, 317, 20, 20 |
| dark | sidebar | Add a Folder to the Sidebar | 195, 120, 20, 20 | 195, 119, 20, 20 |
| dark | sidebar | Update Pi | 10, 832, 207, 28 | 10, 832, 207, 28 |
| dark | folder-tabs | Project Notes | 236, 101, 177, 28 | 236, 100, 200, 28 |
| dark | folder-tabs | New Tab | 645, 102, 26, 26 | 645, 101, 26, 26 |
| dark | folder-tabs | Sidebar | 0, 40, 228, 860 | 0, 39, 228, 861 |
| dark | worker-chat | Review the Field Notes and Prepare a Long Summary for the Planning Meeting | 1167, 55, 241, 26 | 1167, 54, 241, 26 |
| dark | message-suggestions | Weekly Tidy-Up | 1138, 372, 285, 37 | 1138, 371, 167, 36 |
| dark | message-suggestions | Compare the north and south plots | 1133, 712, 295, 32 | 1133, 712, 295, 32 |
| light | first-launch | AmpleFile | 542, 344, 356, 212 | 542, 345, 356, 210 |
| light | first-launch | Start Tour | 793, 507, 85, 29 | 793, 508, 85, 28 |
| light | sidebar | Add a Connected Folder | 195, 318, 20, 20 | 195, 317, 20, 20 |
| light | sidebar | Add a Folder to the Sidebar | 195, 120, 20, 20 | 195, 119, 20, 20 |
| light | sidebar | Update Pi | 10, 832, 207, 28 | 10, 832, 207, 28 |
| light | folder-tabs | Project Notes | 236, 101, 177, 28 | 236, 100, 200, 28 |
| light | folder-tabs | New Tab | 645, 102, 26, 26 | 645, 101, 26, 26 |
| light | folder-tabs | Sidebar | 0, 40, 228, 860 | 0, 39, 228, 861 |
| light | worker-chat | Review the Field Notes and Prepare a Long Summary for the Planning Meeting | 1167, 55, 241, 26 | 1167, 54, 241, 26 |
| light | message-suggestions | Weekly Tidy-Up | 1138, 372, 285, 37 | 1138, 371, 167, 36 |
| light | message-suggestions | Compare the north and south plots | 1133, 712, 295, 32 | 1133, 712, 295, 32 |

**Tolerance violations on selected elements: 10234.**


## Suggestion cache on return to Info

- dark, release, written request at 266 ms.
- dark, rust, written request at 303 ms.
- dark, rust, a folder change replaced the cached request and Automation.
- light, release, written request at 263 ms.
- light, rust, written request at 321 ms.
- light, rust, a folder change replaced the cached request and Automation.

[Suggestion-loading investigation](suggestions.md)

## Worker question answers

- dark, release, one typed answer and one offered choice reached Pi. The continued turn settled in the original Chat.
- dark, rust, one typed answer and one offered choice reached Pi. The continued turn settled in the original Chat.
- light, release, one typed answer and one offered choice reached Pi. The continued turn settled in the original Chat.
- light, rust, one typed answer and one offered choice reached Pi. The continued turn settled in the original Chat.

## Clear Search

- dark, release, cleared the query, kept focus, and accepted a new query.
- dark, rust, cleared the query, kept focus, and accepted a new query.
- light, release, cleared the query, kept focus, and accepted a new query.
- light, rust, cleared the query, kept focus, and accepted a new query.

## Recently Deleted retention

- dark, release, saved 31 days after incrementing the spinner.
- dark, rust, saved 31 days after incrementing the spinner.
- light, release, saved 31 days after incrementing the spinner.
- light, rust, saved 31 days after incrementing the spinner.

## Executables

- 0.4.1 executable SHA-256 `575c503ea13451a6c7f583edba9fe75fee7002c49eda3e40951a7608cdf86c20`
- Rust desktop SHA-256 `bbe51dcbe3012106a341d9cae070acf7bdc2f6f60996ca7b193d4c8036b9f845`
- 0.4.1 app.asar SHA-256 `3ac6b9818c3018c73af076ddaa8855fb3894c327293d3f2c878b7245f6143b27`
- Rust amplefile-engine SHA-256 `b5550f8eae59f65f348068e76b7094f7d5507987d324df01370e6edaeafa175d`
- Rust amplefile SHA-256 `bc174fb1a1ebd1dbc108c18735cc5cc95eafe2c7e3440e1da5f6c94d0ee944bf`
