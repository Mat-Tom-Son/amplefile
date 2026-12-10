//! Person questions live in the request graph and survive a window or harness restart.
use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::Button;
use amplefile_desktop::ui::{WorkQuestion, tokens::*};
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
    pub sent: Option<String>,
    pub inputs: HashMap<String, Entity<InputState>>,
    sending: BTreeSet<String>,
    observation: Option<gpui::Task<()>>,
}
impl Questions {
    fn replace_rows(
        &mut self,
        rows: Vec<PersonQuestion>,
        drafts: &mut std::collections::VecDeque<(String, Entity<InputState>)>,
        w: &mut Window,
        cx: &mut Context<FileManager>,
    ) -> bool {
        if self.rows == rows {
            return false;
        }
        self.inputs
            .retain(|id, _| rows.iter().any(|row| &row.question_id == id));
        self.rows = rows;
        for question in &self.rows {
            let key = &question.question_id;
            if question.saved_answer.is_some() || self.inputs.contains_key(key) {
                continue;
            }
            if let Some(index) = drafts.iter().position(|(id, _)| id == key)
                && let Some((id, input)) = drafts.remove(index)
            {
                self.inputs.insert(id, input);
                continue;
            }
            let placeholder = if question.options.is_empty() {
                "Your answer"
            } else {
                "Or write your own answer"
            };
            let input = cx.new(|cx| InputState::new(w, cx).placeholder(placeholder));
            let id = key.clone();
            cx.subscribe(&input, move |v, field, event, cx| match event {
                InputEvent::PressEnter { secondary: false } => {
                    v.answer_person_question(&id, field.read(cx).value().to_string(), cx);
                }
                InputEvent::Change => cx.notify(),
                _ => {}
            })
            .detach();
            self.inputs.insert(key.clone(), input);
        }
        true
    }
}

