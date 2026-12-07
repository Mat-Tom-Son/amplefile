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
pub use folder::{EntryKind, FileEntry,entry_visible,read_folder_entry,list_folder};
pub use history::{CheckpointSummary, list_checkpoints};
pub use registry::{
    ConnectedFolder, FolderIdentity, FolderLocation, Registry, read_identity, read_role_purpose,
    state_root,
};

pub use checkpoint::{
    FileVersion, RestoredFile, SavedCheckpoint, current_version_hash, list_file_versions, read_file_version,
    restore_file_version, save_checkpoint,
};

pub use size::{FolderSize, measure_folder_size};

pub use checkpoint::{
    AddedFiles, CreatedEntry, RenamedEntry, MovedPath, move_path, add_files, copy_from_connected_folder, copy_to_plain,
    create_entry, move_entry, rename_entry,
};

pub use checkpoint::{
    ChatMatch, NameMatch, SearchCoverage, SearchOptions, SearchPage, TextMatch,
    search_connected_folder, search_files, search_standard_folder,
};

pub use checkpoint::{check_entry_name, check_history_path};
pub use folder::path_reserved as is_reserved_path;
pub use registry::assert_plain_path;

pub use checkpoint::{checkpoint_changed_files, checkpoint_created_files, start_turn_checkpoint, finish_turn_checkpoint, TurnFileChanges};

pub use checkpoint::{
    DeletedEntry, RecentlyDeletedListing, RetentionPurge, purge_expired_recently_deleted, set_recently_deleted_retention, RestoredEntry, delete_entry, list_recently_deleted,
    restore_deleted_file_checkpoint, restore_recently_deleted,
};

pub use checkpoint::{RestoredCheckpoint, restore_checkpoint, worker_changes, undo_worker_changes};

pub use checkpoint::{AcrossRecallResult, RecallGroup, smart_search_everywhere, RecallOptions,smart_search_scoped,RecallHit, RecallResult, SmartSearchStatus,SmartSearchService,smart_search,smart_search_status,set_smart_search_enabled,refresh_smart_search};

mod role;
mod instructions;
pub use role::{Role, RoleFields, read_role, change_role};
pub use instructions::{worker_instructions, set_worker_instructions};

pub use checkpoint::list_recents;

mod registrations;
pub use registrations::{create_managed_folder,disconnect_linked_folder,unregister_folder,rename_connected_folder,recover_folder_edits};

pub use checkpoint::{HistoryRange,checkpoint_skipped_reasons,compare_history_file,read_history_file};

mod managed_recovery;
pub use managed_recovery::{delete_managed_folder,restore_managed_folder};

mod appearance;
pub use appearance::{read_appearances,read_appearance,update_appearance,normalize_appearance,appearance_ref,accent};

pub use checkpoint::{review_transfer,execute_transfer,recover_pending_transfers,InterruptedTransfer,transfer_settled_folders,ConflictChoice,InsideChoice,ConflictPolicy,TransferReview,TransferConflict,ConflictItemSummary,TransferAnswer};

pub use checkpoint::{FileOperation,FileOperationStatus,ArchiveReview,PreparedArchive,review_extract,prepare_compress,prepare_extract};

pub use checkpoint::recover_archive_work;

pub use checkpoint::{smart_search_master_enabled,set_smart_search_master,SmartSearchMode,configure_smart_search};
