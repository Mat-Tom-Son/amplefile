//! A read-only review followed by a pinned, no-clobber placement. Only the
//! interactive host supplies disposal of a plain destination through system Trash.

mod archive;
mod execute;
mod history;
mod pins;
mod plan;
mod recovery_notes;
mod review;
mod staging;

use super::{transfer::Endpoint, *};
use crate::portable::directory_identity as dir_pin;
use pins::{Pin, child_pin, name};
use plan::{Unit, plan_transfer};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub use archive::*;
pub use execute::{execute_receipted_transfer, execute_transfer, execute_transfer_with_progress};
pub use history::move_back;
pub use plan::transfer_settled_folders;
pub use recovery_notes::{InterruptedTransfer, recover_pending_transfers};
pub use review::review_transfer;

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConflictChoice {
    #[default]
    KeepBoth,
    Skip,
    Replace,
    Merge,
}
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InsideChoice {
    #[default]
    KeepBoth,
    Skip,
    Replace,
}
impl From<InsideChoice> for ConflictChoice {
    fn from(v: InsideChoice) -> Self {
        match v {
            InsideChoice::KeepBoth => Self::KeepBoth,
            InsideChoice::Skip => Self::Skip,
            InsideChoice::Replace => Self::Replace,
        }
    }
}
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ConflictPolicy {
    pub apply: Option<ConflictChoice>,
    pub items: BTreeMap<String, ConflictChoice>,
    pub inside: Option<InsideChoice>,
    pub inside_items: BTreeMap<String, InsideChoice>,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictItemSummary {
    pub kind: &'static str,
    pub size_bytes: Option<u64>,
    pub modified_at: String,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferConflict {
    pub key: String,
    pub name: String,
    pub source: ConflictItemSummary,
    pub existing: ConflictItemSummary,
    pub can_merge: bool,
    pub inside_clashes: Option<usize>,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferReview {
    pub token: String,
    pub conflicts: Vec<TransferConflict>,
    pub affected_folders: Vec<String>,
    pub sources: Vec<PathBuf>,
    pub destination: PathBuf,
    pub cut: bool,
}
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferAnswer {
    pub mode: String,
    pub copied_instead: bool,
    pub written: Vec<PathBuf>,
    pub restore_points: Vec<Value>,
    pub moves: Vec<Value>,
    pub copies: Vec<Value>,
    pub replaced: Vec<Value>,
    pub skipped: Vec<Value>,
    pub merged: Vec<PathBuf>,
    pub not_removed: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recently_deleted: Vec<Value>,
    pub partly_removed: Vec<Value>,
    pub left_in_target: Vec<PathBuf>,
    pub failed: Option<Value>,
    pub partial: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Value>,
}

impl TransferAnswer {
    fn warn_after_effect(&mut self, path: &Path, action: &str, error: io::Error) {
        self.warnings
            .push(json!({"path":path,"message":format!("{action}: {error}")}));
    }

    fn settle_departure(
        &mut self,
        journal: &mut Option<&mut dyn DepartureJournal>,
        receipt: Option<&str>,
        path: &Path,
        result: io::Result<Value>,
    ) -> crate::CoreResult<()> {
        if let (Some(journal), Some(receipt)) = (journal.as_deref_mut(), receipt) {
            let recorded = result
                .as_ref()
                .cloned()
                .map_err(|error| io::Error::new(error.kind(), error.to_string()));
            if let Err(error) = journal.finish(receipt, recorded) {
                self.warn_after_effect(path, "Could not finish the departure receipt", error);
            }
        }
        result.map(|_| ()).map_err(Into::into)
    }
}

/// The Host journals each original released across a place boundary.
pub trait DepartureJournal {
    fn begin(&mut self, source: &Path, from: Option<&str>, to: Option<&str>) -> io::Result<String>;
    fn finish(&mut self, receipt: &str, result: io::Result<Value>) -> io::Result<()>;
}
