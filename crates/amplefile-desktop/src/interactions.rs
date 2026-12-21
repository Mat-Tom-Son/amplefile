use super::*;
use crate::appearance::theme::Color;
use crate::{
    appearance::rgb,
    views::{caption, column},
};
use amplefile_desktop::ui::{WorkQuestion, tokens::*};
use amplefile_engine::Interaction;
use amplefile_host::HostClient;
use gpui::{Div, div};
use gpui_component::input::{Input, InputState};
use serde_json::{Map, Value};

fn radio_target(key: &str, index: usize, count: usize) -> Option<usize> {
    if index >= count {
        return None;
    }
    match key {
        "right" | "down" => Some((index + 1) % count),
        "left" | "up" => Some(if index == 0 { count - 1 } else { index - 1 }),
        "home" => Some(0),
        "end" => Some(count - 1),
        _ => None,
    }
}

pub(super) fn sent_confirmation(id: &'static str) -> Div {
    crate::views::row()
        .gap(SPACE_6)
        .child(crate::views::icon("check-circle", 15., Color::AccentText))
        .child(
            crate::semantics::Description::new(id, accesskit::Role::Status, "Answer Sent")
                .wrap(caption("Answer Sent")),
        )
}

/// Use the complete, padded field as the accessible and scrolling target.
/// The text editor itself can be as small as a single line.
pub(super) fn answer_field(
    id: impl Into<gpui::ElementId>,
    label: String,
    input: &Entity<InputState>,
    disabled: bool,
    scroll: &crate::semantics::FocusScroll,
    cx: &App,
) -> crate::semantics::SemanticElement {
    let id = id.into();
    let editor = WorkQuestion::field_input(
        crate::appearance::chat_ui(),
        Input::new(input)
            .w_full()
            .disabled(disabled)
            .appearance(false),
    );
    let field = crate::motion::chat::QuestionField {
        id: id.clone(),
        focus: input.read(cx).focus_handle(cx),
        input: editor.into_any_element(),
        disabled,
    };
    crate::semantics::input(id, label, input, cx, field)
        .properties(|node| {
            if disabled {
                node.set_disabled();
            }
        })
        .reveal_in(scroll)
}

/// Start at the prompt when a question doesn't fit in the pane. Use the
/// actual laid-out card so this works at every width and reading size.
pub(super) fn reveal_question(card: Div, scroll: crate::semantics::FocusScroll) -> Div {
    card.relative().child(
        gpui::canvas(
            move |bounds, w, _| scroll.reveal(bounds, w),
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0(),
    )
}

pub(super) fn answer_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    disabled: bool,
    scroll: Option<&crate::semantics::FocusScroll>,
    answer: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let id = id.into();
    let button = WorkQuestion::answer(crate::appearance::chat_ui(), id.clone(), label, disabled);
    let description = crate::semantics::Description::new(id, accesskit::Role::Button, label);
    if disabled {
        description
            .properties(|node| node.set_disabled())
            .wrap(button)
            .into_any_element()
    } else {
        let description = match scroll {
            Some(scroll) => description.reveal_in(scroll),
            None => description,
        };
        description
            .press(button, answer)
            .inset_focus()
            .into_any_element()
    }
}

// Only values can cross a window boundary. Input entities retain the old
// window, focus handles and subscriptions. Never save an in-flight answer.
#[derive(Default)]
pub(super) struct AnswerDrafts {
    forms: std::collections::VecDeque<FormDraft>,
    pub(super) questions: std::collections::VecDeque<(amplefile_host::PersonQuestion, TextDraft)>,
}

impl AnswerDrafts {
    fn take_fields(&mut self, turn: Uuid, ask: &Interaction) -> Vec<FieldDraft> {
        self.forms
            .iter()
            .position(|draft| draft.turn == turn && &draft.ask == ask)
            .and_then(|index| self.forms.remove(index))
            .map(|draft| draft.fields)
            .unwrap_or_default()
    }
}

struct FormDraft {
    turn: Uuid,
    ask: Interaction,
    fields: Vec<FieldDraft>,
}

#[derive(Default)]
struct FieldDraft {
    focused_choice: Option<usize>,
    selected: BTreeSet<String>,
    text: TextDraft,
}

#[derive(Default)]
pub(super) struct TextDraft {
    pub(super) value: gpui::SharedString,
    cursor: gpui_component::input::Position,
    focused: bool,
}

impl TextDraft {
    pub(super) fn read(input: &InputState, w: Option<&Window>, cx: &App) -> Self {
        use gpui::Focusable;
        Self {
            value: input.value(),
            cursor: input.cursor_position(),
            focused: w.is_some_and(|w| input.focus_handle(cx).is_focused(w)),
        }
    }

