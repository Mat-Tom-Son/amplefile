//! GPUI closes the native popover on blur. Keep its transient editing state
//! with the profile so a popover-only desktop can exit and reopen it too.
use super::*;

const SESSION: &str = "native-window/agent-popover.json";

#[derive(Default, serde::Deserialize, serde::Serialize)]
pub(super) struct Session {
    history: Option<HistorySession>,
    #[serde(default)]
    incoming_drafts: Vec<String>,
    references: Vec<PendingReferences>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct HistorySession {
    search: String,
    edit: Option<HistoryEdit>,
    title: String,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(super) struct PendingReferences {
    pub id: Uuid,
    pub chat: String,
    pub items: Vec<String>,
}

pub(super) fn read(state: &Path) -> Session {
    preferences::read(&state.join(SESSION))
        .ok()
        .flatten()
        .unwrap_or_default()
}

impl FileManager {
    pub(super) fn save_agent_session(&mut self, cx: &App) {
        if self.chat.agent_state.loading_chat || self.chat.agent_state.load_error.is_some() {
            return;
        }
        let session = Session {
            history: self
                .chat
                .agent_history
                .as_ref()
                .filter(|history| history.open)
                .map(|history| HistorySession {
                    search: history.query.read(cx).value().to_string(),
                    edit: history.editing.clone(),
                    title: history.rename.read(cx).value().to_string(),
                }),
            incoming_drafts: std::mem::take(&mut self.chat.agent_state.pending_drafts),
            references: std::mem::take(&mut self.chat.agent_state.pending_references),
        };
        if let Err(error) = preferences::write(&self.state.join(SESSION), &session) {
            eprintln!("Could not save the AmpleFile Agent popover: {error}");
        }
    }

    pub(super) fn restore_agent_session(
        &mut self,
        session: Session,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat
            .agent_state
            .pending_drafts
            .splice(..0, session.incoming_drafts);
        if let Some(saved) = session.history
            && let Some(history) = &mut self.chat.agent_history
        {
            history.open = true;
            history.last_query.clone_from(&saved.search);
            history
                .query
                .update(cx, |input, cx| input.set_value(saved.search, w, cx));
            history.editing = saved.edit;
            if matches!(history.editing, Some(HistoryEdit::Rename(_))) {
                history.rename.update(cx, |input, cx| {
                    input.set_value(saved.title, w, cx);
                    input.focus(w, cx);
                });
            } else {
                history.query.update(cx, |input, cx| input.focus(w, cx));
            }
            self.invalidate_agent_history(cx);
        }
        for pending in session.references {
            self.check_agent_references(pending, cx);
        }
    }

    pub(crate) fn update_agent_reference_checks(&mut self) {
        if self.agent && self.chat.child.is_none() {
            self.chat.refs.checking = self
                .chat
                .agent_state
                .pending_references
                .iter()
                .filter(|pending| pending.chat == self.chat.id)
                .count();
        }
    }
}
