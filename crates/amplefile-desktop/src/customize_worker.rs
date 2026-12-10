use super::*;
use crate::{models, views::caption};
use amplefile_engine::{HarnessModels, ModelChoice};
use gpui_component::v_flex;

pub(super) struct Models {
    filter: Entity<InputState>,
    catalog: Vec<HarnessModels>,
    choice: Option<ModelChoice>,
    overridden: bool,
    open: bool,
    loading: bool,
    pub saving: bool,
    error: Option<String>,
}

impl Models {
    pub fn new(w: &mut Window, cx: &mut Context<Customize>) -> Self {
        let filter = cx.new(|cx| InputState::new(w, cx).placeholder("Search models"));
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        Self {
            filter,
            catalog: vec![],
            choice: None,
            overridden: false,
            open: false,
            loading: false,
            saving: false,
            error: None,
        }
    }
}

impl Customize {
    pub(super) fn read_models(&mut self, cx: &mut Context<Self>) {
        self.models.loading = true;
        self.models.error = None;
        let state = self.state.clone();
        let id = self.folder.id.clone();
        let work = cx.background_executor().spawn(async move {
            let host = HostClient::connect(&state)?;
            let models = host.model_catalog(false)?;
            let preferences = host.model_preferences()?;
            let choice = preferences.resolve(Some(&id), None, &models).ok();
            Ok::<_, std::io::Error>((models, choice, preferences.overrides(&id, None)))
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.models.loading = false;
                match result {
                    Ok((models, choice, overridden)) => {
                        view.models.catalog = models;
                        view.models.choice = choice;
                        view.models.overridden = overridden;
                    }
                    Err(error) => view.models.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_worker_model(
        &mut self,
        choice: Option<ModelChoice>,
        window: gpui::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        if self.models.loading || self.models.saving {
            return;
        }
        self.models.saving = true;
        self.models.open = false;
        let state = self.state.clone();
        let id = self.folder.id.clone();
        let work = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.choose_model(Some(&id), None, choice)
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = window.update(cx, |_, w, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.models.saving = false;
                    match result {
                        Ok(()) => {
                            models::changed(cx);
                            view.read_models(cx);
                        }
                        Err(error) => {
                            view.cancel_pending_close();
                            view.models.error = Some(error.to_string());
                        }
                    }
                    view.close_if_saved(w, cx);
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn save_instructions(&mut self, w: &Window, cx: &mut Context<Self>) {
        if !self.loaded || self.instructions_save == FieldSave::Saving {
            return;
        }
        let text = self.instructions_input.read(cx).value().to_string();
        if text == self.instructions {
            return;
        }
        self.instructions_save = FieldSave::Saving;
        self.instructions_error = None;
        let state = self.state.clone();
        let id = self.folder.id.clone();
        let work = cx.background_executor().spawn(async move {
            let act = FolderAct::WorkerInstructions {
                text: text.clone(),
                append: false,
            };
            HostClient::connect(&state)?.act(Uuid::new_v4(), &id, act, Surface::MainWindow)?;
            Ok::<_, std::io::Error>(text)
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, w, cx| {
                match result {
                    Ok(text) => {
                        view.instructions = text;
                        view.instructions_save = FieldSave::Saved;
                    }
                    Err(error) => {
                        view.instructions_save = FieldSave::Pristine;
                        view.instructions_error = Some(error.to_string());
                    }
                }
                view.close_if_saved(w, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn worker_section(&self, w: &Window, cx: &Context<Self>) -> gpui::Div {
        let ui = crate::appearance::ui();
        let picker = &self.models;
        let label = if picker.loading {
            "Loading Models…".into()
        } else if picker.saving {
            "Saving…".into()
        } else {
            picker.choice.as_ref().map_or_else(
                || "Choose Model".into(),
                |choice| models::display_name(&picker.catalog, choice),
            )
        };
        let mut section = v_flex()
            .gap(SPACE_8)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Worker"))
            .child(Card::render(
                ui,
                [SettingsRow::render(
                    ui,
                    "Model",
                    Some("Applies to the Worker’s next message".into()),
                    Select::style(ui, Button::new("worker-model"))
                        .w(CUSTOMIZE_MODEL_WIDTH)
                        .max_w(gpui::relative(0.66))
                        .accessible_as(accesskit::Role::Button, label.clone())
                        .child(Select::label(ui, label))
                        .disabled(picker.loading || picker.saving)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.models.open = !view.models.open;
                            cx.notify();
                        })),
                    false,
                )],
            ))
            .children(picker.error.as_ref().map(|error| {
                v_flex().child(caption(error.clone())).child(
                    Button::new("retry-worker-models")
                        .design(ButtonSize::Settings)
                        .label("Try Again")
                        .accessible()
                        .on_click(cx.listener(|view, _, _, cx| view.read_models(cx))),
                )
            }));
        let contents = picker.open.then(|| {
            let window = w.window_handle();
            v_flex()
                .gap(SPACE_5)
                .child(crate::semantics::input(
                    "search-worker-models",
                    "Search Models",
                    &picker.filter,
                    cx,
                    Field::input(ui, FieldKind::Customize, Input::new(&picker.filter)),
                ))
                .child(models::options(
                    &picker.catalog,
                    picker.choice.as_ref(),
                    &picker.filter.read(cx).value().to_lowercase(),
                    move |view, choice, cx| view.choose_worker_model(Some(choice), window, cx),
                    cx,
                ))
                .when(picker.overridden, |section| {
                    section.child(
                        Button::new("use-worker-default")
                            .design(ButtonSize::Compact)
                            .label("Use Default")
                            .accessible()
                            .compact()
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.choose_worker_model(None, window, cx)
                            })),
                    )
                })
        });
        section = section.child(crate::motion::InlineCatalog::new(
            "customize-model-catalog",
            contents,
        ));
        section
            .child(
                crate::views::row().gap(SPACE_5)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Instructions"))
                    .child(super::role::info_note(
                        "instructions-note", "About Instructions",
                        "These instructions stay on this computer and apply to every message the Worker receives.",
                    ))
                    .child(div().flex_1())
                    .children(self.instructions_save.status("customize-instructions-save")),
            )
            .child(
                v_flex()
                    .id("worker-instructions-field")
                    .w_full()
                    .gap(SPACE_4)
                    .capture_action(cx.listener(
                        |view, enter: &gpui_component::input::Enter, w, cx| {
                            if enter.secondary {
                                cx.stop_propagation();
                                view.save_instructions(w, cx);
                            }
                        },
                    ))
                    .child(
                        crate::semantics::input(
                            "worker-instructions",
                            "Instructions",
                            &self.instructions_input,
                            cx,
                            Field::input(
                                ui,
                                FieldKind::Multiline,
                                Input::new(&self.instructions_input)
                                    .disabled(self.instructions_save == FieldSave::Saving),
                            )
                            .h(gpui::Pixels::from(self.instructions_height)),
                        ),
                    )
                    .child(
                        div()
                            .id("instructions-resize-handle")
                            .w_full()
                            .h(SPACE_10)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_ns_resize()
                            .rounded(RADIUS_SMALL)
                            .hover(|s| s.bg(ui.palette.hover))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|view, event: &gpui::MouseDownEvent, _, cx| {
                                    view.instructions_drag =
                                        Some((event.position.y.into(), view.instructions_height));
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .w(SPACE_30)
                                    .h(SPACE_3)
                                    .rounded_full()
                                    .bg(ui.palette.card_border),
                            ),
                    ),
            )
            .children(self.instructions_error.as_ref().map(|error| {
                v_flex().child(caption(error.clone())).child(
                    Button::new("retry-instructions")
                        .design(ButtonSize::Compact)
                        .accessible()
                        .compact()
                        .label("Try Again")
                        .on_click(cx.listener(|view, _, w, cx| view.save_instructions(w, cx))),
                )
            }))
    }
}