    pub(super) fn restore_cursor(
        &self,
        input: &Entity<InputState>,
        w: &mut Window,
        cx: &mut Context<FileManager>,
    ) {
        if self.focused {
            input.update(cx, |input, cx| {
                input.set_cursor_position(self.cursor, w, cx)
            });
        } else {
            crate::chat_drafts::place_caret(input, Some(self.cursor), w, cx);
        }
    }
}

impl ChatPanel {
    pub(super) fn stash_answers(&mut self, w: Option<&Window>, cx: &App) {
        if let Some(form) = self.form.take().filter(|form| form.can_stash()) {
            let fields: Vec<_> = form
                .fields
                .into_iter()
                .map(|field| FieldDraft {
                    selected: field.selected,
                    focused_choice: w
                        .and_then(|w| field.choices.iter().position(|focus| focus.is_focused(w))),
                    text: field
                        .input
                        .map(|input| TextDraft::read(input.read(cx), w, cx))
                        .unwrap_or_default(),
                })
                .collect();
            if fields
                .iter()
                .any(|field| !field.selected.is_empty() || !field.text.value.is_empty())
            {
                self.answer_drafts.forms.truncate(15);
                self.answer_drafts.forms.push_front(FormDraft {
                    turn: form.turn,
                    ask: form.ask,
                    fields,
                });
            }
        }
        self.questions.stash(&mut self.answer_drafts, w, cx);
    }
}

pub(super) struct InteractionCard {
    pub(super) body: Div,
    pub(super) footer: Option<gpui::AnyElement>,
}

pub struct AnswerForm {
    turn: Uuid,
    ask: Interaction,
    fields: Vec<Field>,
    sending: bool,
    sent: bool,
    error: Option<String>,
}
struct Field {
    choices: Vec<gpui::FocusHandle>,
    selected: BTreeSet<String>,
    input: Option<Entity<InputState>>,
}
impl AnswerForm {
    fn focused(&self, w: &Window, cx: &App) -> bool {
        use gpui::Focusable;
        self.fields.iter().any(|field| {
            field.choices.iter().any(|choice| choice.is_focused(w))
                || field
                    .input
                    .as_ref()
                    .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(w))
        })
    }

    pub(super) fn composing(&self, w: &mut Window, cx: &mut Context<FileManager>) -> bool {
        use gpui::{EntityInputHandler, Focusable};
        self.fields
            .iter()
            .filter_map(|field| field.input.as_ref())
            .any(|input| {
                input.read(cx).focus_handle(cx).is_focused(w)
                    && input
                        .update(cx, |state, cx| state.marked_text_range(w, cx))
                        .is_some()
            })
    }

    fn new(
        turn: Uuid,
        ask: Interaction,
        drafts: &mut AnswerDrafts,
        window: &mut Window,
        cx: &mut Context<FileManager>,
    ) -> Self {
        let mut saved = drafts.take_fields(turn, &ask).into_iter();
        let fields = ask
            .questions
            .iter()
            .enumerate()
            .map(|(index, q)| {
                let draft = saved.next().unwrap_or_default();
                let choices = q
                    .options
                    .iter()
                    .map(|_| cx.focus_handle().tab_stop(true))
                    .collect::<Vec<_>>();
                if let Some(focus) = draft.focused_choice.and_then(|i| choices.get(i)) {
                    focus.focus(window);
                }
                Field {
                    choices,
                    selected: draft.selected,
                    input: q.allow_text.then(|| {
                        let placeholder = if q.options.is_empty() {
                            "Your answer"
                        } else {
                            "Or write your own answer"
                        };
                        let input = cx.new(|cx| {
                            InputState::new(window, cx)
                                .multi_line(true)
                                .rows(2)
                                .placeholder(placeholder)
                                .default_value(draft.text.value.clone())
                        });
                        draft.text.restore_cursor(&input, window, cx);
                        // A free response replaces the radio selection. Notes
                        // on a multi-select question coexist with its choices.
                        let multiple = q.multiple;
                        cx.subscribe(&input, move |v, input, event, cx| {
                            if matches!(event, gpui_component::input::InputEvent::Change)
                                && let Some(form) =
                                    v.chat.form.as_mut().filter(|form| form.can_stash())
                                && let Some(field) = form.fields.get_mut(index)
                                && field.input.as_ref() == Some(&input)
                            {
                                if !multiple && !input.read(cx).value().trim().is_empty() {
                                    field.selected.clear();
                                }
                                form.error = None;
                                cx.notify();
                            }
                        })
                        .detach();
                        input
                    }),
                }
            })
            .collect();
        Self {
            turn,
            ask,
            fields,
            sending: false,
            sent: false,
            error: None,
        }
    }
    pub(super) fn can_stash(&self) -> bool {
        !self.sending && !self.sent
    }
    fn values(&self, cx: &App) -> Result<Value, String> {
        let mut values = Map::new();
        for (question, field) in self.ask.questions.iter().zip(&self.fields) {
            let text = field
                .input
                .as_ref()
                .map(|i| i.read(cx).value())
                .filter(|s| !s.trim().is_empty());
            let mut answers: Vec<_> = field.selected.iter().cloned().collect();
            if let Some(text) = text {
                if !question.multiple && !answers.is_empty() {
                    return Err("Choose an option or use the text answer.".into());
                }
                answers.push(text.trim().to_owned());
            }
            if answers.is_empty() {
                return Err("Answer each question before sending.".into());
            }
            if let Some(minimum) = question.min_selections.filter(|n| answers.len() < *n) {
                return Err(format!("Choose at least {minimum}."));
            }
            let val = if question.multiple {
                serde_json::json!(answers)
            } else {
                Value::String(answers.remove(0))
            };
            values.insert(question.id.clone(), val);
        }
        Ok(Value::Object(values))
    }
}
impl FileManager {
    pub(super) fn question_origin(&self) -> &str {
        if let Some(child) = self.selected_child() {
            child.title.as_str()
        } else if self.agent {
            "AmpleFile"
        } else {
            self.nav
                .folder
                .as_ref()
                .map_or("Worker", |folder| folder.name.as_str())
        }
    }

