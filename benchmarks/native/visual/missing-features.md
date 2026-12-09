# Linux 0.4.1 one-sided element sweep

Reviewed all 37 states in both themes using the checked-in geometry tables, the paired images, and the tagged source. The table below groups repeated rows by control or region. “Name” includes accessible roles, names and descriptions. “State” means both builds have the element and the captures show different selection, focus, expansion, hardware or fixture data. The underlying tables retain the literal file names, timestamps, sizes, repeated static descendants and unnamed boxes.

## Decisions shared across states

| One-sided rows in 0.4.1 | One-sided rows in Rust | Decision |
| --- | --- | --- |
| Browser toolbar toggle and the corresponding tour step | Eight-step replay and eleven-step first-folder tour | Deferred. The in-app Browser is registered as FE-WIN-026. The remaining guide steps are present. |
| Window, application title-bar and application-menu landmarks, File/Edit/View/Help buttons, app title | Native frame and window controls, Application Menu menu bar and menu items | Role and implementation differences. Keep native menu items and their keyboard behavior. Web document, header, footer, form and section wrappers that add no content are Chromium structure. Meaningful headings and named regions still need equivalent native exposure where missing. |
| Folder heading and region, tables and rows, separate cells for Name, Date Modified, Size and Kind, compound row names, repeated static contents | Named contents list boxes, list items, named file descriptions, or Icons grid | Role difference. File data and selection are present. List-mode rows and cells need native table semantics alongside sortable headings, selection, keyboard navigation and virtualization. This remains open. |
| Chats landmark and Chats button, Places list, Drives, Standard Folders and Connected Folders lists, inline Working text, folder status in the button name | Chats panel and Hide Chats control, folder groups, activity mark, Filter Chats | Role and name differences. The filter stays per the Archive owner decision. Sidebar Chat action names in 0.4.1 include the owning Connected Folder. Mount names, eject buttons, update indicators and expanded Field Studies differences vary by theme and fixture. |
| Path buttons including File System, home, the profile components, folders, and ellipsis | Breadcrumb links, release-only path components when one side collapses earlier | Name and role difference. A single activation copies the path. Pointer double-click opens a folder. Collapsed paths and temporary path names account for remaining row differences. |
| Show or hide the panel | Hide Panel or Show Panel | Name difference on the same toggle. |
| Search &lt;folder&gt; or Search Trash entry in the toolbar | Search button that opens the query field | The query and scope already work. The always-mounted toolbar entry is a missing entry-point behavior. The clear-query action is separate from toolbar placement. |
| No ordinary footer status | Item/selection count with available disk space | Remove the ordinary footer status and its per-load/per-watch space probes. Search progress is present on both sides. The space tooltip on mounted drives is a separate released behavior. |
| Message the Worker, Send when empty, and Change the model saved for &lt;owner&gt;. Selected model: &lt;model&gt; | Work in &lt;folder&gt;, Send Message when empty, Model, &lt;model&gt; | Name differences on existing controls. The model picker already saves the folder-level choice. |

## State-by-state decisions

