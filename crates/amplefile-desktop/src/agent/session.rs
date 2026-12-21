//! GPUI closes the native popover on blur. Keep its transient editing state
//! with the profile so a popover-only desktop can exit and reopen it too.
use super::*;
use gpui::Focusable;

// The native window is destroyed on dismissal. Keep reading positions
// and unsent answers only in this process and profile.
struct AgentReading {
    state: PathBuf,
    chats: crate::transcript::ReadingPlaces,
    child: Option<String>,
    answers: crate::interactions::AnswerDrafts,
    carets: crate::chat_drafts::Carets,
    expanded: std::collections::HashSet<(String, String)>,
    history: Option<HistoryPosition>,
}
impl Global for AgentReading {}

pub(super) struct HistoryPosition {
    offset: gpui::Point<gpui::Pixels>,
    focused: Option<String>,
    cursor: gpui_component::input::Position,
}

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
    pub(super) fn save_agent_session(&mut self, w: &Window, cx: &mut App) {
        if self.chat.agent_state.loading_chat || self.chat.agent_state.load_error.is_some() {
            return;
        }
        let position = self
            .chat
            .agent_history
            .as_ref()
            .filter(|history| history.open)
            .map(|history| HistoryPosition {
                cursor: if matches!(history.editing, Some(HistoryEdit::Rename(_))) {
                    history.rename.read(cx).cursor_position()
                } else {
                    history.query.read(cx).cursor_position()
                },
                offset: history.scroll.offset(),
                focused: history
                    .navigation_rows(&self.chat)
                    .into_iter()
                    .find(|(_, focus)| focus.is_focused(w))
                    .map(|(id, _)| id.clone()),
            });
        self.chat.stash_answers(Some(w), cx);
        cx.set_global(AgentReading {
            answers: std::mem::take(&mut self.chat.answer_drafts),
            carets: std::mem::take(&mut self.chat.drafts.carets),
            state: self.state.clone(),
            chats: std::mem::take(&mut self.chat.reading_places),
            child: self.chat.child.as_ref().map(|child| child.chat.clone()),
            expanded: std::mem::take(&mut self.chat.branches.expanded),
            history: position,
        });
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
        mut selected: Option<String>,
        session: Session,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat
            .agent_state
            .pending_drafts
            .splice(..0, session.incoming_drafts);
        let position = if cx
            .try_global::<AgentReading>()
            .is_some_and(|reading| reading.state == self.state)
        {
            let reading = cx.remove_global::<AgentReading>();
            self.chat.reading_places = reading.chats;
            self.chat.answer_drafts = reading.answers;
            self.chat.drafts.carets = reading.carets;
            self.chat.branches.expanded = reading.expanded;
            // Agent Chats save the id of the portable log. A child is
            // restorable only while it still belongs to that very log.
            if let Some(child) = reading.child
                && self.chat.agent_state.pending_drafts.is_empty()
                && self.chat.branches.find(SCOPE, &child).is_some()
                && let Some((log, _)) = self.chat.branches.lineage(SCOPE, &child)
                && selected.as_deref() == Some(log)
            {
                selected = Some(child);
            }
            reading.history
        } else {
            None
        };
        if let Some(id) = selected {
            self.open_chat(id, w, cx);
        } else {
            self.new_agent_chat(w, cx);
        }
        if let Some(saved) = session.history
            && let Some(history) = &mut self.chat.agent_history
        {
            history.open = true;
            history.last_query.clone_from(&saved.search);
            history
                .query
                .update(cx, |input, cx| input.set_value(saved.search, w, cx));
            history.editing = saved.edit;
            history.reveal_edit();
            let input = if matches!(history.editing, Some(HistoryEdit::Rename(_))) {
                history
                    .rename
                    .update(cx, |input, cx| input.set_value(saved.title, w, cx));
                &history.rename
            } else {
                &history.query
            };
            input.update(cx, |input, cx| {
                if let Some(saved) = &position {
                    input.set_cursor_position(saved.cursor, w, cx);
                } else {
                    input.focus(w, cx);
                }
            });
            if history.editing.is_none() {
                history.resume = position;
            }
            self.invalidate_agent_history(cx);
        }
        for pending in session.references {
            self.check_agent_references(pending, cx);
        }
    }

    pub(super) fn resume_agent_history(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(history) = &mut self.chat.agent_history else {
            return;
        };
        let Some(saved) = history.resume.take() else {
            return;
        };
        if !history.open
            || history.editing.is_some()
            || !history.query.read(cx).focus_handle(cx).is_focused(w)
        {
            return;
        }
        history.scroll.set_offset(saved.offset);
        if let Some(id) = saved.focused
            && let Some(history) = &self.chat.agent_history
            && let Some((_, focus)) = history
                .navigation_rows(&self.chat)
                .into_iter()
                .find(|(chat, _)| **chat == id)
        {
            focus.focus(w);
        }
        cx.notify();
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