    pub(super) fn has_root_interaction(&self) -> bool {
        self.chat.form.as_ref().is_some_and(|form| form.sent)
            || self.chat.turns.iter().any(|turn| {
                !turn.status.is_terminal()
                    && turn.interaction.is_some()
                    && turn.native_question.is_none()
            })
    }

    pub(super) fn interaction_form(
        &mut self,
        scroll: crate::semantics::FocusScroll,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<InteractionCard> {
        let Some((turn, ask)) = self
            .chat
            .turns
            .iter()
            .filter(|t| {
                !t.status.is_terminal()
                    && t.native_question.as_deref()
                        == self
                            .chat
                            .child
                            .as_ref()
                            .and_then(|c| c.native.as_ref().map(|(_, id)| id.as_str()))
            })
            .find_map(|t| t.interaction.as_ref().map(|a| (t.request.id, a)))
        else {
            if self.chat.form.as_ref().is_some_and(|f| f.sent) {
                return Some(InteractionCard {
                    body: sent_confirmation("interaction-sent"),
                    footer: None,
                });
            }
            self.chat.form = None;
            return None;
        };
        let incoming = !self
            .chat
            .form
            .as_ref()
            .is_some_and(|f| f.turn == turn && f.ask == *ask);
        if incoming {
            self.chat.form = Some(AnswerForm::new(
                turn,
                ask.clone(),
                &mut self.chat.answer_drafts,
                window,
                cx,
            ));
        }
        let form = self.chat.form.as_ref()?;
        // A resumed editor or radio option reveals itself. A second reveal
        // on the enclosing card would scroll straight back to the prompt.
        let reveal = incoming
            && !form.focused(window, cx)
            && (self.chat.child.is_some() || !self.chat.transcript.away_from_latest());
        let ui = crate::appearance::chat_ui();
        let mut block = WorkQuestion::layout(ui.palette.accent).child(WorkQuestion::origin(
            ui,
            format!("{} asks", self.question_origin()),
        ));
        for (qi, (q, field)) in form.ask.questions.iter().zip(&form.fields).enumerate() {
            let mut group = WorkQuestion::field_group()
                .children(
                    q.header
                        .as_ref()
                        .map(|header| WorkQuestion::heading(ui, header.clone())),
                )
                .child(crate::semantics::text(
                    ("interaction-prompt", qi),
                    q.prompt.clone(),
                    WorkQuestion::prompt(ui, q.prompt.clone()),
                ));
            if let Some(minimum) = q.min_selections.filter(|n| *n > 1) {
                group = group.child(caption(format!("Choose at least {minimum}.")));
            }
            let mut choices = column().w_full().min_w_0().gap(SPACE_6);
            for (oi, o) in q.options.iter().enumerate() {
                let option = o.id.clone();
                let selected = field.selected.contains(&option);
                let active_id = (turn, form.ask.id.clone());
                let multiple = q.multiple;
                let send_on_choice = !multiple && form.ask.questions.len() == 1;
                let role = if send_on_choice {
                    accesskit::Role::Button
                } else if multiple {
                    accesskit::Role::CheckBox
                } else {
                    accesskit::Role::RadioButton
                };
                let name = std::iter::once(&o.label)
                    .chain(&o.description)
                    .chain(&o.preview)
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" ");
                let id = (gpui::SharedString::from(format!("question-{qi}")), oi);
                let disabled = form.sending || form.sent;
                let description = crate::semantics::Description::new(id.clone(), role, name)
                    .focused_with(field.choices[oi].clone())
                    .reveal_in(&scroll)
                    .properties(|node| {
                        if !send_on_choice {
                            node.set_toggled(selected.into());
                        }
                    });
                let text = column()
                    .gap(SPACE_4)
                    .child(
                        ui.metrics
                            .text(div(), Text::Body)
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(o.label.clone()),
                    )
                    .children(o.description.as_ref().map(|text| caption(text.clone())))
                    .children(o.preview.as_ref().map(|text| {
                        caption(text.clone()).font_family(crate::appearance::code_family())
                    }));
                let choice = WorkQuestion::choice(
                    ui,
                    id,
                    (!send_on_choice).then_some(selected),
                    multiple,
                    disabled,
                    text,
                );
                let key_id = active_id.clone();
                let choice = choice.into_element().when(
                    !disabled && role == accesskit::Role::RadioButton,
                    |choice| {
                        let count = field.choices.len();
                        let start = key_id.clone();
                        let end = key_id.clone();
                        // The transcript binds these two keys as actions before
                        // raw key events reach the focused radio group.
                        choice
                            .on_action(cx.listener(
                                move |this, _: &crate::transcript::FirstMessage, w, cx| {
                                    this.choose_answer(&start, qi, 0, w, cx);
                                },
                            ))
                            .on_action(cx.listener(
                                move |this, _: &crate::transcript::LastMessage, w, cx| {
                                    this.choose_answer(&end, qi, count - 1, w, cx);
                                },
                            ))
                            .on_key_down(cx.listener(
                                move |this, event: &gpui::KeyDownEvent, w, cx| {
                                    if !event.keystroke.modifiers.modified()
                                        && let Some(index) =
                                            radio_target(&event.keystroke.key, oi, count)
                                    {
                                        cx.stop_propagation();
                                        this.choose_answer(&key_id, qi, index, w, cx);
                                    }
                                },
                            ))
                    },
                );
                let on_choice = cx.listener(move |this, _: &gpui::ClickEvent, w, cx| {
                    this.choose_answer(&active_id, qi, oi, w, cx);
                });
                choices = choices.child(if disabled {
                    description
                        .properties(|node| node.set_disabled())
                        .wrap(choice)
                        .into_any_element()
                } else {
                    description
                        .press(choice, on_choice)
                        .inset_focus()
                        .into_any_element()
                });
            }
            if !q.options.is_empty() {
                group = group.child(choices);
            }
            if let Some(input) = &field.input {
                group = group.child(
                    answer_field(
                        ("interaction-answer", qi),
                        q.prompt.clone(),
                        input,
                        form.sending || form.sent,
                        &scroll,
                        cx,
                    )
                    .properties(|node| node.set_role(accesskit::Role::MultilineTextInput)),
                );
            }
            block = block.child(group);
        }
        if let Some(error) = &form.error {
            block = block.child(
                div()
                    .text_color(rgb(Color::DangerText))
                    .child(error.clone()),
            );
        }
        let active_id = (turn, form.ask.id.clone());
        let disabled = !form.can_stash() || form.values(cx).is_err();
        let label = if form.sent {
            "Answer Sent"
        } else if form.sending {
            "Sending…"
        } else {
            "Send Answer"
        };
        // Native child Chats have no composer. Reserve its place for the
        // action so a long question never scrolls Send Answer out of reach.
        let pin = self
            .chat
            .child
            .as_ref()
            .is_some_and(|child| child.native.is_some());
        let button = answer_button(
            "answer-interaction",
            label,
            disabled,
            (!pin).then_some(&scroll),
            cx.listener(move |this, _, w, cx| {
                this.submit_interaction(active_id.0, &active_id.1, w, cx)
            }),
        );
        let footer = if pin {
            Some(button)
        } else {
            block = block.child(crate::views::row().child(button));
            None
        };
        Some(InteractionCard {
            body: if reveal {
                reveal_question(block, scroll)
            } else {
                block
            },
            footer,
        })
    }
    fn choose_answer(
        &mut self,
        active: &(Uuid, String),
        question: usize,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) =
            self.chat.form.as_mut().filter(|form| {
                form.turn == active.0 && form.ask.id == active.1 && form.can_stash()
            })
        else {
            return;
        };
        let Some((prompt, field)) = form
            .ask
            .questions
            .get(question)
            .zip(form.fields.get_mut(question))
        else {
            return;
        };
        let Some((option, focus)) = prompt.options.get(index).zip(field.choices.get(index)) else {
            return;
        };
        focus.focus(w);
        if !prompt.multiple {
            field.selected.clear();
            if let Some(input) = &field.input {
                input.update(cx, |input, cx| input.set_value("", w, cx));
            }
        }
        if !prompt.multiple || !field.selected.remove(&option.id) {
            field.selected.insert(option.id.clone());
        }
        form.error = None;
        if !prompt.multiple && form.ask.questions.len() == 1 {
            self.submit_interaction(active.0, &active.1, w, cx);
        } else {
            cx.notify();
        }
    }

    fn submit_interaction(
        &mut self,
        turn: Uuid,
        interaction: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self
            .chat
            .form
            .as_mut()
            .filter(|f| f.turn == turn && f.ask.id == interaction && f.can_stash())
        else {
            return;
        };
        let answers = match form.values(cx) {
            Ok(values) => values,
            Err(e) => {
                form.error = Some(e);
                cx.notify();
                return;
            }
        };
        form.sending = true;
        form.error = None;
        self.focus_chat(w, cx);
        let state = self.state.clone();
        let id = interaction.to_owned();
        let wire = id.clone();
        let send = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.answer_interaction(turn, &wire, &answers)
        });
        cx.spawn(async move |this, cx| {
            let result = send.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(form) = this
                    .chat
                    .form
                    .as_mut()
                    .filter(|f| f.turn == turn && f.ask.id == id)
                {
                    form.sending = false;
                    match result {
                        Ok(_) => form.sent = true,
                        Err(e) => form.error = Some(e.to_string()),
                    }
                    cx.notify()
                }
            });
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .chat
                    .form
                    .as_ref()
                    .is_some_and(|form| form.sent && form.turn == turn && form.ask.id == id)
                    && !this.chat.turns.iter().any(|record| {
                        record.request.id == turn
                            && record.interaction.as_ref().is_some_and(|ask| ask.id == id)
                    })
                {
                    this.chat.form = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radio_navigation_wraps_and_leaves_unrelated_keys_alone() {
        assert_eq!(radio_target("down", 2, 3), Some(0));
        assert_eq!(radio_target("left", 0, 3), Some(2));
        assert_eq!(radio_target("right", 0, 1), Some(0));
        assert_eq!(radio_target("up", 2, 3), Some(1));
        assert_eq!(radio_target("home", 1, 3), Some(0));
        assert_eq!(radio_target("end", 1, 3), Some(2));
        assert_eq!(radio_target("tab", 0, 1), None);
        assert_eq!(radio_target("enter", 0, 1), None);
        assert_eq!(radio_target("down", 0, 0), None);
    }

    #[test]
    fn answers_only_rejoin_the_exact_question_once() {
        let turn = Uuid::new_v4();
        let ask: Interaction = serde_json::from_value(serde_json::json!({
            "id":"route","kind":"question","questions":[
                {"id":"gate","prompt":"Where?", "allowText":true,"multiple":true,
                 "options":[{"id":"north","label":"North"}]}
            ]
        }))
        .unwrap();
        let mut drafts = AnswerDrafts::default();
        drafts.forms.push_back(FormDraft {
            turn,
            ask: ask.clone(),
            fields: vec![FieldDraft {
                selected: BTreeSet::from(["north".into()]),
                focused_choice: Some(0),
                text: TextDraft {
                    value: "Meet at six".into(),
                    ..Default::default()
                },
            }],
        });
        let mut changed = ask.clone();
        changed.questions[0].options[0].label = "South".into();
        assert!(drafts.take_fields(turn, &changed).is_empty());
        assert!(drafts.take_fields(Uuid::new_v4(), &ask).is_empty());
        let restored = drafts.take_fields(turn, &ask);
        assert_eq!(restored[0].text.value.as_ref(), "Meet at six");
        assert!(restored[0].selected.contains("north"));
        assert_eq!(restored[0].focused_choice, Some(0));
        assert!(drafts.take_fields(turn, &ask).is_empty());
    }
}
