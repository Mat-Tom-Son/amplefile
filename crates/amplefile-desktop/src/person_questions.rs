//! Person questions live in the request graph and survive a window or harness restart.
use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::Button;
use amplefile_host::{ConversationAct, HostClient, PersonQuestion, Surface};
use gpui::{Div, div};
use gpui_component::{
    Disableable,
    input::{Input, InputEvent, InputState},
};

#[derive(Default)]
pub struct Questions {
    pub rows: Vec<PersonQuestion>,
    pub work: Option<amplefile_engine::ChatWork>,
    pub show_children: bool,
    pub notice: Option<String>,
    pub inputs: HashMap<String, Entity<InputState>>,
    sending: BTreeSet<String>,
    observation: Option<gpui::Task<()>>,
}
impl FileManager {
    pub fn observe_person_questions(
        &mut self,
        scope: Option<String>,
        chat: String,
        cx: &mut Context<Self>,
    ) {
        self.chat.questions = Default::default();
        let generation = self.chat.generation;
        let state = self.state.clone();
        let setup = cx.background_executor().spawn(async move {
            let host = HostClient::launch(&state)?;
            let subscription =
                crate::folder_watch::Subscription::open(state.join("requests"), false)?;
            Ok::<_, std::io::Error>((host, subscription))
        });
        self.chat.questions.observation = Some(cx.spawn(async move |weak, cx| {
            let (host, subscription) = match setup.await {
                Ok(data) => data,
                Err(e) => {
                    let _ = weak.update(cx, |view, cx| {
                        if view.chat.generation == generation {
                            view.chat.questions.notice =
                                Some(format!("Could not read questions: {e}"));
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            loop {
                let query = host.clone();
                let scope = scope.clone();
                let chat = chat.clone();
                let (rows, work) = cx
                    .background_executor()
                    .spawn(async move {
                        let rows = query.person_questions(scope.as_deref(), &chat);
                        let work = query
                            .chat_work(scope.unwrap_or_else(|| crate::agent::SCOPE.into()), chat);
                        (rows, work)
                    })
                    .await;
                let current = weak.update(cx, |view, cx| {
                    if view.chat.generation != generation {
                        return false;
                    }
                    let q = &mut view.chat.questions;
                    match work {
                        Ok(work) if q.work != work => {
                            if q.work.as_ref().map(|work| &work.request_id)
                                != work.as_ref().map(|work| &work.request_id)
                            {
                                q.show_children = false;
                            }
                            if !work.as_ref().is_some_and(|work| work.can_stop)
                                && view.chat.running().is_none()
                            {
                                view.chat.stopping = false;
                            }
                            view.chat.questions.work = work;
                            cx.notify();
                        }
                        Ok(_) => {}
                        Err(error) => {
                            view.chat.questions.notice = Some(error.to_string());
                            cx.notify();
                        }
                    }
                    let q = &mut view.chat.questions;
                    match rows {
                        Ok(rows) if rows != q.rows => {
                            q.inputs
                                .retain(|id, _| rows.iter().any(|r| &r.question_id == id));
                            q.rows = rows;
                            cx.notify();
                        }
                        Ok(_) => (),
                        Err(e) => {
                            q.notice = Some(e.to_string());
                            cx.notify();
                        }
                    }
                    true
                });
                if !matches!(current, Ok(true)) {
                    return;
                }
                loop {
                    let Ok(changed) = subscription.changed_children().await else {
                        return;
                    };
                    if changed.is_none_or(|paths| {
                        paths.iter().any(|p| {
                            p.file_name()
                                .is_some_and(|f| f == "questions.jsonl" || f == "requests.jsonl")
                        })
                    }) {
                        break;
                    }
                }
            }
        }));
    }

    pub fn prepare_question_inputs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for question in &self.chat.questions.rows {
            let key = &question.question_id;
            if self.chat.questions.inputs.contains_key(key) {
                continue;
            }
            let input = cx.new(|cx| InputState::new(w, cx).placeholder("Your answer"));
            let id = key.clone();
            cx.subscribe(&input, move |v, field, event, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false }) {
                    v.answer_person_question(&id, field.read(cx).value().to_string(), cx);
                }
            })
            .detach();
            self.chat.questions.inputs.insert(key.clone(), input);
        }
    }

    pub fn question_cards(&self, cx: &Context<Self>) -> Option<Div> {
        if self.chat.questions.rows.is_empty() && self.chat.questions.notice.is_none() {
            return None;
        }
        let mut cards = div().flex().flex_col().w_full().gap(px(7.));
        for question in self.chat.questions.rows.clone() {
            let id = question.question_id;
            let scope = gpui::SharedString::from(format!("person-question-{id}"));
            let Some(input) = self.chat.questions.inputs.get(&id).cloned() else {
                continue;
            };
            let mut card = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(px(9.))
                .rounded(px(7.))
                .bg(rgb(Color::Stripe))
                .child(crate::views::caption(format!(
                    "{} asks",
                    self.question_origin()
                )))
                .child(crate::semantics::text(
                    (scope.clone(), 0),
                    question.text.clone(),
                    div().child(question.text.clone()),
                ));
            let sending = self.chat.questions.sending.contains(&id);
            if !question.options.is_empty() {
                let mut options = div().w_full().flex().flex_wrap().gap(px(5.));
                for (i, option) in question.options.into_iter().enumerate() {
                    let id = id.clone();
                    options = options.child(
                        Button::new((gpui::SharedString::from(format!("question-option-{id}")), i))
                            .label(option.clone())
                            .accessible()
                            .compact()
                            .disabled(sending)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.answer_person_question(&id, option.clone(), cx)
                            })),
                    );
                }
                card = card.child(options);
            }
            let key = id.clone();
            card = card.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(div().flex_1().min_w_0().child(crate::semantics::input(
                        (scope.clone(), 1),
                        format!("Your answer to {}", question.text),
                        &input,
                        cx,
                        Input::new(&input),
                    )))
                    .child(
                        Button::new(gpui::SharedString::from(format!("answer-{id}")))
                            .compact()
                            .disabled(sending)
                            .label(if sending { "Sending…" } else { "Send Answer" })
                            .accessible()
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.answer_person_question(
                                    &key,
                                    input.read(cx).value().to_string(),
                                    cx,
                                )
                            })),
                    ),
            );
            cards = cards.child(card);
        }
        if let Some(notice) = &self.chat.questions.notice {
            cards = cards.child(div().text_size(px(12.)).child(notice.clone()));
        }
        Some(cards)
    }

    pub fn answer_person_question(&mut self, id: &str, answer: String, cx: &mut Context<Self>) {
        let answer = answer.trim();
        if answer.is_empty()
            || !self.chat.questions.rows.iter().any(|q| q.question_id == id)
            || !self.chat.questions.sending.insert(id.to_owned())
        {
            return;
        }
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        let state = self.state.clone();
        let generation = self.chat.generation;
        let id = id.to_owned();
        let question = id.clone();
        let answer = answer.to_owned();
        let agent = self.agent;
        let work = cx.background_executor().spawn(async move {
            let host = HostClient::launch(&state)?;
            host.conversation(
                Uuid::new_v4(),
                (!agent).then_some(scope.as_str()),
                ConversationAct::Answer {
                    question,
                    answer: answer.into(),
                },
                if agent {
                    Surface::Popover
                } else {
                    Surface::MainWindow
                },
            )
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |v, cx| {
                if v.chat.generation != generation {
                    return;
                }
                let q = &mut v.chat.questions;
                q.sending.remove(&id);
                q.notice = Some(match result {
                    Ok(row) => {
                        q.rows.retain(|r| r.question_id != id);
                        q.inputs.remove(&id);
                        if row["queued"] == true {
                            "Answer queued".into()
                        } else if row["continuation"]["taskId"].as_str().is_some() {
                            "Answer sent".into()
                        } else {
                            "Answer recorded".into()
                        }
                    }
                    Err(e) => e.to_string(),
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
