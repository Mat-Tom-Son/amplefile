//! In-window setup and selection of the shared Worker Model.
use super::*;
use crate::dialog::{self, FileDialog};
use amplefile_engine::Harness;
use gpui::WeakEntity;

struct ConnectAi {
    state: PathBuf,
    owner: WeakEntity<FileManager>,
    setup: harness_setup::Controls,
    catalog: Option<Vec<HarnessModels>>,
    expanded: Option<Option<Harness>>,
    loading: bool,
    saving: bool,
    error: Option<String>,
    connected: Option<String>,
}

pub(crate) fn open(owner: &FileManager, w: &mut Window, cx: &mut Context<FileManager>) {
    if dialog::active(w, cx) {
        return;
    }
    let manager = cx.weak_entity();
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
            owner: manager,
            setup,
            catalog: None,
            expanded: None,
            loading: false,
            saving: false,
            error: None,
            connected: None,
        }
    });
    view.update(cx, |s, cx| {
        s.refresh_providers(cx);
        s.read_setup_states(cx);
    });
    FileDialog::new("Connect Your AI", move || view.clone()).show(w, cx);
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
                        s.connected = Some(format!(
                            "Worker Model set to {model_name} via {}.",
                            harness.label()
                        ));
                        let _ = s.owner.update(cx, |v, cx| v.read_saved_model(true, cx));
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(result) = &self.connected {
            return col().child(result.clone()).child(
                row().justify_end().child(
                    Button::new("finish-ai-setup")
                        .label("Done")
                        .primary()
                        .on_click(|_, w, cx| dialog::close(w, cx)),
                ),
            );
        }
        let mut body = col();
        match &self.catalog {
            None if self.loading => body = body.child(note("Loading AI Agent Apps…")),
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
                    let expanded = first.is_none() && shown == Some(harness);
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
                            .h(px(54.))
                            .justify_start()
                            .child(col().gap_1().child(title).child(note(subtitle)))
                            .disabled(self.saving)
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
                body = body.child(list);
            }
            None => (),
        }
        if let Some(error) = &self.error {
            body = body.child(note(error.clone())).child(
                Button::new("retry-ai-setup")
                    .label("Try Again")
                    .on_click(cx.listener(|s, _, _, cx| s.refresh_providers(cx))),
            );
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
