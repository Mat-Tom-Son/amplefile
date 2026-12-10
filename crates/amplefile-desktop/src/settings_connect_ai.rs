//! In-window setup and selection of the shared Worker Model.
use super::*;
use crate::appearance::theme::Color;
use crate::dialog::{self, FileDialog};
use crate::semantics::Description;
use accesskit::Role;
use amplefile_engine::Harness;

struct ConnectAi {
    state: PathBuf,
    setup: harness_setup::Controls,
    catalog: Option<Vec<HarnessModels>>,
    expanded: Option<Option<Harness>>,
    loading: bool,
    saving: bool,
    error: Option<String>,
    connected: Option<(String, &'static str)>,
    done_focus: FocusHandle,
    focus_done: bool,
}

pub(crate) fn open(owner: &FileManager, w: &mut Window, cx: &mut Context<FileManager>) {
    if dialog::active(w, cx) {
        return;
    }
    let state = owner.state.clone();
    let view = cx.new(|cx| {
        let setup = harness_setup::Controls::new(w, cx);
        cx.observe_window_activation(w, |s: &mut ConnectAi, w, cx| {
            if w.is_window_active() {
                s.refresh_providers(cx);
                s.read_setup_states(cx);
            }
        })
        .detach();
        ConnectAi {
            state,
            setup,
            catalog: None,
            expanded: None,
            loading: false,
            saving: false,
            error: None,
            connected: None,
            done_focus: cx.focus_handle(),
            focus_done: false,
        }
    });
    view.update(cx, |s, cx| {
        s.refresh_providers(cx);
        s.read_setup_states(cx);
    });
    FileDialog::new("Connect Your AI", move || view.clone())
        .width(amplefile_desktop::ui::tokens::CONNECT_AI_WIDTH)
        .show(w, cx);
}

impl ProviderSurface for ConnectAi {
    fn provider_controls(&self) -> &harness_setup::Controls {
        &self.setup
    }
    fn provider_controls_mut(&mut self) -> &mut harness_setup::Controls {
        &mut self.setup
    }
    fn provider_state(&self) -> &Path {
        &self.state
    }
    fn provider_error(&mut self, error: Option<String>) {
        self.error = error;
    }
    fn provider_busy(&self) -> bool {
        self.loading || self.saving
    }
    fn on_provider_surface(&self) -> bool {
        self.connected.is_none()
    }
    fn refresh_providers(&mut self, cx: &mut Context<Self>) {
        if self.provider_busy() || self.connected.is_some() {
            return;
        }
        self.loading = true;
        let state = self.state.clone();
        let request = cx
            .background_executor()
            .spawn(async move { HostClient::launch(&state)?.model_catalog(true) });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                match result {
                    Ok(catalog) => {
                        s.catalog = Some(catalog);
                        s.error = None;
                    }
                    Err(error) => s.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl ConnectAi {
    fn choose(&mut self, harness: Harness, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(model) = self
            .catalog
            .iter()
            .flatten()
            .find(|row| row.status.harness == harness && row.ready())
            .and_then(|row| row.models.first())
        else {
            return;
        };
        let model_name = model.name.clone();
        let choice = ModelChoice {
            id: harness,
            model: model.id.clone(),
            thinking: None,
        };
        let state = self.state.clone();
        self.saving = true;
        self.error = None;
        let request = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.choose_model(None, None, Some(choice))
        });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |s, cx| {
                s.saving = false;
                match result {
                    Ok(_) => {
                        s.connected = Some((model_name, harness.label()));
                        s.focus_done = true;
                        crate::models::changed(cx);
                    }
                    Err(error) => s.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for ConnectAi {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((model, app)) = &self.connected {
            let result = format!("Worker Model set to {model} via {app}.");
            let focus = self.done_focus.clone();
            if std::mem::take(&mut self.focus_done) {
                let view = cx.weak_entity();
                w.on_next_frame(move |w, _| {
                    if view.upgrade().is_some() {
                        focus.focus(w);
                    }
                });
            }
            return col()
                .child(
                    Description::new("ai-connected", Role::Status, result.clone())
                        .properties(|node| node.set_live(accesskit::Live::Polite))
                        .wrap(
                            row()
                                .child(
                                    gpui::svg()
                                        .path("check")
                                        .size(ICON_GUTTER)
                                        .text_color(rgb(Color::SuccessText)),
                                )
                                .child(result.clone()),
                        ),
                )
                .child(
                    row().justify_end().child(
                        div()
                            .id("finish-ai-focus")
                            .track_focus(&self.done_focus)
                            .map(|target| Select::focus_target(crate::appearance::ui(), target))
                            .focus(|style| style.border_1().border_color(rgb(Color::AccentText)))
                            .on_key_down(|event: &gpui::KeyDownEvent, w, cx| {
                                if matches!(event.keystroke.key.as_ref(), "enter" | "space") {
                                    dialog::close(w, cx);
                                    cx.stop_propagation();
                                }
                            })
                            .child(
                                Button::new("finish-ai-setup")
                                    .design(ButtonSize::Dialog)
                                    .label("Done")
                                    .accessible()
                                    .accessible_focus(self.done_focus.clone())
                                    .primary()
                                    .on_click(|_, w, cx| dialog::close(w, cx)),
                            ),
                    ),
                );
        }
        let mut body = col();
        match &self.catalog {
            None if self.loading => {
                body = body.child(
                    row()
                        .gap(SPACE_6)
                        .child(crate::controls::spinner("connect-ai-list-busy", 16.))
                        .child(note("Loading AI Agent Apps…")),
                )
            }
            Some(catalog) if catalog.is_empty() => {
                body = body.child(note("No AI agent apps found."))
            }
            Some(catalog) => {
                let ready = catalog.iter().any(HarnessModels::ready);
                let continuing = catalog
                    .iter()
                    .find(|row| {
                        self.setup
                            .states
                            .get(&row.status.harness)
                            .is_some_and(|op| op.phase != amplefile_engine::SetupPhase::Failed)
                    })
                    .map(|row| row.status.harness);
                let shown = self.expanded.unwrap_or_else(|| {
                    continuing.or_else(|| (!ready).then(|| catalog[0].status.harness))
                });
                body = body.child(note(if ready {
                    "Choose the app for your Worker Model."
                } else {
                    "Install an AI agent app and sign in. AmpleFile checks again when you return."
                }));
                let mut list = settings_card();
                for app in catalog {
                    let harness = app.status.harness;
                    let first = app.models.first().filter(|_| app.ready());
                    let usable = first.is_some();
                    let expanded = !usable && shown == Some(harness);
                    let title = first.map_or_else(
                        || harness.label().to_owned(),
                        |_| format!("Use {}", harness.label()),
                    );
                    let subtitle = first.map_or_else(
                        || self.provider_status(app),
                        |model| format!("Ready · {}", model.name),
                    );
                    list = list.child(
                        Button::new(("connect-ai-app", harness as usize))
                            .ghost()
                            .design(ButtonSize::Settings)
                            .h(CONNECT_AI_MODEL_HEIGHT)
                            .justify_start()
                            .w_full()
                            .accessible_as(Role::Button, title.clone())
                            .accessible_properties(move |node| {
                                if !usable {
                                    node.set_expanded(expanded);
                                }
                            })
                            .child(
                                row()
                                    .w_full()
                                    .justify_between()
                                    .child(
                                        col()
                                            .gap_1()
                                            .items_start()
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(title),
                                            )
                                            .child(
                                                row()
                                                    .when(first.is_some(), |line| {
                                                        line.child(
                                                            gpui::svg()
                                                                .path("check")
                                                                .size(SMALL_ICON)
                                                                .text_color(rgb(
                                                                    Color::SuccessText,
                                                                )),
                                                        )
                                                    })
                                                    .child(note(subtitle)),
                                            ),
                                    )
                                    .when(first.is_none(), |line| {
                                        line.child(crate::controls::Chevron::setup(
                                            ("connect-ai-chevron", harness as usize),
                                            expanded,
                                        ))
                                    }),
                            )
                            .disabled(first.is_some() && self.saving)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                if app_is_ready(s, harness) {
                                    s.choose(harness, cx);
                                } else {
                                    s.expanded = Some((!expanded).then_some(harness));
                                    cx.notify();
                                }
                            })),
                    );
                    if expanded {
                        list = list.child(self.setup_controls(app, cx));
                    }
                }
                body = body.child(
                    Description::new("ai-app-list", Role::Group, "AI Agent Apps").wrap(list),
                );
            }
            None => (),
        }
        if let Some(error) = &self.error {
            body = body.child(
                Description::new("ai-setup-error", Role::Alert, error.clone())
                    .wrap(note(error.clone()).text_color(rgb(Color::DangerText))),
            );
            if self.catalog.is_none() {
                body = body.child(
                    Button::new("retry-ai-setup")
                        .design(ButtonSize::Settings)
                        .label("Try Again")
                        .accessible()
                        .disabled(self.loading)
                        .on_click(cx.listener(|s, _, _, cx| s.refresh_providers(cx))),
                );
            }
        }
        body
    }
}

fn app_is_ready(dialog: &ConnectAi, harness: Harness) -> bool {
    dialog
        .catalog
        .iter()
        .flatten()
        .any(|app| app.status.harness == harness && app.ready())
}