| State | One-sided elements and decision |
| --- | --- |
| first-launch | The underlying window, controls, table headers, Sidebar/Info/Path, splitter names and text exist in Rust. The modal filters the Rust accessibility tree to the dialog. That accounts for the background rows, including Connect This Folder, Set Up AI…, Calculate Size, window buttons, navigation and file rows. Set Up AI… also waits for the first provider check in Rust. The Browser accounts for one step. Step-count image versus label and tour paragraph exposure are role differences. |
| list-selection | Common window, Search and list roles. Info's Item Details landmark, per-field values and Connect paragraph are role differences. Expansion of Field Studies, presence of Update Pi, byte counts and creation times are state or fixture differences. |
| icons-selection | Common window and Search. The Icons grid and the selected PDF exist. Same Item Details and Connect paragraph roles as list-selection. Nested expansion and update visibility are state differences. |
| sidebar | Common lists, section controls, Chat actions and Drives. Fixture mounts and the nested Connected Folder expansion differ between frames. The Rust sidebar expansion tool and Pi update exist on both sides. |
| folder-tabs | Folder Tabs and both tabs exist. Close Project Notes and Close Research Atlas need the folder-specific button name. Other rows are common Info, Search, Chat and table roles. |
| info-file | Same Item Details role differences as list-selection. Where gives a shorter location in 0.4.1. Timestamp and kind wording differ. |
| info-folder | Same Item Details role differences. Drafts in Path is a clickable folder on both sides. Contains and Size are present in both. |
| info-standard | Same file details and Connect paragraph. The baseline captures retained a PDF selection on one or both sides. The paired Search frames show that unselected Standard Folder Info has extra Rust metadata. Standard Folder roots now show the folder count and Calculate Size. Item details still apply to a selected file or folder or to a nested location. |
| info-connected | Folder title, Automation heading, Info and History landmark and Info scroll pane are roles for existing controls. Common Search, Chat and model names apply. Drive volumes vary with session. |
| history | Scroll pane and Changes, restore point title/date/count and Undo are present visually. The Undo accessible name includes the date. Common composer and table roles apply. |
| customize | Name becomes Connected Folder name for Research Atlas. Appearance Options has disclosure semantics in 0.4.1. The color picker works in Rust and needs a named actionable trigger. Icon category and preset grouping, dialog heading and Worker section are role differences. The model button needs its label and harness. Role and Smart Search appear below the crop in 0.4.1 and belong to the existing dialog. |
| worker-chat | The question title-group and field roles differ. The free-text box and Pi choice descriptions were missing and are implemented. Runs on Pi is already rendered by the Chat header, where the long fixture title clips it in Rust. Read and Field notes.txt are a step summary and separate open-file action in 0.4.1. Rust now gives the live read step a separate filename action. The historical Read disclosure and Thinking summary still differ. |
| message-suggestions | Generated requests and the Automation toggle are paired. The warm-return defect is temporal and is covered by the dedicated AT-SPI journey. The Automation heading, Info region and composer/model names are shared differences. |
| model-picker | Model for Next Message is the popup list name in 0.4.1. Rust exposes it as the heading and calls the list Chat Models. Pi grouping and option selection already exist. |
| context-control | The pending Context label, Compact Chat and update notice appear on both sides. Read versus Thought and Read a file come from different projection of the same seeded thinking/read steps. The Runs on Pi mark is clipped in Rust. |
| settings-appearance | Color Mode, Palette and Accent Source use combos and selected items in 0.4.1. Rust has functional menus. Preset selection uses radio instead of toggle. Undo and Reset have qualified Rust names. Text Size, Interface Font and List Density are visible in both, with different control exposure. Preview image name and section headings remain role work. |
| settings-ai-providers | Install, Update and Add Key correspond to the qualified Rust names. Account, readiness, image provider copy and controls are present. The routine Settings Check Again button was removed. Entering AI Providers checks for updates. The desktop opens Terminal for setup and offers the command for manual copying if launch fails. The tour retains its released Check Again action. |
| settings-ai-models | Default Worker, Agent, folder and image model selectors, the connected-folder grouping, and picture guidance are present. 0.4.1 gives each table control the model and harness in its button name. The Rust combo names omit that value. |
| settings-computer-control | Setup region and helper sentence use different roles and copy. Status and accessibility check are present on both sides. |
| settings-search | Global Smart Search control and enable/disable guidance exist. The release exposes two paragraphs and a labeled section. Rust uses the same behavior with different text roles. |
| settings-automations | Limits heading and empty-state paragraph are present visually with different roles. The preview's documented Automations restore stays. |
| settings-command-line | Terminal and AI Agents headings, row groups and instructions are role differences. Add to Terminal and amplefile-native come from the deliberate development identity. Installed Linux packages supply amplefile. The development setup control remains applicable to that build. |
| settings-file-manager | The release Turn On button and product name compare against the development profile's named switches, which have different ownership and availability. Choose Files in Other Apps and Show Files from Other Apps exist in 0.4.1. This is a development identity and role difference. |
| settings-recently-deleted | Save and Keep Deleted Items compare against Save Retention and a plain entry. Recently Deleted now exposes Save and a numeric field with increments. The entered value still goes through the existing retention validation. Empty copy exists in both. |
| settings-shortcut-keys | Key tokens and descriptions are separate nodes in 0.4.1 and combined names in Rust. Escape, Redo, Enter, Delete and Show Hidden Files also exist in the release source. The baseline shows different rows in the scroll viewport. |
| settings-about | Version, MIT license and update status exist. Version 0.4.1 and 0.1.0 are build identity values. Other differences are heading/detail-list roles. |
| rename | Rename heading, Name label and form wrapper refer to the same dialog and editable field. |
| new-folder | New Folder heading, Name label and form wrapper refer to the same dialog and editable field. |
| delete | The Delete Archives? heading and retention explanation are the dialog and its existing body. Paragraph versus unexposed child text is a role difference. |
| go-to-folder | Tab completes a name · Return opens it is a paragraph in 0.4.1 and a status in Rust. Dialog coverage and dynamic path completions are present. |
| context-menu | The core commands are paired. Rust's Action/context wrapper exposure and ordinary selection/available-space status account for one-sided rows, along with the common background controls. |
| action-menu | Commands are paired. Rust adds a named menu wrapper. Undo and History visible behind the menu have the same name/role differences as History. |
| search | Clear search should clear the query and keep the entry focused. Rust showed Close Search and both file view switches while query results were active. Apply the same clear action in Trash. Result table roles, the Search scope grouping, the scoped Path label, and unselected Standard Folder Info account for the remaining one-sided rows. |
| agent-popover | Message AmpleFile Agent and the named model control are label differences. The underlying main window is on Project Notes in one capture and Research Atlas in another, accounting for Connect This Folder versus Customize, Automations, generated suggestions, Info/History and Search. Close buttons share the Folder Tabs decision. |
| trash | The Original Location, Date Deleted, Size and filename are present. Table versus list roles and footer Path label differ. The Recently Deleted pointer exists at the top of both Trash views. |
| recents | File table, Where values and date columns already exist. Table/list and Path label are role differences. Rust's ordinary footer count is extra. |
| tour | The release exposes controls behind the active tour modal. Rust exposes the dialog and the current spotlight target. The recorded difference is modal accessibility scope, plus the deferred Browser step. |

