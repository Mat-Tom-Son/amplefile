# Desktop window ownership

`main.rs` declares the desktop modules and hands process startup, launch
arguments, and shutdown to `launch.rs`. `FileManager` in `file_window.rs`
is the GPUI entity that composes the file window and the AmpleFile Agent.
It holds the profile, window and root focus handles alongside its state owners.

| Owner | Responsibilities |
| --- | --- |
| `NavigationState` | Current location, back and forward history, front tab and the revision that guards folder reads. `navigation/folder_load.rs` coordinates applying the current snapshot across owners. |
| `FileBrowser` | Listing and row lookup, selection and its cursor and anchor, view settings, scrolling, file menus, and name editing. |
| `SidebarState` | Folder tree and disclosure focus, Drives, and the sidebar Chat list and its watches. |
| `InspectorState` | Panel visibility and motion, folder controls, item measurements, thumbnails, and Preview. |
| `ChatPanel` | Conversation and composer, drafts by folder and Chat, branches, Worker references, and the Agent's session and history. The composer and transcript have separate view modules. |
| `FileSearch` | Query state and selection, search work and Smart Search. Pagination and ranking live in `search/query.rs`. |
| `WindowChrome` | Startup presentation, split pane layout, notices, and the guided tour. |
| `Accessibility` | Shared window adapter and active surface. It replaces the root tree on activation or a title change. |

`FileTabs` manages tab lifetime and activation. `tabs/session.rs` owns the
persisted session and restoration. `tabs/strip.rs` owns strip presentation,
keyboard navigation, and drag and drop.

Render composes the active views and samples presentation motion. Model menu
focus is scheduled by the picker when its controls are ready. Location and
activation events advance the tour, and listing updates report a missing
tour target. Changes to the Info context, draft, or
model schedule folder suggestions. The question observer installs inputs
with each accepted set of rows. The Agent groups history when its inputs or
local date change. Paint collects control semantics while a screen reader is
listening. An unchanged semantic frame reuses the published tree, and scroll
can publish a new set of visible rows.
