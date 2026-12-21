use super::*;
use crate::attachments::Draft;
use amplefile_host::desktop_chat_draft_path;
use gpui_component::input::{InputState, Position, RopeExt};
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
    preferences::read_session(&desktop_chat_draft_path(state, &key.0, &key.1))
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
            || (self.agent && self.chat.tab != crate::chat::PanelTab::Chat)
        {
            return;
        }
        self.chat.draft_write = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            let _ = view.update(cx, |v, cx| {
                if v.chat.tab == crate::chat::PanelTab::Chat {
                    v.flush_chat_draft(cx);
                } else if !v.agent {
                    cx.emit(crate::tabs::TabEvent::FolderDraftChanged);
                }
            });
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

/// Keep insertion points in memory. A draft edited in another window or
/// changed by a queued message should start at the end of its new text.
#[derive(Default)]
pub(super) struct Carets(HashMap<(String, String), (gpui_component::input::Rope, Position)>);

impl Carets {
    pub(super) fn save(&mut self, key: &(String, String), input: &InputState) {
        self.0.remove(key);
        if input.cursor() < input.text().len() {
            self.0
                .insert(key.clone(), (input.text().clone(), input.cursor_position()));
        }
    }

    pub(super) fn take(&mut self, key: &(String, String), text: &str) -> Option<Position> {
        self.0
            .remove(key)
            .filter(|(old, _)| old == text)
            .map(|(_, pos)| pos)
    }
}

/// A restored field is initialized without edits or an undo entry. GPUI's
/// cursor setter also focuses the field, so wait until it actually receives
/// focus. Respect a position already chosen with the pointer.
pub(super) fn place_caret(
    input: &Entity<InputState>,
    position: Option<Position>,
    w: &mut Window,
    cx: &mut Context<FileManager>,
) {
    input.update(cx, |state, cx| {
        let text = state.text();
        if text.len() == 0 {
            return;
        }
        let position = position.unwrap_or_else(|| text.offset_to_position(text.len()));
        let mut initial = Some((text.clone(), position));
        let focus = state.focus_handle(cx);
        cx.on_focus(&focus, w, move |input, w, cx| {
            if let Some((original, position)) = initial.take()
                && input.cursor() == 0
                && input.text() == &original
            {
                input.set_cursor_position(position, w, cx);
            }
        })
        .detach();
    });
}

/// Drafts and the last open Chat are retained separately for each folder.
#[derive(Default)]
pub(super) struct Drafts {
    pub(super) carets: Carets,
    pub(crate) folder_ids: HashMap<(String, PathBuf), String>,
    pub(crate) by_chat: HashMap<(String, String), attachments::Draft>,
    pub(crate) last_chat: HashMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_component::input::Rope;

    #[test]
    fn a_caret_belongs_to_the_same_folder_chat_and_unchanged_text() {
        let mut carets = Carets::default();
        let key = ("harbor".to_owned(), "morning".to_owned());
        let draft = "第一班\n🧭 East";
        let pos = Position::new(1, 2);
        carets.0.insert(key.clone(), (Rope::from_str(draft), pos));
        assert_eq!(
            carets.take(&("stage".into(), "morning".into()), draft),
            None
        );
        assert_eq!(carets.take(&("harbor".into(), "night".into()), draft), None);
        assert_eq!(carets.take(&key, draft), Some(pos));
        assert_eq!(carets.take(&key, draft), None);
        carets.0.insert(key.clone(), (Rope::from_str(draft), pos));
        assert_eq!(carets.take(&key, "第一班\n🧭 West"), None);
        assert_eq!(carets.take(&key, draft), None);
    }
}
