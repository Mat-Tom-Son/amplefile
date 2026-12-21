//! Files, registrations and portable data shared by AmpleFile's window and CLI.
mod backend_error;
mod chats;
mod checkpoint;
mod connect;
mod error;
pub use error::{CoreError, CoreResult};
mod folder;
pub use error::FolderSelectionError;
#[cfg(all(target_os = "macos", feature = "document-reader"))]
mod helper_memory;
mod history;
#[cfg(all(target_os = "macos", feature = "document-reader"))]
pub use helper_memory::watch_helper_memory;
mod journal_rotation;
pub use journal_rotation::{JournalRotation, rotate_journal};
mod portable;
pub use portable::{write_atomic, write_atomic_with};
mod registry;
mod size;
#[cfg(test)]
#[path = "../tests/support/volumes.rs"]
mod test_volumes;
pub use amplefile_sync::RecoverPoison;

pub use chats::{
    ChatMessage, ChatSummary, append_agent_chat_message, append_automatic_agent_title,
    append_automatic_title, append_chat_message_pinned, chat_summary, list_chats, read_chat,
    valid_chat_id,
};
pub use folder::{
    EntryKind, FileEntry, entry_visible, list_folder, read_folder_entry, resolve_content_path,
    validate_picture_git_path,
};
pub use history::{CheckpointSummary, list_checkpoints, list_recent_checkpoints};
pub use registry::{
    ConnectedFolder, FolderIdentity, FolderLocation, FolderStorage, Registry, read_identity,
    read_role_purpose, state_root,
};

#[cfg(target_os = "linux")]
pub use checkpoint::image_publication::ImagePublication;

pub use checkpoint::exclusive_rename::rename_exclusive;
pub use checkpoint::{IgnoreUpdate, set_ignored};

pub use checkpoint::{
    FileVersion, RestoredFile, SavedCheckpoint, current_version_hash, list_file_versions,
    read_file_version, restore_file_version, save_checkpoint,
};

pub use size::{FolderSize, measure_folder_size, measure_folder_size_until_cancelled};

pub use checkpoint::entries::{
    AddedFiles, CreatedEntry, MovedPath, RenamedEntry, add_files, copy_from_checkpoint,
    copy_from_connected_folder, copy_to_plain, create_entry, move_entry, move_path, rename_entry,
};

pub use checkpoint::search::{
    ChatMatch, EncounteredFolder, NameMatch, SearchCoverage, SearchOptions, SearchPage, TextMatch,
    search_connected_folder, search_files, search_standard_folder,
};

pub use checkpoint::check_history_path;
pub use checkpoint::entries::{entry_tree_stamp, move_back, safe_name as check_entry_name};
pub use checkpoint::handoff::{CheckpointHandoff, checkpoint_handoff};
pub use folder::path_reserved as is_reserved_path;
pub use registry::assert_plain_path;

pub use checkpoint::{
    TurnCheckpointCoverage, TurnFileChanges, capture_turn_checkpoint, checkpoint_changed_files,
    checkpoint_created_files, finish_turn_checkpoint, start_turn_checkpoint,
    start_turn_checkpoint_with_coverage, turn_checkpoint_changes,
};

pub use checkpoint::recovery::{
    DeletedEntry, DeletedSelection, RecentlyDeletedListing, RestoredEntry, RetentionPurge,
    delete_agent_chat, delete_chat, delete_entry, delete_recently_deleted, delete_selection,
    list_recently_deleted, purge_expired_recently_deleted, restore_deleted_file_checkpoint,
    restore_recently_deleted, set_recently_deleted_retention,
};

pub use checkpoint::restore::{
    CheckpointGuard, RestorePreview, RestoredCheckpoint, checkpoint_guard,
    checkpoint_guard_except_recovery, preview_checkpoint_restore, restore_checkpoint,
    restore_guarded_checkpoint, undo_worker_changes, worker_changes,
};

pub use checkpoint::smart_search::{
    AcrossRecallResult, ChatExclusion, INDEX_ATTENTION_PAGE_SIZE, IndexActivity, IndexAttention,
    IndexPhase, IndexProgress, IndexWork, RecallGroup, RecallHit, RecallOptions, RecallResult,
    SmartSearchService, SmartSearchStatus, folder_suggestion_context, order_across_hits,
    refresh_smart_search, related_files, set_smart_search_enabled, smart_search,
    smart_search_agent_chats, smart_search_attention, smart_search_everywhere, smart_search_scoped,
    smart_search_status,
};

mod instructions;
mod role;
pub use instructions::{set_worker_instructions, worker_instructions};
pub use role::{Role, RoleFields, change_role, edit_role, read_role, read_role_checked};

pub use checkpoint::chat_file_links::{exact_chat_files, resolve_chat_file_links};
pub use checkpoint::recents::list_recents;

mod registrations;
pub use registrations::{
    create_managed_folder, disconnect_linked_folder, recover_folder_edits, rename_connected_folder,
    touch_connected_folder, unregister_folder,
};

pub use checkpoint::review::{
    HistoryRange, checkpoint_skipped_reasons, compare_history_file, read_history_file,
};

mod managed_recovery;
pub use managed_recovery::{
    delete_managed_folder, restore_managed_folder, retry_managed_folder_transfer,
};

mod appearance;
pub mod folder_icons;
pub use appearance::{
    accent, appearance_ref, folder_accent, normalize_appearance, read_appearance, read_appearances,
    update_appearance,
};

pub use checkpoint::entries::{
    ConflictChoice, ConflictItemSummary, ConflictPolicy, DepartureJournal, InsideChoice,
    InterruptedTransfer, TransferAnswer, TransferConflict, TransferReview,
    execute_receipted_transfer, execute_transfer, execute_transfer_with_progress,
    recover_pending_transfers, review_transfer, transfer_settled_folders,
};

pub use checkpoint::entries::{
    ArchiveReview, FileOperation, FileOperationStatus, PreparedArchive, prepare_compress,
    prepare_extract, review_extract,
};

pub use checkpoint::entries::recover_archive_work;
#[cfg(target_os = "macos")]
pub use checkpoint::entries::recover_interrupted_copies;

pub use checkpoint::smart_search::{
    SmartSearchMode, configure_smart_search, set_smart_search_master, smart_search_master_enabled,
};

pub use checkpoint::recovery::{
    MoveParents, RecoveryMove, move_recovery_payload, recreate_move_parents,
    with_put_back_checkpoint,
};
mod accent_roles;
pub use accent_roles::{
    AccentRoles, connected_folder_accent_meets_contrast_targets, mix_color, resolve_accent_roles,
};

/// Side-by-side preview profile, command and installation identities.
pub mod identity {
    include!(concat!(env!("OUT_DIR"), "/product_identity.rs"));
}

#[cfg(target_os = "linux")]
pub mod rpm_installation;
