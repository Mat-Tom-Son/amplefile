use super::*;
use crate::attachments::Draft;
use amplefile_host::desktop_chat_draft_path;
use std::io;

pub(super) fn write(state: &Path, key: &(String, String), draft: Option<&Draft>) -> io::Result<()> {
    let file = desktop_chat_draft_path(state, &key.0, &key.1);
    match draft.filter(|d| !d.text.is_empty() || !d.items.is_empty()) {
        Some(value) => preferences::write(&file, value),
        None => match std::fs::remove_file(&file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        },
    }
}

pub(super) fn read(state: &Path, key: &(String, String)) -> Option<Draft> {
    preferences::read(&desktop_chat_draft_path(state, &key.0, &key.1))
        .ok()
        .flatten()
}

impl FileManager {
    pub(super) fn schedule_draft_write(&mut self, cx: &mut Context<Self>) {
        self.update_agent_draft_presence(cx);
        self.refresh_folder_suggestions(cx);
        self.invalidate_composer_hint(cx);
        if self.agent_send_pending()
            || self.chat.id.is_empty()
            || self.chat.child.is_some()
            || self.chat.tab != crate::chat::PanelTab::Chat
        {
            return;
        }
        self.chat.draft_write = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            let _ = view.update(cx, |v, cx| v.flush_chat_draft(cx));
        }));
    }

    pub(super) fn flush_chat_draft(&self, cx: &App) {
        if self.agent_send_pending()
            || self.chat.id.is_empty()
            || self.chat.child.is_some()
            || self.chat.tab != crate::chat::PanelTab::Chat
        {
            return;
        }
        let Some((root, scope)) = self.chat_context() else {
            return;
        };
        // Another tab or the CLI may have moved this Chat to Recently Deleted.
        if !self.is_agent_new_draft()
            && !root
                .join(".amplefile/conversations")
                .join(format!("{}.jsonl", self.chat.id))
                .is_file()
        {
            return;
        }
        let draft = Draft {
            text: self.chat.input.read(cx).value().to_string(),
            items: self.chat.refs.items.clone(),
        };
        if let Err(error) = write(&self.state, &(scope, self.chat.id.clone()), Some(&draft)) {
            eprintln!("Could not save the Chat draft: {error}");
        }
    }
}

/// Drafts and the last open Chat are retained separately for each folder.
#[derive(Default)]
pub(super) struct Drafts {
    pub(crate) folder_ids: HashMap<PathBuf, String>,
    pub(crate) by_chat: HashMap<(String, String), attachments::Draft>,
    pub(crate) last_chat: HashMap<String, String>,
}
