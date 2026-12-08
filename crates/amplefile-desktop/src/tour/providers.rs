//! Inline provider setup and Worker Model selection use the same Engine and control implementations as Settings.
use super::*;
use crate::appearance::theme::Color;
use crate::controls::ControlFeedback;
use crate::semantics::{self, Description};
use accesskit::Role;
impl FileManager {
    pub(crate) fn read_tour_apps(&mut self, cx: &mut Context<Self>) {
        self.tour.check += 1;
        let check = self.tour.check;
        self.tour.checking = true;
        self.tour.error = None;
        let ticket = self.tour.serial;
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
                if v.tour.serial != ticket || v.tour.check != check {
                    return;
                }
                v.tour.checking = false;
                match result {
                    Ok((catalog, choice)) => {
                        v.tour.catalog = Some(catalog);
                        v.tour.choice = choice;
                    }
                    Err(e) => v.tour.error = Some(e.to_string()),
                }
                v.tour.selected = v
                    .tour
                    .selected
                    .min(v.tour.controls(Model).len().saturating_sub(1));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn tour_pick_first(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let query = self
            .tour
            .filter
            .as_ref()
            .map(|f| f.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        if let Some(choice) = self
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
            self.tour.focus.focus(w);
            self.tour_choose_model(choice, cx);
        }
    }
    /// The chooser writes the shared Worker default, independent of the folder shown.
    pub fn tour_choose_model(&mut self, choice: ModelChoice, cx: &mut Context<Self>) {
        if self.tour.step != Some(Model) || self.tour.busy {
            return;
        }
        let valid = self.tour.catalog.as_ref().is_some_and(|c| {
            c.iter().any(|h| {
                h.ready()
                    && h.status.harness == choice.id
                    && h.models.iter().any(|m| m.id == choice.model)
            })
        });
        if !valid {
            return;
        }
        self.tour.busy = true;
        let serial = self.tour.serial;
        let state = self.state.clone();
        let save = choice.clone();
        let op = cx.background_executor().spawn(async move {
            amplefile_host::HostClient::launch(&state)?.choose_model(None, None, Some(save))
        });
        cx.spawn(async move |v, cx| {
            let saved = op.await;
            let _ = v.update(cx, |v, cx| {
                if v.tour.serial != serial {
                    return;
                }
                v.tour.busy = false;
                match saved {
                    Ok(()) => {
                        v.tour.choice = Some(choice);
                        v.tour.picker = false;
                        v.read_saved_model(true, cx);
                    }
                    Err(e) => v.tour.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn tour_ai(&self, cx: &Context<Self>) -> Div {
        use gpui_component::{Disableable, Sizable};
        let mut body = div().flex().flex_col().gap(px(6.));
        let Some(catalog) = self.tour.catalog.as_ref() else {
            return body;
        };
        if self.tour.has_ready() {
            let label = self.tour.choice.as_ref().map_or_else(
                || "Choose a Model".into(),
                |c| models::display_name(catalog, c),
            );
            let trigger = div()
                .id("tour-models")
                .flex()
                .flex_1()
                .min_w_0()
                .justify_between()
                .items_center()
                .filled_feedback(crate::appearance::rgb(Color::Card))
                .border_1()
                .border_color(crate::appearance::rgb(Color::Border))
                .rounded(px(6.))
                .h(px(28.))
                .px(px(9.))
                .child(div().truncate().child(label.clone()))
                .child("⌄");
            let trigger = Description::new(
                "tour-model-trigger",
                Role::Button,
                format!("Worker Model, {label}"),
            )
            .properties(|node| {
                node.set_has_popup(accesskit::HasPopup::Listbox);
                node.set_expanded(self.tour.picker);
            })
            .press(
                trigger,
                cx.listener(|s, _, w, cx| s.tour_command(Model, Command::Models, w, cx)),
            );
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(13.))
                    .child("Worker Model")
                    .child(trigger),
            );
            if self.tour.picker
                && let Some(field) = self.tour.filter.as_ref()
            {
                let ready = catalog
                    .iter()
                    .filter(|h| h.ready())
                    .cloned()
                    .collect::<Vec<_>>();
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .p(px(5.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(crate::appearance::rgb(Color::Border))
                        .bg(crate::appearance::rgb(Color::Stripe))
                        .child(semantics::input(
                            "tour-model-filter",
                            "Search Models",
                            field,
                            cx,
                            Input::new(field).small(),
                        ))
                        .child(models::options(
                            &ready,
                            self.tour.choice.as_ref(),
                            &field.read(cx).value().trim().to_lowercase(),
                            |s, c, cx| s.tour_choose_model(c, cx),
                            cx,
                        )),
                );
            }
        }
        let mut apps = div()
            .flex()
            .flex_col()
            .border_1()
            .border_color(crate::appearance::rgb(Color::Border))
            .rounded(px(9.))
            .overflow_hidden();
        let mut ordered = catalog
            .iter()
            .filter(|h| !harness_setup::other(h))
            .collect::<Vec<_>>();
        ordered.sort_by_key(|h| !h.ready());
        for h in ordered {
            apps = apps.child(self.setup_controls(h, cx));
        }
        if let Some(other) = catalog.iter().find(|h| harness_setup::other(h)) {
            let expanded = self.provider_controls().other_open;
            apps = apps.child(
                Description::new("tour-other-apps", Role::Button, "Other AI Agent Apps")
                    .properties(|node| node.set_expanded(expanded))
                    .press(
                        div()
                            .id("tour-other-apps")
                            .px(px(11.))
                            .py(px(5.))
                            .text_size(px(12.))
                            .text_color(crate::appearance::rgb(Color::TextMuted))
                            .control_feedback()
                            .child(if self.provider_controls().other_open {
                                "⌄   Other AI Agent Apps"
                            } else {
                                "›   Other AI Agent Apps"
                            }),
                        cx.listener(|s, _, _, cx| s.toggle_other_apps(cx)),
                    ),
            );
            if self.provider_controls().other_open {
                apps = apps.child(self.setup_controls(other, cx));
            }
        }
        body = body.child(apps);
        if !self.tour.has_ready() {
            let label = if self.tour.checking {
                "Checking…"
            } else {
                "Check Again"
            };
            let button = crate::controls::Button::new("tour-check")
                .compact()
                .ghost()
                .label(label)
                .accessible()
                .disabled(self.tour.checking)
                .on_click(cx.listener(|s, _, _, cx| s.check_providers(cx)));
            body = body.child(button);
        }
        body
    }
}
impl ProviderSurface for FileManager {
    fn provider_controls(&self) -> &harness_setup::Controls {
        self.tour.setup.as_ref().expect("AI apps step initialized")
    }
    fn provider_controls_mut(&mut self) -> &mut harness_setup::Controls {
        self.tour.setup.as_mut().expect("AI apps step initialized")
    }
    fn provider_state(&self) -> &Path {
        &self.state
    }
    fn provider_error(&mut self, error: Option<String>) {
        self.tour.error = error;
    }
    fn provider_busy(&self) -> bool {
        self.tour.checking || self.tour.busy
    }
    fn on_provider_surface(&self) -> bool {
        self.tour.step == Some(Model)
    }
    fn refresh_providers(&mut self, cx: &mut Context<Self>) {
        self.read_tour_apps(cx);
    }
    fn compact_providers(&self) -> bool {
        true
    }
}
