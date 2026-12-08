use super::*;
use crate::attachments::Draft;
use sha2::{Digest, Sha256};
use std::io;

fn path(state: &Path, key: &(String, String)) -> PathBuf {
    let mut hash = Sha256::new();
    hash.update(key.0.as_bytes());
    hash.update([0]);
    hash.update(key.1.as_bytes());
    state
        .join("native-window/chat-drafts")
        .join(format!("{:x}.json", hash.finalize()))
}

pub(super) fn write(state: &Path, key: &(String, String), draft: Option<&Draft>) -> io::Result<()> {
    let file = path(state, key);
    match draft.filter(|d| !d.text.is_empty() || !d.items.is_empty()) {
        Some(value) => preferences::write(&file, value),
        None => match std::fs::remove_file(&file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        },
    }
}

pub(super) fn read(state: &Path, key: &(String, String)) -> Option<Draft> {
    preferences::read(&path(state, key)).ok().flatten()
}

impl FileManager {
    pub(super) fn schedule_draft_write(&mut self, cx: &mut Context<Self>) {
        if self.agent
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
        if self.agent
            || self.chat.id.is_empty()
            || self.chat.child.is_some()
            || self.chat.tab != crate::chat::PanelTab::Chat
        {
            return;
        }
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        let draft = Draft {
            text: self.chat.input.read(cx).value().to_string(),
            items: self.chat.refs.items.clone(),
        };
        if let Err(error) = write(&self.state, &(scope, self.chat.id.clone()), Some(&draft)) {
            eprintln!("Could not save the Chat draft: {error}");
        }
    }
}
