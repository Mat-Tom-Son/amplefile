//! Restore actions pin their original Connected Folder and version. A later
//! selection cannot redirect an in-flight restore or its Undo.
use super::*;
use crate::{
    appearance::{rgb, theme::Color},
    controls::Button,
    semantics::Description,
    views::{caption, row},
};
use amplefile_desktop::ui::tokens::{
    HISTORY_UNDO_BOTTOM, RADIUS_PANEL_NOTICE, SPACE_9, SPACE_10, SPACE_24,
};
use amplefile_host::{HostClient, WindowAction};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate};
use gpui_component::Disableable;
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
    pub date: String,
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
        .map(|time| date_label(time.with_timezone(&Local), Local::now().date_naive()))
        .unwrap_or_default()
}

fn date_label(local: DateTime<Local>, today: NaiveDate) -> String {
    let date = local.date_naive();
    let monday =
        today.checked_sub_days(Days::new(u64::from(today.weekday().num_days_from_monday())));
    let time = local.format("%-I:%M %p");
    if date >= today {
        format!("Today at {time}")
    } else if Some(date) == today.pred_opt() {
        format!("Yesterday at {time}")
    } else if monday.is_some_and(|monday| date >= monday) {
        format!("{} at {time}", local.format("%A"))
    } else {
        local
            .format(if date.year() == today.year() {
                "%b %-d"
            } else {
                "%b %-d, %Y"
            })
            .to_string()
    }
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
                    date: when(&v.captured_at),
                    detail: places::bytes(v.size_bytes),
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
    Ok(
        amplefile_core::list_recent_checkpoints(state, &folder.root, 50)?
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
                    date: when(&c.created_at),
                    detail: format!(
                        "{} {}",
                        c.file_count,
                        if c.file_count == 1 { "file" } else { "files" }
                    ),
                    restore: Some(Restore::Folder {
                        scope: folder.id.clone(),
                        checkpoint: c.checkpoint_id,
                    }),
                }
            })
            .collect(),
    )
}
impl FileManager {
    pub(super) fn restore_history(&mut self, target: Restore, w: &Window, cx: &mut Context<Self>) {
        if self.chat.restoring
            || self
                .nav
                .folder
                .as_ref()
                .is_none_or(|f| f.id != target.scope())
        {
            return;
        }
        let jobs = self.browser.name_editor.jobs.clone();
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
        let notice = if let Restore::File { path, .. } = &target {
            format!("Restored {}", places::folder_name(path))
        } else {
            self.chat
                .history
                .iter()
                .find(|row| row.restore.as_ref() == Some(&target))
                .map_or_else(
                    || "Restored from History.".into(),
                    |row| {
                        if row.label == "Undo" {
                            let action = row.title.strip_prefix("Before ").unwrap_or(&row.title);
                            format!("Undid {}", action.strip_prefix("a ").unwrap_or(action))
                        } else {
                            format!("Restored “{}”", row.title)
                        }
                    },
                )
        };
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
                if this.nav.folder.as_ref().is_none_or(|f| f.id != scope) {
                    return;
                }
                this.chat.restoring = false;
                match result {
                    Ok(value) => {
                        this.chat.history_undo_token = value["fileUndo"]["token"]
                            .as_str()
                            .and_then(|s| Uuid::parse_str(s).ok());
                        this.chat.history_undo = (!was_undo)
                            .then(|| {
                                value["safetyCheckpointId"]
                                    .as_str()
                                    .map(|id| Restore::Folder {
                                        scope,
                                        checkpoint: id.into(),
                                    })
                            })
                            .flatten();
                        if was_undo {
                            this.chat.history_toast = None;
                        } else {
                            this.show_history_toast(notice, cx);
                        }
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

    fn show_history_toast(&mut self, text: String, cx: &mut Context<Self>) {
        let id = Uuid::new_v4();
        self.chat.history_toast = Some((id, text));
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(8))
                .await;
            let _ = view.update(cx, |v, cx| {
                if v.chat
                    .history_toast
                    .as_ref()
                    .is_some_and(|(current, _)| *current == id)
                {
                    v.chat.history_toast = None;
                    v.chat.history_undo = None;
                    v.chat.history_undo_token = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn history_toast(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let (_, text) = self.chat.history_toast.as_ref()?;
        let content = row()
            .absolute()
            .right(SPACE_24)
            .bottom(HISTORY_UNDO_BOTTOM)
            .gap(SPACE_10)
            .border_1()
            .border_color(rgb(Color::Border))
            .rounded(RADIUS_PANEL_NOTICE)
            .bg(rgb(Color::Card))
            .shadow_lg()
            .p(SPACE_9)
            .child(caption(text.clone()))
            .children(self.chat.history_undo.clone().map(|restore| {
                Button::new("undo-history-toast")
                    .compact()
                    .ghost()
                    .label("Undo")
                    .accessible()
                    .disabled(self.chat.restoring)
                    .on_click(cx.listener(move |v, _, w, cx| {
                        if v.chat.history_undo.as_ref() == Some(&restore) {
                            v.restore_history(restore.clone(), w, cx);
                        }
                    }))
            }));
        Some(
            Description::new("history-toast", accesskit::Role::Status, text.clone())
                .properties(|node| node.set_live(accesskit::Live::Polite))
                .wrap(content),
        )
    }
}

impl super::chat::ChatPanel {
    pub(super) fn visible_history(&self) -> usize {
        if self.history.len() <= 6 || self.history_expanded {
            self.history.len()
        } else {
            5
        }
    }
    pub(super) fn history_disclosure(&self) -> Option<String> {
        (self.history.len() > 6).then(|| {
            if self.history_expanded {
                "Show Less".into()
            } else {
                format!("Show {} More", self.history.len() - 5)
            }
        })
    }
}
impl FileManager {
    pub(super) fn history_file(&self) -> Option<&Path> {
        if let Some((path, kind)) = self.search.inspected_path() {
            let folder = self.nav.folder.as_ref()?;
            if kind != amplefile_core::EntryKind::File
                || self.sidebar.folders.iter().any(|other| {
                    other.id != folder.id
                        && other.root.starts_with(&folder.root)
                        && path.starts_with(&other.root)
                })
            {
                return None;
            }
            return path.strip_prefix(&folder.root).ok();
        }
        if self.browser.selected.len() != 1 {
            return None;
        }
        let path = self.browser.selected.first()?;
        let entry = self
            .browser
            .entries
            .iter()
            .find(|e| e.path == *path && e.kind == amplefile_core::EntryKind::File)?;
        entry
            .path
            .strip_prefix(&self.nav.folder.as_ref()?.root)
            .ok()
    }

    pub(super) fn toggle_history(&mut self, cx: &mut Context<Self>) {
        self.chat.history_expanded = !self.chat.history_expanded;
        cx.notify();
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct WorkerReceipt {
    #[serde(skip)]
    marked: std::collections::HashSet<PathBuf>,
    pub before_checkpoint_id: String,
    pub after_checkpoint_id: String,
    settled_at: String,
    #[serde(default)]
    added: Vec<PathBuf>,
    #[serde(default)]
    changed: Vec<PathBuf>,
    #[serde(default)]
    moved: Vec<ReceiptMove>,
    #[serde(default)]
    removed: Vec<PathBuf>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReceiptMove {
    to_path: PathBuf,
}

fn dismissed_path(state: &Path, folder: &str) -> PathBuf {
    state
        .join("native-window")
        .join("worker-changes-done")
        .join(format!("{folder}.json"))
}

impl WorkerReceipt {
    pub(super) fn load(state: &Path, folder: &str) -> io::Result<Option<Self>> {
        let value = HostClient::connect(state)?.window_action(WindowAction::WorkerChanges {
            folder: folder.to_owned(),
        })?;
        let Some(mut receipt) = serde_json::from_value::<Option<Self>>(value)? else {
            return Ok(None);
        };
        let dismissed = crate::preferences::read::<String>(&dismissed_path(state, folder))?;
        let recent = DateTime::parse_from_rfc3339(&receipt.settled_at)
            .is_ok_and(|t| chrono::Utc::now() - t.to_utc() < chrono::Duration::hours(24));
        if !recent
            || receipt.count() == 0
            || dismissed.as_ref() == Some(&receipt.before_checkpoint_id)
        {
            return Ok(None);
        }
        receipt.marked = receipt
            .files()
            .filter(|(_, verb)| *verb != "Removed")
            .flat_map(|(p, _)| {
                p.ancestors()
                    .take_while(|p| !p.as_os_str().is_empty())
                    .map(Path::to_owned)
            })
            .collect();
        Ok(Some(receipt))
    }
    pub(super) fn count(&self) -> usize {
        self.added.len() + self.moved.len() + self.changed.len() + self.removed.len()
    }
    pub(super) fn summary(&self) -> String {
        [
            (self.added.len(), "added"),
            (self.moved.len(), "moved"),
            (self.changed.len() + self.removed.len(), "changed"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, key)| format!("{n} {key}"))
        .collect::<Vec<_>>()
        .join(" · ")
    }
    pub(super) fn time_label(&self) -> String {
        when(&self.settled_at)
    }
    pub(super) fn files(&self) -> impl Iterator<Item = (&Path, &'static str)> {
        self.added
            .iter()
            .map(|p| (p.as_path(), "Added"))
            .chain(self.moved.iter().map(|m| (m.to_path.as_path(), "Moved")))
            .chain(self.changed.iter().map(|p| (p.as_path(), "Changed")))
            .chain(self.removed.iter().map(|p| (p.as_path(), "Removed")))
    }
}
impl FileManager {
    pub(super) fn visible_worker_receipt(&self) -> Option<&WorkerReceipt> {
        self.chat.worker_changes.as_ref().filter(|_| {
            self.browser.selected.is_empty()
                && !self.search.has_query
                && self.chat.other_workers.is_empty()
                && self.chat.running().is_none()
        })
    }

    pub(super) fn worker_changed(&self, path: &Path) -> bool {
        if self.nav.special.is_some() {
            return false;
        }
        self.chat
            .worker_changes
            .as_ref()
            .zip(self.nav.folder.as_ref())
            .is_some_and(|(receipt, folder)| {
                path.strip_prefix(&folder.root)
                    .is_ok_and(|p| receipt.marked.contains(p))
                    && self.chat.other_workers.is_empty()
                    && self.chat.running().is_none()
            })
    }

    /// The same receipt supplies the badges in either file view and the History
    /// card. Load once when entering a folder and refresh after a settled turn.
    pub(super) fn refresh_worker_receipt(&mut self, force: bool, cx: &mut Context<Self>) {
        let scope = self
            .nav
            .folder
            .as_ref()
            .filter(|_| !self.agent && self.nav.special.is_none())
            .map(|f| f.id.clone());
        if self.chat.receipt_scope == scope {
            if !force {
                return;
            }
        } else {
            self.chat.worker_changes = None;
            self.chat.receipt_scope = scope.clone();
            self.chat.other_workers.clear();
        }
        self.chat.receipt_ticket += 1;
        let ticket = self.chat.receipt_ticket;
        let Some(scope) = scope else { return };
        let state = self.state.clone();
        let fetch = cx
            .background_executor()
            .spawn(async move { WorkerReceipt::load(&state, &scope) });
        cx.spawn(async move |this, cx| {
            let result = fetch.await;
            let _ = this.update(cx, |this, cx| {
                if this.chat.receipt_ticket != ticket {
                    return;
                }
                match result {
                    Ok(receipt) => this.chat.worker_changes = receipt,
                    Err(error) if this.chat.tab == super::chat::PanelTab::History => {
                        this.chat.error = Some(format!("Couldn’t load Worker changes. {error}"))
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn dismiss_worker_receipt(&mut self, cx: &mut Context<Self>) {
        if let (Some(receipt), Some(folder)) = (&self.chat.worker_changes, &self.nav.folder) {
            match crate::preferences::write(
                &dismissed_path(&self.state, &folder.id),
                &receipt.before_checkpoint_id,
            ) {
                Ok(()) => {
                    self.chat.receipt_ticket += 1;
                    self.chat.worker_changes = None
                }
                Err(error) => self.chat.error = Some(error.to_string()),
            }
            cx.notify()
        }
    }
    pub(super) fn reveal_inspected_file(
        &mut self,
        relative: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return;
        }
        let Some(folder) = self.nav.folder.as_ref() else {
            return;
        };
        let path = folder.root.join(relative);
        if path.parent() == Some(self.nav.path.as_path()) {
            if let Some(index) = self.browser.entries.iter().position(|e| e.path == path) {
                self.select(index, false, false, window, cx);
            }
        } else if let Some(parent) = path.parent().map(Path::to_path_buf) {
            self.nav.reveal_on_load = Some(path);
            self.go(parent, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone as _;

    #[test]
    fn folder_history_keeps_the_newest_fifty_checkpoints() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("folder");
        let state = directory.path().join("state");
        std::fs::create_dir(&root)?;
        let folder = amplefile_core::Registry::connect(&state, &root)?;
        for i in 0..53 {
            std::fs::write(root.join("revision.txt"), i.to_string())?;
            amplefile_core::save_checkpoint(&state, &folder, Some(&format!("Revision {i:02}")))?;
        }
        let rows = read(&state, &folder, None)?;
        let recorded = amplefile_core::list_checkpoints(&state, &root)?;
        assert_eq!(rows.len(), 50);
        assert_eq!(
            rows.last().map(|row| &row.title),
            recorded[49].label.as_ref()
        );
        assert!(rows.iter().any(|row| row.title == "Revision 52"));
        Ok(())
    }

    #[test]
    fn history_dates_follow_the_release_calendar_week() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        for ((year, month, day), expected) in [
            ((2026, 12, 10), "Today at 3:18 PM"),
            ((2026, 12, 9), "Yesterday at 3:18 PM"),
            ((2026, 12, 7), "Monday at 3:18 PM"),
            ((2026, 12, 6), "Dec 6"),
            ((2025, 12, 1), "Dec 1, 2025"),
        ] {
            assert_eq!(
                date_label(
                    Local.with_ymd_and_hms(year, month, day, 15, 18, 0).unwrap(),
                    today
                ),
                expected
            );
        }
    }
}
