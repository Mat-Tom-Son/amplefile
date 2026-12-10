use super::*;
use amplefile_host::{AgentDraft, AgentSubmission, agent_submission_path};

impl FileManager {
    pub(crate) fn submit_agent_message(
        &mut self,
        prompt: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let submission = AgentSubmission {
            id: Uuid::new_v4(),
            chat: self.chat.id.clone(),
            draft: AgentDraft {
                text: self.chat.input.read(cx).value().to_string(),
                items: self.effective_references(),
            },
            addressed_connected_folder_ids: self.addressed_workers(prompt),
        };
        let key = (SCOPE.to_owned(), submission.chat.clone());
        let path = agent_submission_path(&self.state);
        if let Err(error) = preferences::write(&path, &submission) {
            self.chat.error = Some(error.to_string());
            cx.notify();
            return;
        }
        if let Err(error) = crate::chat_drafts::write(&self.state, &key, None) {
            let _ = std::fs::remove_file(path);
            self.chat.error = Some(error.to_string());
            cx.notify();
            return;
        }
        self.chat.agent_state.sending = true;
        self.chat.busy = true;
        self.chat.error = None;
        self.chat.models.open = false;
        self.chat.draft_write = None;
        self.chat.drafts.by_chat.remove(&key);
        self.chat.refs.items.clear();
        self.chat.load_text(String::new(), w, cx);
        self.update_agent_draft_presence(cx);
        self.refresh_draft_addressing(cx);

        let reply = match HostClient::submit_agent_draft(&self.state, submission.id) {
            Ok(reply) => reply,
            Err(error) => {
                if let Err(error) = submission.restore_unsent(&self.state) {
                    eprintln!("Could not restore the AmpleFile Agent draft: {error}");
                }
                self.finish_agent_send();
                self.reload_unsent_agent_draft(&key, w, cx);
                self.chat.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let state = self.state.clone();
        let executor = cx.background_executor().clone();
        let work = executor.clone().spawn(async move {
            let response = reply.wait();
            let reconciled = wait_for_agent_send(&state, &executor).await.is_ok();
            let draft = crate::chat_drafts::read(&state, &key);
            (response, draft, reconciled)
        });
        cx.spawn_in(w, async move |this, w| {
            let (result, draft, reconciled) = work.await;
            let _ = this.update_in(w, |this, w, cx| {
                if !reconciled {
                    this.finish_agent_send();
                    this.chat.agent_state.load_error =
                        Some("The previous AmpleFile Agent send could not be confirmed.".into());
                    cx.notify();
                    return;
                }
                this.finish_agent_send();
                if let Some(draft) = draft {
                    this.chat.refs.items = draft.items;
                    this.chat.load_text(draft.text, w, cx);
                    this.update_agent_draft_presence(cx);
                    this.refresh_draft_addressing(cx);
                }
                match result {
                    Ok(turn) => this.accept_agent_send(turn, w, cx),
                    Err(error) => {
                        this.chat.error = Some(error.to_string());
                        if error.kind() == std::io::ErrorKind::NotConnected {
                            crate::settings::open_from(
                                Some(w.window_handle()),
                                this.state.clone(),
                                None,
                                crate::settings::Page::Providers,
                                None,
                                cx,
                            );
                        }
                    }
                }
                this.stage_agent_drafts(w, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_agent_send(&mut self) {
        self.chat.agent_state.sending = false;
        self.chat.busy = false;
    }

    fn reload_unsent_agent_draft(
        &mut self,
        key: &(String, String),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = crate::chat_drafts::read(&self.state, key) {
            self.chat.refs.items = draft.items;
            self.chat.load_text(draft.text, w, cx);
            self.update_agent_draft_presence(cx);
            self.refresh_draft_addressing(cx);
        }
    }

    fn accept_agent_send(
        &mut self,
        turn: amplefile_engine::TurnRecord,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_chat_list(cx);
        self.enter_chat(w, cx);
        self.chat.models.selected =
            turn.request
                .model
                .as_ref()
                .map(|model| amplefile_engine::ModelChoice {
                    id: turn.request.harness,
                    model: model.clone(),
                    thinking: turn.thinking.clone(),
                });
        let id = turn.request.id;
        if !self.chat.turns.iter().any(|record| record.request.id == id) {
            self.chat.turns.push(turn);
        }
        self.chat.transcript.update(&self.chat.turns, true);
        self.watch(id, cx);
    }
}

pub(super) async fn wait_for_agent_send(
    state: &Path,
    executor: &gpui::BackgroundExecutor,
) -> std::io::Result<()> {
    let path = agent_submission_path(state);
    for _ in 0..1200 {
        if !path.try_exists()? {
            return Ok(());
        }
        executor.timer(std::time::Duration::from_millis(100)).await;
    }
    Err(std::io::Error::other(
        "The previous AmpleFile Agent send could not be confirmed.",
    ))
}
