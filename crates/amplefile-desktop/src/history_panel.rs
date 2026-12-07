//! Restore actions pin their original Connected Folder and version. A later
//! selection cannot redirect an in-flight restore or its Undo.
use super::*;
use amplefile_host::{HostClient, WindowAction};
use chrono::{DateTime, Local};
use std::io;

#[derive(Clone, Hash, Eq, PartialEq)]
pub(super) enum Restore {
    Folder {
        scope: String,
        checkpoint: String,
    },
    File {
        scope: String,
        path: PathBuf,
        version: String,
    },
}
impl Restore {
    fn scope(&self) -> &str {
        match self {
            Self::Folder { scope, .. } | Self::File { scope, .. } => scope,
        }
    }
    fn act(self) -> WindowAction {
        match self {
            Self::Folder { scope, checkpoint } => WindowAction::RestoreHistory {
                folder: scope,
                version: checkpoint,
                path: None,
            },
            Self::File {
                scope,
                path,
                version,
            } => WindowAction::RestoreHistory {
                folder: scope,
                path: Some(path),
                version,
            },
        }
    }
}
pub(super) struct Row {
    pub title: String,
    pub detail: String,
    pub label: &'static str,
    pub restore: Option<Restore>,
}
fn title(raw: &str) -> String {
    match raw {
        "Before turn" | "Before Assistant turn" | "pre_turn" => "Before a Worker reply",
        "After turn" | "After Assistant turn" | "post_turn" => "After a Worker reply",
        "Manual Restore Point" | "manual" => "Saved by you",
        v if v.starts_with("Before restoring cp-") => "Before restoring",
        v => v,
    }
    .to_string()
}
fn when(value: &str) -> String {
    DateTime::parse_from_rfc3339(value)
        .map(|t| {
            t.with_timezone(&Local)
                .format("%b %-d, %Y at %-I:%M %p")
                .to_string()
        })
        .unwrap_or_else(|_| value.to_owned())
}
pub(super) fn read(
    state: &Path,
    folder: &ConnectedFolder,
    selected: Option<&Path>,
) -> io::Result<Vec<Row>> {
    if let Some(path) = selected {
        let versions = amplefile_core::list_file_versions(state, folder, path)?;
        let mut current = if versions.is_empty() {
            None
        } else {
            amplefile_core::current_version_hash(state, folder, path)
                .ok()
                .flatten()
        };
        return Ok(versions
            .into_iter()
            .map(|v| {
                let is_current = current.as_ref() == Some(&v.hash_sha256);
                if is_current {
                    current = None;
                }
                Row {
                    title: title(v.checkpoint_label.as_deref().unwrap_or("Saved version")),
                    detail: format!("{} · {}", when(&v.captured_at), places::bytes(v.size_bytes)),
                    label: if is_current { "Current" } else { "Restore" },
                    restore: (!is_current).then(|| Restore::File {
                        scope: folder.id.clone(),
                        path: path.into(),
                        version: v.hash_sha256,
                    }),
                }
            })
            .collect());
    }
    Ok(amplefile_core::list_checkpoints(state, &folder.root)?
        .into_iter()
        .map(|c| {
            let title = title(c.label.as_deref().unwrap_or(&c.reason));
            Row {
                label: if title.starts_with("Before ") {
                    "Undo"
                } else {
                    "Restore"
                },
                title,
                detail: format!(
                    "{} · {} {}",
                    when(&c.created_at),
                    c.file_count,
                    if c.file_count == 1 { "file" } else { "files" }
                ),
                restore: Some(Restore::Folder {
                    scope: folder.id.clone(),
                    checkpoint: c.checkpoint_id,
                }),
            }
        })
        .collect())
}
impl FileManager {
    pub(super) fn restore_history(&mut self, target: Restore, w: &Window, cx: &mut Context<Self>) {
        if self.chat.restoring || self.folder.as_ref().is_none_or(|f| f.id != target.scope()) {
            return;
        }
        let jobs = self.edits.jobs.clone();
        if let Some(j) = &jobs
            && !j.update(cx, |j, _| j.undo.begin())
        {
            return;
        }
        self.chat.restoring = true;
        self.chat.error = None;
        cx.notify();
        let scope = target.scope().to_string();
        let state = self.state.clone();
        let was_undo = self.chat.history_undo.as_ref() == Some(&target);
        let consumed = was_undo.then_some(self.chat.history_undo_token).flatten();
        let work = cx
            .background_executor()
            .spawn(async move { HostClient::connect(&state)?.window_action(target.act()) });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            if let Some(j) = &jobs {
                let _ = j.update(cx, |j, cx| {
                    j.undo
                        .external_restore(result.as_ref().ok(), consumed, was_undo);
                    j.next_reversal(cx)
                });
            }
            let _ = this.update_in(cx, |this, w, cx| {
                if this.folder.as_ref().is_none_or(|f| f.id != scope) {
                    return;
                }
                this.chat.restoring = false;
                match result {
                    Ok(value) => {
                        this.chat.history_undo_token = value["fileUndo"]["token"]
                            .as_str()
                            .and_then(|s| Uuid::parse_str(s).ok());
                        this.chat.history_undo =
                            value["safetyCheckpointId"]
                                .as_str()
                                .map(|id| Restore::Folder {
                                    scope,
                                    checkpoint: id.into(),
                                });
                        this.operation_notice = Some("Restored from History.".into());
                        this.load(w, cx);
                        this.show_history(cx);
                    }
                    Err(e) => this.chat.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
