//! Inline provider setup and Worker Model selection use the same Engine and control implementations as Settings.
use super::*;
use crate::semantics::{self, Description};
use accesskit::Role;
use amplefile_desktop::ui::{ModelCatalog, TourCard};
impl FileManager {
    pub(crate) fn read_tour_apps(&mut self, cx: &mut Context<Self>) {
        self.chrome.tour.check += 1;
        let check = self.chrome.tour.check;
        self.chrome.tour.checking = true;
        self.chrome.tour.error = None;
        let ticket = self.chrome.tour.serial;
        let state = self.state.clone();
        let load = cx.background_executor().spawn(async move {
            let client = amplefile_host::HostClient::launch(&state)?;
            let catalog = client.model_catalog(true)?;
            let model = match client.saved_model(None, None)? {
                Some(saved) => Some(saved),
                None if catalog.iter().any(HarnessModels::ready) => {
                    client.resolve_model(None, None).ok()
                }
                None => None,
            };
            Ok::<_, io::Error>((catalog, model))
        });
        cx.spawn(async move |v, cx| {
            let result = load.await;
            let _ = v.update(cx, |v, cx| {
                if v.chrome.tour.serial != ticket || v.chrome.tour.check != check {
                    return;
                }
                v.chrome.tour.checking = false;
                match result {
                    Ok((catalog, choice)) => {
                        v.chrome.tour.catalog = Some(catalog);
                        v.chrome.tour.choice = choice;
                    }
                    Err(e) => v.chrome.tour.error = Some(e.to_string()),
                }
                v.chrome.tour.selected = v
                    .chrome
                    .tour
                    .selected
                    .min(v.chrome.tour.controls(Model).len().saturating_sub(1));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn tour_pick_first(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let query = self
            .chrome
            .tour
            .filter
            .as_ref()
            .map(|f| f.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        if let Some(choice) = self
            .chrome
            .tour
            .catalog
            .as_ref()
            .into_iter()
            .flatten()
            .filter(|h| h.ready())
            .find_map(|h| {
                h.models
                    .iter()
                    .find(|m| models::matches(h, m, &query))
                    .map(|m| ModelChoice {
                        id: h.status.harness,
                        model: m.id.clone(),
                        thinking: None,
                    })
            })
        {
            self.chrome.tour.focus.focus(w);
            self.tour_choose_model(choice, cx);
        }
    }
    /// The chooser writes the shared Worker default, independent of the folder shown.
    pub fn tour_choose_model(&mut self, choice: ModelChoice, cx: &mut Context<Self>) {
        if self.chrome.tour.step != Some(Model) || self.chrome.tour.busy {
            return;
        }
        let valid = self.chrome.tour.catalog.as_ref().is_some_and(|c| {
            c.iter().any(|h| {
                h.ready()
                    && h.status.harness == choice.id
                    && h.models.iter().any(|m| m.id == choice.model)
            })
        });
        if !valid {
            return;
        }
        self.chrome.tour.busy = true;
        let serial = self.chrome.tour.serial;
        let state = self.state.clone();
        let save = choice.clone();
        let op = cx.background_executor().spawn(async move {
            amplefile_host::HostClient::launch(&state)?.choose_model(None, None, Some(save))
        });
        cx.spawn(async move |v, cx| {
            let saved = op.await;
            let _ = v.update(cx, |v, cx| {
                if v.chrome.tour.serial != serial {
                    return;
                }
                v.chrome.tour.busy = false;
                match saved {
                    Ok(()) => {
                        v.chrome.tour.choice = Some(choice);
                        v.chrome.tour.picker = false;
                        v.read_saved_model(true, cx);
                    }
                    Err(e) => v.chrome.tour.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn tour_ai(&self, cx: &Context<Self>) -> Div {
        use gpui_component::{Disableable, Sizable};
        let ui = appearance::ui();
        let mut body = div().flex().flex_col();
        let Some(catalog) = self.chrome.tour.catalog.as_ref() else {
            return body;
        };
        if self.chrome.tour.has_ready() {
            let label = self.chrome.tour.choice.as_ref().map_or_else(
                || "Choose a Model".into(),
                |c| models::display_name(catalog, c),
            );
            let trigger = ModelCatalog::trigger(
                ui,
                "tour-models",
                label.clone(),
                crate::controls::Chevron::catalog("tour-model-chevron", self.chrome.tour.picker),
            );
            let trigger = Description::new(
                "tour-model-trigger",
                Role::Button,
                format!("Worker Model, {label}"),
            )
            .properties(|node| {
                node.set_has_popup(accesskit::HasPopup::Listbox);
                node.set_expanded(self.chrome.tour.picker);
            })
            .press(
                trigger,
                cx.listener(|s, _, w, cx| s.tour_command(Model, Command::Models, w, cx)),
            );
            body = body.child(ModelCatalog::field(ui, "Worker Model", trigger));
            let picker = self
                .chrome
                .tour
                .filter
                .as_ref()
                .filter(|_| self.chrome.tour.picker)
                .map(|field| {
                    let ready = catalog
                        .iter()
                        .filter(|h| h.ready())
                        .cloned()
                        .collect::<Vec<_>>();
                    ModelCatalog::popup(ui)
                        .child(semantics::input(
                            "tour-model-filter",
                            "Search Models",
                            field,
                            cx,
                            Input::new(field).small(),
                        ))
                        .child(models::options(
                            &ready,
                            self.chrome.tour.choice.as_ref(),
                            &field.read(cx).value().trim().to_lowercase(),
                            |s, c, cx| s.tour_choose_model(c, cx),
                            cx,
                        ))
                });
            body = body.child(crate::motion::InlineCatalog::new(
                "tour-model-catalog",
                picker,
            ));
        }
        let mut apps = TourCard::providers(ui);
        let mut ordered = catalog
            .iter()
            .filter(|h| !harness_setup::other(h))
            .collect::<Vec<_>>();
        ordered.sort_by_key(|h| !h.ready());
        for h in ordered {
            apps = apps.child(self.setup_controls(h, cx));
        }
        if let Some(other) = catalog.iter().find(|h| harness_setup::other(h)) {
            let open = self.provider_controls().other_open;
            apps = apps.child(
                crate::controls::Disclosure::new(
                    "tour-other-apps",
                    "Other AI Agent Apps",
                    open,
                    cx.listener(|s, _, _, cx| s.toggle_other_apps(cx)),
                )
                .when(open, |disclosure| {
                    disclosure.body(self.setup_controls(other, cx))
                }),
            );
        }
        body = body.child(apps);
        if !self.chrome.tour.has_ready() {
            let label = if self.chrome.tour.checking {
                "Checking…"
            } else {
                "Check Again"
            };
            let button = crate::controls::Button::new("tour-check")
                .compact()
                .ghost()
                .label(label)
                .accessible()
                .disabled(self.chrome.tour.checking)
                .on_click(cx.listener(|s, _, _, cx| s.check_providers(cx)));
            body = body.child(button);
        }
        body
    }
}
impl ProviderSurface for FileManager {
    fn provider_controls(&self) -> &harness_setup::Controls {
        &self.chrome.tour.setup
    }
    fn provider_controls_mut(&mut self) -> &mut harness_setup::Controls {
        &mut self.chrome.tour.setup
    }
    fn provider_state(&self) -> &Path {
        &self.state
    }
    fn provider_error(&mut self, error: Option<String>) {
        self.chrome.tour.error = error;
    }
    fn provider_busy(&self) -> bool {
        self.chrome.tour.checking || self.chrome.tour.busy
    }
    fn on_provider_surface(&self) -> bool {
        self.chrome.tour.step == Some(Model)
    }
    fn refresh_providers(&mut self, cx: &mut Context<Self>) {
        self.read_tour_apps(cx);
    }
    fn compact_providers(&self) -> bool {
        true
    }
}