## Remaining work

The focused behavior fixes do not close the full visual sweep. The toolbar
Search entry still expands through Rust's separate search field. The
file-list table roles, some Settings roles,
Chat trail grouping, sidebars and named view landmarks still need independent
accessibility work. The Custom Color picker needs an accessible action bound
to the actual picker trigger. Changes to placement, clipping and shared
component layout belong to the design-system lane.

- Search entry point and compact toolbar placement [toolbar.rs](../../../crates/amplefile-desktop/src/toolbar.rs#L157)
- Virtualized list table roles [file_list.rs](../../../crates/amplefile-desktop/src/file_list.rs#L645)
- Accessible Custom Color trigger [customize_appearance.rs](../../../crates/amplefile-desktop/src/customize_appearance.rs#L165)
- Read and Thinking disclosure grouping [chat_steps.rs](../../../crates/amplefile-desktop/src/chat_steps.rs#L292)
- Settings model selectors [settings_models.rs](../../../crates/amplefile-desktop/src/settings_models.rs#L204)

Snooze, Preview File Reveal, the chat list alias and harness probe have no
controls in the current Rust build. Archive and its Chats filter stay. The
documented preview commands requests checklist and automations restore stay.

## Paired verification

The AT-SPI driver observed both generated suggestions at 347 ms in dark
and 355 ms in light in Rust. The paired 0.4.1 samples arrived at 262 ms and
303 ms. Every first Info sample contained the generated request and
Automation and no fallback. The Rust fixture changed a file while Info
was away and confirmed a background replacement of both suggestions.

The paired journeys sent a typed Pi response and an offered choice,
verified both callbacks and the continued turn in the original Chat, and
checked Rust's machine-local answer record. Clear Search restored the
folder listing and accepted another query. The final dark run verified the
dated Undo button and saved 31 days through the retention spinner in both
builds. Its geometry gate reported 1,272 differences. [Behavior evidence](missing-features-evidence.json)

## Fixture packages

All RPMs were extracted in this lane's target directory. No system package was installed.

| Package | License | SHA-256 | Source |
| --- | --- | --- | --- |
| AmpleFile 0.4.1-1 | MIT | `8ab02740df6a7cbe7f2381a5a6fa7b8d25043013b7b73fce002a3057fd20ff6c` | [Release RPM](https://github.com/Mat-Tom-Son/amplefile/releases/download/linux-0.4.1/AmpleFile-0.4.1-1-linux-x86_64.rpm) |
| Openbox 3.6.1-30.fc44 | GPL-2.0-or-later | `a929bae04b9aae5ee262f64329c12afda9a7629cddcb868d483b82d7907f72f8` | [Fedora RPM](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-3.6.1-30.fc44.x86_64.rpm) |
| Openbox libraries 3.6.1-30.fc44 | GPL-2.0-or-later | `4036e57e71b2e5ea2424f4c26d6ae3e5809d46a50f18050f945727680e768e32` | [Fedora RPM](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/o/openbox-libs-3.6.1-30.fc44.x86_64.rpm) |
| xdotool 3.20211022.1-10.fc44 | LicenseRef-Callaway-BSD | `3929732cd97c4ee487fba43b8b9b1a3d0a7c5a7d873db5d6eedfc60b6811fe07` | [Fedora RPM](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/x/xdotool-3.20211022.1-10.fc44.x86_64.rpm) |
| libxdo 3.20211022.1-10.fc44 | LicenseRef-Callaway-BSD | `9b29cf648aee5ec31350fb416d1df37d2af55ef63bf77a72097befaa542ca324` | [Fedora RPM](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/l/libxdo-3.20211022.1-10.fc44.x86_64.rpm) |
| imlib2 1.12.5-2.fc44 | Imlib2 | `a014abd7682ffa7d49d047b10537eff151ce1bb82db00662259845c84fecb42a` | [Fedora RPM](https://dl.fedoraproject.org/pub/fedora/linux/releases/44/Everything/x86_64/os/Packages/i/imlib2-1.12.5-2.fc44.x86_64.rpm) |
