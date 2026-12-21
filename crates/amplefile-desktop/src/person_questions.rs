//! Person questions live in the request graph and survive a window or harness restart.
use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::Button;
use amplefile_desktop::ui::{WorkQuestion, tokens::*};
use amplefile_host::{ConversationAct, HostClient, PersonQuestion, Surface};
use gpui::{Div, div};
use gpui_component::input::{InputEvent, InputState};

#[derive(Default)]
pub struct Questions {
    pub rows: Vec<PersonQuestion>,
    pub work: Option<amplefile_engine::ChatWork>,
    pub show_children: bool,
    pub notice: Option<String>,
    pub sent: Option<String>,
    pub inputs: HashMap<String, Entity<InputState>>,
    sending: BTreeSet<String>,
    reveal_first: std::cell::Cell<bool>,
    observation: Option<gpui::Task<()>>,
}
impl Questions {
    pub(super) fn stash(
        &self,
        drafts: &mut crate::interactions::AnswerDrafts,
        w: Option<&Window>,
        cx: &App,
    ) {
        for question in &self.rows {
            if question.saved_answer.is_none()
                && !self.sending.contains(&question.question_id)
                && let Some(input) = self.inputs.get(&question.question_id)
            {
                let draft = crate::interactions::TextDraft::read(input.read(cx), w, cx);
                if !draft.value.trim().is_empty() {
                    drafts.questions.truncate(63);
                    drafts.questions.push_front((question.clone(), draft));
                }
            }
        }
    }
    fn replace_rows(
        &mut self,
        rows: Vec<PersonQuestion>,
        drafts: &mut crate::interactions::AnswerDrafts,
        w: &mut Window,
        cx: &mut Context<FileManager>,
    ) -> bool {
        if self.rows == rows {
            return false;
        }
        self.inputs
            .retain(|id, _| rows.iter().any(|row| &row.question_id == id));
        if rows.first().map(|row| &row.question_id) != self.rows.first().map(|row| &row.question_id)
        {
            self.reveal_first.set(!rows.is_empty());
        }
        self.rows = rows;
        for question in &self.rows {
            let key = &question.question_id;
            if question.saved_answer.is_some() || self.inputs.contains_key(key) {
                continue;
            }
            let draft = drafts
                .questions
                .iter()
                .position(|(saved, _)| saved == question)
                .and_then(|index| drafts.questions.remove(index))
                .map(|(_, draft)| draft)
                .unwrap_or_default();
            let placeholder = if question.options.is_empty() {
                "Your answer"
            } else {
                "Or write your own answer"
            };
            let input = cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(placeholder)
                    .default_value(draft.value.clone())
            });
            draft.restore_cursor(&input, w, cx);
            let id = key.clone();
            cx.subscribe_in(&input, w, move |v, field, event, w, cx| match event {
                InputEvent::PressEnter { secondary: false } => {
                    v.answer_person_question(&id, field.read(cx).value().to_string(), w, cx);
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
                                    &mut view.chat.answer_drafts,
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
        let scroll = self.chat.transcript.focus_scroll();
        let mut cards = div().flex().flex_col().w_full().gap(SPACE_7);
        let reveal =
            self.chat.questions.reveal_first.take() && !self.chat.transcript.away_from_latest();
        for (index, question) in self.chat.questions.rows.clone().into_iter().enumerate() {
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
            if reveal && index == 0 {
                card = crate::interactions::reveal_question(card, scroll.clone());
            }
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
                    .child(crate::interactions::answer_button(
                        gpui::SharedString::from(format!("answer-{id}")),
                        if sending {
                            "Sending…"
                        } else {
                            "Continue with Saved Answer"
                        },
                        sending || self.chat.running().is_some(),
                        Some(&scroll),
                        cx.listener(move |view, _, w, cx| {
                            view.answer_person_question(&id, answer.clone(), w, cx)
                        }),
                    ));
                cards = cards.child(card);
                continue;
            }
            let Some(input) = self.chat.questions.inputs.get(&id).cloned() else {
                continue;
            };
            if !question.options.is_empty() {
                let mut options = div().w_full().min_w_0().flex().flex_col().gap(SPACE_6);
                for (i, option) in question.options.into_iter().enumerate() {
                    let id = id.clone();
                    let key = (gpui::SharedString::from(format!("question-option-{id}")), i);
                    let desc = crate::semantics::Description::new(
                        key.clone(),
                        accesskit::Role::Button,
                        option.clone(),
                    )
                    .reveal_in(&scroll);
                    let choice = WorkQuestion::choice(
                        ui,
                        key,
                        None,
                        false,
                        sending,
                        ui.metrics.text(div(), Text::Body).child(option.clone()),
                    );
                    options = options.child(if sending {
                        desc.properties(|node| node.set_disabled())
                            .wrap(choice)
                            .into_any_element()
                    } else {
                        desc.press(
                            choice,
                            cx.listener(move |view, _, w, cx| {
                                view.answer_person_question(&id, option.clone(), w, cx)
                            }),
                        )
                        .inset_focus()
                        .into_any_element()
                    });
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
                    .child(crate::interactions::answer_field(
                        (scope.clone(), 1),
                        format!("Your answer to {}", question.text),
                        &input,
                        sending,
                        &scroll,
                        cx,
                    ))
                    .child(crate::interactions::answer_button(
                        gpui::SharedString::from(format!("answer-{id}")),
                        if sending { "Sending…" } else { "Send Answer" },
                        sending || empty,
                        Some(&scroll),
                        cx.listener(move |v, _, w, cx| {
                            v.answer_person_question(
                                &key,
                                input.read(cx).value().to_string(),
                                w,
                                cx,
                            )
                        }),
                    )),
            );
            cards = cards.child(card);
        }
        if self.chat.questions.sent.is_some() {
            cards = cards.child(crate::interactions::sent_confirmation("person-answer-sent"));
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

    pub fn answer_person_question(
        &mut self,
        id: &str,
        answer: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        self.focus_chat(w, cx);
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
