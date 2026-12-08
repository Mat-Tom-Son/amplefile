use crate::{FileManager, chat::PanelTab};
use amplefile_engine::ModelChoice;
use amplefile_host::{FolderSuggestions, HostClient};
use gpui::Context;
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) struct Reading {
    folder: String,
    path: PathBuf,
    model: Option<ModelChoice>,
    cancel: Arc<AtomicBool>,
    answer: FolderSuggestions,
}
impl Drop for Reading {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl FileManager {
    pub(super) fn sync_folder_suggestions(&mut self, cx: &mut Context<Self>) {
        let eligible = self.front_tab
            && self.panel
            && self.special.is_none()
            && !self.agent
            && self.chat.tab == PanelTab::Info
            && self.selected.is_empty()
            && !self.search.open
            && self.visible_tour().is_none();
        let Some(folder) = self.folder.as_ref().filter(|_| eligible) else {
            self.extras.suggestion_read = None;
            return;
        };
        let model = &self.chat.models.selected;
        let Ok(relative) = self.path.strip_prefix(&folder.root) else {
            self.extras.suggestion_read = None;
            return;
        };
        if self
            .extras
            .suggestion_read
            .as_ref()
            .is_some_and(|s| s.folder == folder.id && s.path == relative && &s.model == model)
        {
            return;
        }
        let folder = folder.id.clone();
        let relative = relative.to_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        self.extras.suggestion_read = Some(Reading {
            folder: folder.clone(),
            path: relative.clone(),
            model: model.clone(),
            cancel: cancel.clone(),
            answer: Default::default(),
        });
        let state = self.state.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |manager, cx| {
            executor.timer(Duration::from_millis(600)).await;
            if cancel.load(Ordering::Acquire) {
                return;
            }
            let stop = cancel.clone();
            let result = executor
                .spawn(async move {
                    HostClient::launch(&state)?.folder_suggestions(folder, relative, &stop)
                })
                .await;
            let _ = manager.update(cx, |view, cx| {
                if let Some(read) = view.extras.suggestion_read.as_mut()
                    && Arc::ptr_eq(&cancel, &read.cancel)
                    && let Ok(answer) = result
                {
                    if !answer.suggestions.is_empty() {
                        view.extras.tour_suggestions = Some((
                            read.folder.clone(),
                            view.path.clone(),
                            answer.suggestions.clone(),
                        ));
                    }
                    read.answer = answer;
                    cx.notify();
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