impl FileManager {
    pub fn observe_person_questions(
        &mut self,
        scope: Option<String>,
        chat: String,
        cx: &mut Context<Self>,
    ) {
        self.chat.questions.notice = None;
        let generation = self.chat.generation;
        let window = self.window;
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
                let current = window.update(cx, |_, w, cx| {
                    weak.update(cx, |view, cx| {
                        if view.chat.generation != generation {
                            return false;
                        }
                        let q = &mut view.chat.questions;
                        if rows.is_ok() && work.is_ok() && q.notice.take().is_some() {
                            cx.notify();
                        }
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
                                view.invalidate_composer_hint(cx);
                                cx.notify();
                            }
                            Ok(_) => {}
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                                if view.chat.questions.work.take().is_some() {
                                    view.invalidate_composer_hint(cx);
                                    cx.notify();
                                }
                            }
                            Err(error) => {
                                view.chat.questions.notice = Some(error.to_string());
                                cx.notify();
                            }
                        }
                        match rows {
                            Ok(rows) => {
                                if view.chat.questions.replace_rows(
                                    rows,
                                    &mut view.chat.question_drafts,
                                    w,
                                    cx,
                                ) {
                                    cx.notify();
                                }
                            }
                            Err(e) => {
                                view.chat.questions.notice = Some(e.to_string());
                                cx.notify();
                            }
                        }
                        true
                    })
                });
                if !matches!(current, Ok(Ok(true))) {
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

    pub fn question_cards(&self, cx: &Context<Self>) -> Option<Div> {
        if self.chat.questions.rows.is_empty()
            && self.chat.questions.notice.is_none()
            && self.chat.questions.sent.is_none()
        {
            return None;
        }
        let mut cards = div().flex().flex_col().w_full().gap(SPACE_7);
        for question in self.chat.questions.rows.clone() {
            let id = question.question_id;
            let scope = gpui::SharedString::from(format!("person-question-{id}"));
            let ui = crate::appearance::chat_ui();
            let mut card = WorkQuestion::layout(ui.palette.accent)
                .child(WorkQuestion::origin(
                    ui,
                    format!("{} asks", self.question_origin()),
                ))
                .child(crate::semantics::text(
                    (scope.clone(), 0),
                    question.text.clone(),
                    WorkQuestion::prompt(ui, question.text.clone()),
                ));
            let sending = self.chat.questions.sending.contains(&id);
            if let Some(answer) = question.saved_answer {
                let label = format!("Your saved answer, {answer}");
                card = card
                    .child(
                        crate::semantics::Description::new(
                            (scope.clone(), 2),
                            accesskit::Role::Blockquote,
                            label,
                        )
                        .wrap(
                            div()
                                .p(SPACE_6)
                                .border_l_2()
                                .border_color(rgb(Color::Border))
                                .bg(rgb(Color::Button))
                                .child(answer.clone()),
                        ),
                    )
                    .child(
                        Button::new(gpui::SharedString::from(format!("answer-{id}")))
                            .primary()
                            .compact()
                            .accessible()
                            .label(if sending {
                                "Sending…"
                            } else {
                                "Continue with Saved Answer"
                            })
                            .disabled(sending || self.chat.running().is_some())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.answer_person_question(&id, answer.clone(), cx)
                            })),
                    );
                cards = cards.child(card);
                continue;
            }
            let Some(input) = self.chat.questions.inputs.get(&id).cloned() else {
                continue;
            };
            if !question.options.is_empty() {
                let mut options = div().w_full().flex().flex_wrap().gap(SPACE_6);
                for (i, option) in question.options.into_iter().enumerate() {
                    let id = id.clone();
                    options = options.child(
                        crate::motion::chat::question_choice(
                            Button::new((
                                gpui::SharedString::from(format!("question-option-{id}")),
                                i,
                            )),
                            false,
                            cx,
                        )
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
            let empty = input.read(cx).value().trim().is_empty();
            card = card.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(SPACE_6)
                    .child(crate::motion::chat::QuestionField {
                        id: gpui::SharedString::from(format!("question-field-{id}")).into(),
                        focus: input.read(cx).focus_handle(cx),
                        input: crate::semantics::input(
                            (scope.clone(), 1),
                            format!("Your answer to {}", question.text),
                            &input,
                            cx,
                            WorkQuestion::field_input(
                                ui,
                                Input::new(&input)
                                    .w_full()
                                    .disabled(sending)
                                    .appearance(false),
                            ),
                        )
                        .into_any_element(),
                    })
                    .child(
                        Button::new(gpui::SharedString::from(format!("answer-{id}")))
                            .compact()
                            .primary()
                            .disabled(sending || empty)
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
        if self.chat.questions.sent.is_some() {
            cards = cards.child(
                Button::new("person-answer-sent")
                    .compact()
                    .accessible()
                    .label("Answer Sent")
                    .disabled(true),
            );
        }
        if let Some(notice) = &self.chat.questions.notice {
            cards = cards.child(
                crate::views::row()
                    .gap(SPACE_6)
                    .flex_wrap()
                    .child(
                        crate::semantics::Description::new(
                            "work-error",
                            accesskit::Role::Alert,
                            notice.clone(),
                        )
                        .wrap(
                            div()
                                .text_size(SPACE_12)
                                .text_color(rgb(Color::DangerText))
                                .child(notice.clone()),
                        ),
                    )
                    .child(
                        Button::new("refresh-work")
                            .compact()
                            .ghost()
                            .label("Refresh")
                            .accessible()
                            .on_click(cx.listener(|v, _, _, cx| {
                                if let Some((_, folder)) = v.chat_context() {
                                    v.observe_person_questions(
                                        (!v.agent).then_some(folder),
                                        v.chat.id.clone(),
                                        cx,
                                    );
                                }
                            })),
                    ),
            );
        }
        Some(cards)
    }

    pub fn answer_person_question(&mut self, id: &str, answer: String, cx: &mut Context<Self>) {
        let answer = answer.trim();
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        if answer.is_empty()
            || !self.chat.questions.rows.iter().any(|q| q.question_id == id)
            || !self.chat.questions.sending.insert(id.to_owned())
        {
            return;
        }
        self.chat.questions.notice = None;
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
                match result {
                    Ok(_) => {
                        q.rows.retain(|r| r.question_id != id);
                        q.inputs.remove(&id);
                        q.sent = Some(id.clone());
                    }
                    Err(e) => q.notice = Some(e.to_string()),
                }
                cx.notify();
            });
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = weak.update(cx, |v, cx| {
                if v.chat.generation == generation && v.chat.questions.sent.as_ref() == Some(&id) {
                    v.chat.questions.sent = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}
