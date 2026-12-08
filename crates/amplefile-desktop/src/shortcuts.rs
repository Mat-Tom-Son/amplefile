//! Settings reads the active GPUI bindings, including platform-specific aliases.
use super::*;
pub(super) fn bindings(cx: &App) -> Vec<(&'static str, &'static str, String)> {
    use file_actions::*;
    let catalog: &[(&str, &str, &dyn gpui::Action)] = &[
        ("Files", "Select Next Item", &NextRow),
        ("Files", "Select Previous Item", &PreviousRow),
        ("Files", "Extend Selection Down", &ExtendDown),
        ("Files", "Extend Selection Up", &ExtendUp),
        ("Files", "First Item", &FirstRow),
        ("Files", "Last Item", &LastRow),
        ("Files", "Select All", &SelectAll),
        ("Files", "Open Selection", &OpenSelection),
        ("Files", "Preview Selection", &preview::PreviewFile),
        ("Files", "Get Info", &GetInfo),
        ("Files", "Show Hidden Files", &ShowHidden),
        ("Files", "Go to Folder", &GoToFolder),
        ("Files", "Enclosing Folder", &Up),
        ("Files", "Back", &Back),
        ("Files", "Forward", &Forward),
        ("File Actions", "Undo File Change", &UndoFile),
        ("File Actions", "Redo File Change", &RedoFile),
        ("File Actions", "Copy", &CopyFiles),
        ("File Actions", "Cut", &CutFiles),
        ("File Actions", "Paste", &PasteFiles),
        ("File Actions", "Move Copied Items Here", &MoveClipboard),
        ("File Actions", "Duplicate", &DuplicateFiles),
        ("File Actions", "Rename", &RenameFile),
        ("File Actions", "Delete", &TrashFiles),
        (
            "File Actions",
            "Clear Selection or Cancel Cut",
            &ClearSelection,
        ),
        ("Search", "Find Files and Chats", &search::FindFiles),
        ("Search", "Close Search", &search::CloseSearch),
        ("Chat", "New Chat", &NewWorkerChat),
        ("Chat", "Stop Reply", &StopWorker),
        ("Chat", "Focus Message Box", &FocusChat),
        ("Tabs", "New Tab", &tabs::NewTab),
        ("Tabs", "Close Tab", &tabs::CloseTab),
        ("Tabs", "Next Tab", &tabs::NextTab),
        ("Tabs", "Previous Tab", &tabs::PriorTab),
        ("AmpleFile", "New Window", &NewWindow),
        ("AmpleFile", "New Connected Folder", &NewConnectedFolder),
        (
            "AmpleFile",
            "Connect Existing Folder",
            &ConnectExistingFolder,
        ),
        ("AmpleFile", "Refresh", &Refresh),
        ("AmpleFile", "Toggle AmpleFile Agent", &agent::OpenAgent),
        ("AmpleFile", "Settings", &settings::OpenSettings),
        ("AmpleFile", "Shortcut Keys", &settings::ShowShortcuts),
        ("AmpleFile", "Quit", &Quit),
    ];
    let keymap = cx.key_bindings();
    let keys = keymap.borrow();
    catalog
        .iter()
        .filter_map(|&(section, label, action)| {
            let mut alternatives = Vec::new();
            for binding in keys.bindings_for_action(action) {
                let combination = binding
                    .keystrokes()
                    .iter()
                    .map(|k| format!("{k}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                if !alternatives.contains(&combination) {
                    alternatives.push(combination);
                }
            }
            (!alternatives.is_empty()).then(|| (section, label, alternatives.join("  /  ")))
        })
        .collect()
}
