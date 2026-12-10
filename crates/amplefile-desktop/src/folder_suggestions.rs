use crate::{ConnectedFolder, FileManager, chat::PanelTab};
use amplefile_host::{FolderSuggestions, HostClient};
use gpui::{App, Context, Global};
use serde_json::Value;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, PartialEq, Eq)]
struct Location {
    folder: String,
    root: PathBuf,
    path: PathBuf,
}

impl Location {
    fn matches(&self, folder: &ConnectedFolder, path: &Path) -> bool {
        self.folder == folder.id && self.root == folder.root && self.path == path
    }
}

#[derive(Default)]
struct CompletedSuggestions(VecDeque<(Location, FolderSuggestions)>);
impl Global for CompletedSuggestions {}

impl CompletedSuggestions {
    fn get(&self, folder: &ConnectedFolder, path: &Path) -> Option<&FolderSuggestions> {
        self.0
            .iter()
            .find(|(key, _)| key.matches(folder, path))
            .map(|(_, answer)| answer)
    }

    fn store(&mut self, location: Location, answer: FolderSuggestions) {
        self.0.retain(|(key, _)| key != &location);
        self.0.truncate(63);
        self.0.push_front((location, answer));
    }
}

pub(super) fn model_settings_changed(cx: &mut App) {
    cx.default_global::<CompletedSuggestions>().0.clear();
}

pub(super) struct Reading {
    location: Location,
    cancel: Arc<AtomicBool>,
    answer: FolderSuggestions,
}
impl Drop for Reading {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl FileManager {
    fn suggestion_scope(&self) -> Option<(&ConnectedFolder, &Path)> {
        let folder = self.folder.as_ref()?;
        Some((folder, self.path.strip_prefix(&folder.root).ok()?))
    }

    pub(super) fn completed_suggestions<'a>(&self, cx: &'a App) -> Option<&'a FolderSuggestions> {
        let (folder, relative) = self.suggestion_scope()?;
        cx.try_global::<CompletedSuggestions>()?
            .get(folder, relative)
    }

    pub(super) fn refresh_folder_suggestions(&mut self, cx: &mut Context<Self>) {
        let eligible = self.front_tab
            && self.panel
            && self.special.is_none()
            && !self.agent
            && self.chat.tab == PanelTab::Info
            && self.selected.is_empty()
            && self.chat.refs.items.is_empty()
            && !self.chat.has_message
            && !self.search.has_query
            && self.tour.step.is_none();
        let Some((folder, relative)) = eligible.then(|| self.suggestion_scope()).flatten() else {
            self.extras.suggestion_read = None;
            return;
        };
        if self
            .extras
            .suggestion_read
            .as_ref()
            .is_some_and(|s| s.location.matches(folder, relative))
        {
            return;
        }
        let cached = self.completed_suggestions(cx).cloned();
        let warm = cached.is_some();
        let folder_id = folder.id.clone();
        let relative = relative.to_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        self.extras.suggestion_read = Some(Reading {
            location: Location {
                folder: folder_id.clone(),
                root: folder.root.clone(),
                path: relative.clone(),
            },
            cancel: cancel.clone(),
            answer: cached.unwrap_or_default(),
        });
        let state = self.state.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |manager, cx| {
            if !warm {
                executor.timer(Duration::from_millis(600)).await;
            }
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let stop = cancel.clone();
            let result = executor
                .spawn(async move {
                    HostClient::launch(&state)?.folder_suggestions(folder_id, relative, &stop)
                })
                .await;
            let _ = manager.update(cx, |view, cx| {
                if let Some(read) = view.extras.suggestion_read.as_mut()
                    && Arc::ptr_eq(&cancel, &read.cancel)
                    && let Ok(answer) = result
                    && (!answer.suggestions.is_empty() || answer.template_ids.is_some())
                {
                    cx.default_global::<CompletedSuggestions>()
                        .store(read.location.clone(), answer.clone());
                    if read.answer != answer {
                        read.answer = answer;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
    pub(super) fn suggested_requests(&self) -> Vec<String> {
        let (count, first) = self.reference_summary();
        if count > 1 {
            return vec!["Summarize each".into(), "Put these in a folder".into()];
        }
        if let Some((_, folder)) = first {
            return if folder {
                vec!["What’s in here?".into(), "Organize this folder".into()]
            } else {
                vec!["Summarize".into(), "Suggest a name".into()]
            };
        }
        if self.selected.is_empty()
            && let Some(read) = &self.extras.suggestion_read
            && !read.answer.suggestions.is_empty()
        {
            return read.answer.suggestions.clone();
        }
        vec!["What’s in here?".into(), "Organize this folder".into()]
    }

    pub(super) fn suggested_automations(&self) -> Vec<&Value> {
        let rows = &self.extras.templates;
        let mut shown: Vec<_> = rows.iter().filter(|t| t["existing"] == true).collect();
        if let Some(ids) = self
            .extras
            .suggestion_read
            .as_ref()
            .and_then(|s| s.answer.template_ids.as_ref())
        {
            shown.extend(ids.iter().filter_map(|id| {
                rows.iter()
                    .find(|row| row["templateId"].as_str() == Some(id) && row["existing"] != true)
            }));
        } else {
            shown.extend(rows.iter().filter(|row| row["existing"] != true));
        }
        shown
    }
}
