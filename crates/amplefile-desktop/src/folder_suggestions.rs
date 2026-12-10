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
        let folder = self.nav.folder.as_ref()?;
        Some((folder, self.nav.path.strip_prefix(&folder.root).ok()?))
    }

    pub(super) fn completed_suggestions<'a>(&self, cx: &'a App) -> Option<&'a FolderSuggestions> {
        let (folder, relative) = self.suggestion_scope()?;
        cx.try_global::<CompletedSuggestions>()?
            .get(folder, relative)
    }

    pub(super) fn refresh_folder_suggestions(&mut self, cx: &mut Context<Self>) {
        let panel = &mut self.inspector.folder_panel;
        if self.agent
            || (self.chat.tab != PanelTab::Info && panel.suggestion_read.is_none())
            || std::mem::replace(&mut panel.suggestion_update_queued, true)
        {
            return;
        }
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |view, cx| {
                view.inspector.folder_panel.suggestion_update_queued = false;
                view.update_folder_suggestions(cx);
            });
        });
    }

    fn update_folder_suggestions(&mut self, cx: &mut Context<Self>) {
        let eligible = self.nav.front_tab
            && self.inspector.visible
            && self.nav.special.is_none()
            && self.chat.tab == PanelTab::Info
            && self.browser.selected.is_empty()
            && self.chat.refs.items.is_empty()
            && !self.chat.has_message
            && !self.search.has_query
            && self.chrome.tour.step.is_none();
        let Some((folder, relative)) = eligible.then(|| self.suggestion_scope()).flatten() else {
            self.inspector.folder_panel.suggestion_read = None;
            return;
        };
        if self
            .inspector
            .folder_panel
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
        self.inspector.folder_panel.suggestion_read = Some(Reading {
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
                let matches = view
                    .inspector
                    .folder_panel
                    .suggestion_read
                    .as_ref()
                    .is_some_and(|read| Arc::ptr_eq(&cancel, &read.cancel));
                if !matches {
                    return;
                }
                match result {
                    Ok(answer)
                        if !answer.suggestions.is_empty() || answer.template_ids.is_some() =>
                    {
                        if let Some(read) = view.inspector.folder_panel.suggestion_read.as_mut() {
                            cx.default_global::<CompletedSuggestions>()
                                .store(read.location.clone(), answer.clone());
                            if read.answer != answer {
                                read.answer = answer;
                                cx.notify();
                            }
                        }
                    }
                    Ok(_) | Err(_) if !warm => {
                        view.inspector.folder_panel.suggestion_read = None;
                    }
                    Ok(_) | Err(_) => {}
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
        if self.browser.selected.is_empty()
            && let Some(read) = &self.inspector.folder_panel.suggestion_read
            && !read.answer.suggestions.is_empty()
        {
            return read.answer.suggestions.clone();
        }
        vec!["What’s in here?".into(), "Organize this folder".into()]
    }

    pub(super) fn suggested_automations(&self) -> Vec<&Value> {
        let rows = &self.inspector.folder_panel.templates;
        let mut shown: Vec<_> = rows.iter().filter(|t| t["existing"] == true).collect();
        if let Some(ids) = self
            .inspector
            .folder_panel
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
