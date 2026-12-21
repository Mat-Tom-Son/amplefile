//! The Shortcut Keys pane describes the file window's everyday key bindings.
use super::*;

const PREVIEW: &str = if cfg!(target_os = "macos") {
    "Quick Look the selected item."
} else {
    "Preview the selected item. Space or Esc closes it."
};

pub(super) fn bindings(cx: &App) -> Vec<(&'static str, &'static str, String)> {
    use file_actions::*;
    let catalog: &[(&str, &str, &dyn gpui::Action)] = &[
        ("Files", "Select the item above.", &PreviousRow),
        ("Files", "Select the item below.", &NextRow),
        ("Files", "Add the next item to the selection.", &ExtendDown),
        ("Files", "Select every item.", &SelectAll),
        ("Files", PREVIEW, &preview::PreviewFile),
        ("Files", "Open the selected item.", &OpenSelection),
        ("Files", "Open the selected file in Recents.", &OpenRecent),
        ("Files", "Go to the enclosing folder.", &Up),
        ("Files", "Go back.", &Back),
        ("Files", "Go forward.", &Forward),
        ("Files", "Go to a folder by its path.", &GoToFolder),
        ("File Actions", "Copy selected items.", &CopyFiles),
        ("File Actions", "Cut selected items.", &CutFiles),
        ("File Actions", "Paste items here.", &PasteFiles),
        ("File Actions", "Move copied items here.", &MoveClipboard),
        (
            "File Actions",
            "Duplicate the selected items.",
            &DuplicateFiles,
        ),
        ("File Actions", "Undo the last file change.", &UndoFile),
        ("File Actions", "Redo the last file change.", &RedoFile),
        ("File Actions", "Rename the selected item.", &RenameFile),
        (
            "File Actions",
            "Delete. Undo it from History, or from the Trash in a Standard Folder.",
            &TrashFiles,
        ),
        (
            "File Actions",
            "Clear the selection or cancel a cut.",
            &ClearSelection,
        ),
        ("File Actions", "Show or hide hidden files.", &ShowHidden),
        ("Search", "Search names and contents.", &search::FindFiles),
        ("Search", "Choose the next result.", &search::NextMatch),
        ("Search", "Open the chosen result.", &search::OpenMatch),
        ("Search", "Clear the search.", &search::CloseSearch),
        (
            "Chat",
            "Start a new Chat in this Connected Folder.",
            &NewWorkerChat,
        ),
        ("Chat", "Stop the Worker's reply.", &StopWorker),
        ("Tabs", "Open a new tab on Recents.", &tabs::NewTab),
        (
            "Tabs",
            "Close the tab in front. Closing the last one closes the window.",
            &tabs::CloseTab,
        ),
        ("Tabs", "Show the next tab.", &tabs::NextTab),
        ("Tabs", "Show the previous tab.", &tabs::PriorTab),
        ("Window", "Close the window.", &window_commands::CloseWindow),
        (
            "Window",
            "Toggle full screen.",
            &window_commands::ToggleFullscreen,
        ),
        ("Window", "Zoom in.", &window_commands::ZoomIn),
        ("Window", "Zoom out.", &window_commands::ZoomOut),
        ("Window", "Show actual size.", &window_commands::ActualSize),
        #[cfg(target_os = "macos")]
        ("Window", "Minimize the window.", &mac_menu::Minimize),
        #[cfg(target_os = "macos")]
        ("AmpleFile", "Hide AmpleFile.", &mac_menu::Hide),
        #[cfg(target_os = "macos")]
        (
            "AmpleFile",
            "Hide other applications.",
            &mac_menu::HideOthers,
        ),
        ("AmpleFile", "Open a new window at this folder.", &NewWindow),
        (
            "AmpleFile",
            "Create a new Connected Folder.",
            &NewConnectedFolder,
        ),
        (
            "AmpleFile",
            "Connect an existing folder.",
            &ConnectExistingFolder,
        ),
        ("AmpleFile", "Refresh the folder.", &Refresh),
        (
            "AmpleFile",
            "Get Info on the selection, or on the folder shown.",
            &GetInfo,
        ),
        (
            "AmpleFile",
            "Show or hide the AmpleFile Agent.",
            &agent::ToggleAgent,
        ),
        ("AmpleFile", "Open Settings.", &settings::OpenSettings),
        ("AmpleFile", "Open Shortcut Keys.", &settings::ShowShortcuts),
        ("AmpleFile", "Quit", &Quit),
    ];
    let keymap = cx.key_bindings();
    let keys = keymap.borrow();
    catalog
        .iter()
        .flat_map(|&(section, label, action)| {
            let mut alternatives = Vec::new();
            for binding in keys.bindings_for_action(action) {
                let combination = binding
                    .keystrokes()
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" ");
                if matches!(combination.as_str(), "ctrl-shift-a" | "cmd-shift-a") {
                    continue;
                }
                if !alternatives.contains(&combination) {
                    alternatives.push(combination);
                }
            }
            if section != "Tabs" && !alternatives.is_empty() {
                alternatives = vec![alternatives.join("  /  ")];
            }
            alternatives
                .into_iter()
                .map(move |keys| (section, label, keys))
        })
        .collect()
}
