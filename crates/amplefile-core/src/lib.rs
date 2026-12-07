//! Files, registrations and portable data shared by AmpleFile's window and CLI.
mod chats;
mod checkpoint;
mod connect;
mod folder;
mod history;
mod portable;
mod registry;
mod size;

pub use chats::{
    ChatMessage, ChatSummary, chat_summary, append_agent_chat_message, append_chat_message_pinned, list_chats,
    read_chat, valid_chat_id,
};
pub use folder::{EntryKind, FileEntry, list_folder};
pub use history::{CheckpointSummary, list_checkpoints};
pub use registry::{
    ConnectedFolder, FolderIdentity, FolderLocation, Registry, read_identity, read_role_purpose,
    state_root,
};

pub use checkpoint::{
    FileVersion, RestoredFile, SavedCheckpoint, list_file_versions, read_file_version,
    restore_file_version, save_checkpoint,
};

pub use size::{FolderSize, measure_folder_size};

pub use checkpoint::{
    AddedFiles, CreatedEntry, RenamedEntry, add_files, copy_from_connected_folder, copy_to_plain,
    create_entry, rename_entry,
};

pub use checkpoint::{
    ChatMatch, NameMatch, SearchCoverage, SearchOptions, SearchPage, TextMatch,
    search_connected_folder, search_files, search_standard_folder,
};

pub use checkpoint::check_entry_name;
pub use folder::path_reserved as is_reserved_path;
pub use registry::assert_plain_path;

pub use checkpoint::{checkpoint_changed_files, checkpoint_created_files};

pub use checkpoint::{
    DeletedEntry, RecentlyDeletedListing, RestoredEntry, delete_entry, list_recently_deleted,
    restore_deleted_file_checkpoint, restore_recently_deleted,
};

pub use checkpoint::{RestoredCheckpoint, restore_checkpoint};

pub use checkpoint::{RecallHit, RecallResult, SmartSearchStatus,smart_search,smart_search_status,set_smart_search_enabled,refresh_smart_search};

mod role;
mod instructions;
pub use role::{Role, RoleFields, read_role, change_role};
pub use instructions::{worker_instructions, set_worker_instructions};
