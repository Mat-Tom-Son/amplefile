//! AmpleFile desktop process. See README.md for the file window ownership map.

mod accessibility;
mod agent;
mod appearance;
#[cfg(target_os = "linux")]
mod application_menu;
mod assets;
mod attachments;
mod background_menu;
mod chat;
mod chat_delivery;
mod chat_drafts;
mod chat_file_links;
mod chat_interruptions;
mod chat_lifecycle;
mod chat_mentions;
mod chat_pictures;
mod chat_prose;
mod chat_steps;
mod chat_updates;
mod chat_views;
mod chat_work;
mod child_chats;
mod commands;
mod connected_folder_icons;
mod controls;
mod customize;
mod desktop_preferences;
mod dialog;
mod drives;
mod file_actions;
mod file_clipboard;
mod file_delete_dialog;
mod file_icons;
mod file_jobs;
mod file_list;
mod file_menu;
mod file_menu_popup;
mod file_undo;
mod file_window;
mod folder_actions;
mod folder_panel;
mod folder_prompt;
mod folder_setup;
mod folder_suggestions;
mod folder_watch;
mod history_comparison;
mod history_panel;
#[cfg(target_os = "linux")]
mod installed_updates;
mod instance;
mod interactions;
mod item_info;
mod item_menu;
mod launch;
#[cfg(target_os = "linux")]
mod linux_integration;
#[cfg(target_os = "linux")]
mod linux_picker;
#[cfg(target_os = "macos")]
mod mac_menu;
#[cfg(target_os = "macos")]
mod mac_notifications;
#[cfg(target_os = "macos")]
mod mac_updates;
mod menus;
mod models;
mod motion;
mod navigation;
#[cfg_attr(target_os = "macos", path = "open_with_mac.rs")]
mod open_with;
mod panel_search;
mod panes;
mod path_bar;
mod path_entry;
mod path_sheet;
mod person_questions;
mod places;
mod preferences;
mod preview;
mod recent_folders;
mod recents;
#[cfg(target_os = "linux")]
mod released_cli;
mod search;
mod semantics;
mod settings;
mod shortcuts;
mod sidebar;
mod sidebar_chats;
mod smart_search;
#[cfg(target_os = "macos")]
mod status_item;
#[cfg(target_os = "linux")]
mod still_running_notice;
mod tabs;
mod toolbar;
mod tour;
mod transcript;
mod transfers;
mod trash;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod update_work;
mod version_history;
mod views;
mod window_book;
mod window_chrome;
mod window_commands;
mod window_notices;
#[cfg(target_os = "linux")]
mod window_titlebar;

use amplefile_core::{ConnectedFolder, FileEntry, state_root};
use gpui::{
    App, Application, Bounds, Context, Entity, FocusHandle, Focusable, KeyBinding, ScrollStrategy,
    TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions, actions,
    prelude::*, size,
};
use gpui_component::Root;
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    env,
    path::{Path, PathBuf},
    rc::Rc,
};
use uuid::Uuid;

use chat::ChatPanel;
use file_window::FileManager;
use places::{FolderSnapshot, Sort, ViewMode};
use recents::{Location, SpecialPlace};
use window_notices::OperationNotice;

actions!(
    file_manager,
    [
        NewWindow,
        OpenFolder,
        ConnectExistingFolder,
        GoToFolder,
        NewConnectedFolder,
        NewWorkerChat,
        StopWorker,
        GetInfo,
        ClearSelection,
        Refresh,
        Back,
        Forward,
        Up,
        Quit,
        NextRow,
        PreviousRow,
        ExtendDown,
        ExtendUp,
        FirstRow,
        LastRow,
        OpenSelection,
        SelectAll,
        ShowHidden,
        TogglePanel,
        ConnectFolder,
        FocusChat
    ]
);

fn main() {
    launch::run();
}
