use super::*;
use crate::appearance::theme::Color;
use crate::{
    appearance::rgb,
    controls::Button,
    views::{caption, column},
};
use amplefile_engine::Interaction;
use amplefile_host::HostClient;
use gpui::{Div, FontWeight, div};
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
                    let input =
                        cx.new(|cx| InputState::new(window, cx).placeholder("Enter an answer"));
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
            error: None,
        }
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
                answers.push(text.to_string());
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
            "AmpleFile Agent"
        } else {
            self.folder
                .as_ref()
                .map_or("Worker", |folder| folder.name.as_str())
        }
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
            self.chat.form = None;
            return None;
        };
        if !self
            .chat
            .form
            .as_ref()
            .is_some_and(|f| f.turn == turn && f.ask.id == ask.id)
        {
            self.chat.form = Some(AnswerForm::new(turn, ask.clone(), window, cx));
        }
        let form = self.chat.form.as_ref()?;
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(9.))
            .border_1()
            .rounded(px(7.))
            .border_color(rgb(Color::ScrollbarThumb))
            .child(caption(format!("{} asks", self.question_origin())));
        for (qi, (q, field)) in form.ask.questions.iter().zip(&form.fields).enumerate() {
            block = block
                .children(q.header.as_ref().map(|header| caption(header.clone())))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(q.prompt.clone()),
                );
            if let Some(minimum) = q.min_selections.filter(|n| *n > 1) {
                block = block.child(caption(format!("Choose at least {minimum}.")));
            }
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
                let details = o
                    .description
                    .iter()
                    .chain(&o.preview)
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join("\n");
                block = block.child(
                    Button::new((gpui::SharedString::from(format!("question-{qi}")), oi))
                        .accessible_as(role, o.label.clone())
                        .accessible_properties(move |node| {
                            if !send_on_choice {
                                node.set_toggled(selected.into());
                            }
                            if !details.is_empty() {
                                node.set_description(details);
                            }
                        })
                        .h(gpui::auto())
                        .py(px(7.))
                        .child(
                            column()
                                .w_full()
                                .min_w_0()
                                .child(o.label.clone())
                                .children(o.description.as_ref().map(|text| caption(text.clone())))
                                .children(o.preview.as_ref().map(|text| {
                                    caption(text.clone())
                                        .font_family(crate::appearance::code_family())
                                })),
                        )
                        .disabled(form.sending)
                        .when(selected, |b| b.bg(rgb(Color::SelectedSurface)))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            let Some(f) = this.chat.form.as_mut().filter(|f| {
                                f.turn == active_id.0 && f.ask.id == active_id.1 && !f.sending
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
                        })),
                );
            }
            if let Some(input) = &field.input {
                block = block.child(crate::semantics::input(
                    ("interaction-answer", qi),
                    q.prompt.clone(),
                    input,
                    cx,
                    Input::new(input).w_full(),
                ));
            }
        }
        if let Some(error) = &form.error {
            block = block.child(
                div()
                    .text_color(rgb(Color::DangerText))
                    .child(error.clone()),
            );
        }
        let active_id = (turn, form.ask.id.clone());
        Some(
            block.child(
                Button::new("answer-interaction")
                    .disabled(form.sending || form.values(cx).is_err())
                    .accessible()
                    .label(if form.sending {
                        "Sending…"
                    } else {
                        "Send Answer"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.submit_interaction(active_id.0, &active_id.1, cx);
                    })),
            ),
        )
    }
    fn submit_interaction(&mut self, turn: Uuid, interaction: &str, cx: &mut Context<Self>) {
        let Some(form) = self
            .chat
            .form
            .as_mut()
            .filter(|f| f.turn == turn && f.ask.id == interaction && !f.sending)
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
                    if let Err(e) = result {
                        form.sending = false;
                        form.error = Some(e.to_string());
                    }
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify()
    }
}
