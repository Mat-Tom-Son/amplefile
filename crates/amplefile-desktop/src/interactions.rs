use super::*;
use crate::appearance::theme::Color;
use crate::{
    appearance::rgb,
    controls::Button,
    views::{caption, column},
};
use amplefile_desktop::ui::{WorkQuestion, tokens::*};
use amplefile_engine::Interaction;
use amplefile_host::HostClient;
use gpui::{Div, div};
use gpui_component::{
    Disableable,
    input::{Input, InputState},
};
use serde_json::{Map, Value};

pub struct AnswerForm {
    turn: Uuid,
    ask: Interaction,
    fields: Vec<Field>,
    sending: bool,
    sent: bool,
    error: Option<String>,
}
struct Field {
    selected: BTreeSet<String>,
    input: Option<Entity<InputState>>,
}
impl AnswerForm {
    fn new(
        turn: Uuid,
        ask: Interaction,
        window: &mut Window,
        cx: &mut Context<FileManager>,
    ) -> Self {
        let fields = ask
            .questions
            .iter()
            .map(|q| Field {
                selected: BTreeSet::new(),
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
                    });
                    cx.observe(&input, |_, _, cx| cx.notify()).detach();
                    input
                }),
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

    pub fn interaction_form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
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
                return Some(
                    div().child(
                        Button::new("interaction-sent")
                            .compact()
                            .accessible()
                            .label("Answer Sent")
                            .disabled(true),
                    ),
                );
            }
            self.chat.form = None;
            return None;
        };
        if !self
            .chat
            .form
            .as_ref()
            .is_some_and(|f| f.turn == turn && f.ask.id == ask.id)
        {
            let drafts = &mut self.chat.interaction_drafts;
            let draft = drafts
                .iter()
                .position(|form| form.turn == turn && form.ask.id == ask.id)
                .and_then(|index| drafts.remove(index));
            self.chat.form =
                Some(draft.unwrap_or_else(|| AnswerForm::new(turn, ask.clone(), window, cx)));
        }
        let form = self.chat.form.as_ref()?;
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
                .child(WorkQuestion::prompt(ui, q.prompt.clone()));
            if let Some(minimum) = q.min_selections.filter(|n| *n > 1) {
                group = group.child(caption(format!("Choose at least {minimum}.")));
            }
            let mut chips = div().flex().flex_wrap().gap(SPACE_6);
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
                let choice = crate::motion::chat::question_choice(
                    Button::new((gpui::SharedString::from(format!("question-{qi}")), oi)),
                    selected,
                    cx,
                )
                .accessible_as(role, name)
                .accessible_properties(move |node| {
                    if !send_on_choice {
                        node.set_toggled(selected.into());
                    }
                })
                .h(gpui::auto())
                .max_w_full()
                .py(SPACE_7)
                .px(CARET_ICON)
                .min_h(SEARCH_TOOL_WIDTH)
                .child(
                    column()
                        .w_full()
                        .min_w_0()
                        .child(o.label.clone())
                        .children(
                            o.description
                                .as_ref()
                                .map(|text| WorkQuestion::heading(ui, text.clone()).mt(SPACE_4)),
                        )
                        .children(o.preview.as_ref().map(|text| {
                            caption(text.clone()).font_family(crate::appearance::code_family())
                        })),
                )
                .disabled(form.sending || form.sent)
                .on_click(cx.listener(move |this, _, w, cx| {
                    let Some(f) = this.chat.form.as_mut().filter(|f| {
                        f.turn == active_id.0 && f.ask.id == active_id.1 && f.can_stash()
                    }) else {
                        return;
                    };
                    let field = &mut f.fields[qi];
                    let remove = !send_on_choice && field.selected.contains(&option);
                    if !multiple {
                        field.selected.clear();
                        if let Some(input) = &field.input {
                            input.update(cx, |s, cx| s.set_value("", w, cx));
                        }
                    }
                    if remove {
                        field.selected.remove(&option);
                    } else {
                        field.selected.insert(option.clone());
                    }
                    f.error = None;
                    if send_on_choice {
                        this.submit_interaction(active_id.0, &active_id.1, cx);
                    } else {
                        cx.notify();
                    }
                }));
                chips = chips.child(
                    div()
                        .relative()
                        .max_w_full()
                        .child(choice)
                        .children(selected.then(crate::motion::chat::question_choice_inset)),
                );
            }
            if !q.options.is_empty() {
                group = group.child(chips);
            }
            if let Some(input) = &field.input {
                group = group.child(crate::motion::chat::QuestionField {
                    id: ("interaction-field", qi).into(),
                    focus: input.read(cx).focus_handle(cx),
                    input: crate::semantics::input(
                        ("interaction-answer", qi),
                        q.prompt.clone(),
                        input,
                        cx,
                        WorkQuestion::field_input(
                            ui,
                            Input::new(input)
                                .w_full()
                                .disabled(form.sending || form.sent)
                                .appearance(false),
                        ),
                    )
                    .properties(|node| node.set_role(accesskit::Role::MultilineTextInput))
                    .into_any_element(),
                });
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
        let button = WorkQuestion::answer(ui, "answer-interaction", label, disabled);
        let action = crate::semantics::Description::new(
            "answer-interaction",
            accesskit::Role::Button,
            label,
        );
        let button = if disabled {
            action
                .properties(|node| node.set_disabled())
                .wrap(button)
                .into_any_element()
        } else {
            action
                .press(
                    button,
                    cx.listener(move |this, _, _, cx| {
                        this.submit_interaction(active_id.0, &active_id.1, cx);
                    }),
                )
                .into_any_element()
        };
        Some(block.child(crate::views::row().child(button)))
    }
    fn submit_interaction(&mut self, turn: Uuid, interaction: &str, cx: &mut Context<Self>) {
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
