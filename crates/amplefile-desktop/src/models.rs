mod composer;
use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::Button;
use amplefile_desktop::ui::{ModelCatalog, tokens::*};
use amplefile_engine::{HarnessModels, ModelChoice, ModelInfo};
use amplefile_host::HostClient;
use gpui::{Div, SharedString, div};
use gpui_component::{
    Sizable,
    input::{InputEvent, InputState},
};

pub fn model_info<'a>(catalog: &'a [HarnessModels], choice: &ModelChoice) -> Option<&'a ModelInfo> {
    catalog
        .iter()
        .find(|p| p.status.harness == choice.id)?
        .models
        .iter()
        .find(|m| m.id == choice.model || m.aliases.contains(&choice.model))
}

pub fn display_name(catalog: &[HarnessModels], choice: &ModelChoice) -> String {
    model_info(catalog, choice).map_or_else(|| choice.model.clone(), |m| m.name.clone())
}

fn level_name(value: &str) -> String {
    if value == "xhigh" {
        return "Extra High".into();
    }
    let mut chars = value.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

pub fn matches(provider: &HarnessModels, model: &ModelInfo, query: &str) -> bool {
    provider.ready()
        && format!(
            "{} {} {}",
            provider.status.harness.label(),
            model.name,
            model.id
        )
        .to_lowercase()
        .contains(query)
}

pub fn visible_reasoning<'a>(
    catalog: &'a [HarnessModels],
    choice: &ModelChoice,
    query: &str,
) -> Option<&'a amplefile_engine::Reasoning> {
    let provider = catalog.iter().find(|p| p.status.harness == choice.id)?;
    let model = model_info(catalog, choice)?;
    matches(provider, model, query).then_some(())?;
    model.reasoning.as_ref()
}

pub fn options<V: 'static>(
    catalog: &[HarnessModels],
    selected: Option<&ModelChoice>,
    query: &str,
    choose: impl Fn(&mut V, ModelChoice, &mut Context<V>) + Copy + 'static,
    cx: &Context<V>,
) -> Div {
    use crate::semantics::Description;
    let ui = crate::appearance::overlay_ui();
    let mut list = ModelCatalog::list("model-options");
    let mut any = false;
    for (h, provider) in catalog.iter().enumerate() {
        let mut items = provider
            .models
            .iter()
            .enumerate()
            .filter(|(_, m)| matches(provider, m, query))
            .peekable();
        if items.peek().is_none() {
            continue;
        }
        any = true;
        list = list.child(ModelCatalog::heading(ui, provider.status.harness.label()));
        for (i, model) in items {
            let choice = ModelChoice {
                id: provider.status.harness,
                model: model.id.clone(),
                thinking: None,
            };
            let current = selected.is_some_and(|c| {
                c.id == choice.id && (c.model == model.id || model.aliases.contains(&c.model))
            });
            let id = (SharedString::from(format!("model-{h}")), i);
            list = list.child(
                Description::new(
                    id.clone(),
                    accesskit::Role::ListBoxOption,
                    model.name.clone(),
                )
                .properties(|node| node.set_selected(current))
                .press(
                    ModelCatalog::option(ui, id, model.name.clone(), current),
                    cx.listener(move |v, _, _, cx| choose(v, choice.clone(), cx)),
                ),
            );
        }
    }
    if !any {
        list = list.child(div().p_2().child(if query.is_empty() {
            "No connected models"
        } else {
            "No matching models"
        }));
    }
    let mut panel = div().flex().flex_col().min_h_0().child(
        crate::semantics::Description::new("model-choices", accesskit::Role::ListBox, "Models")
            .wrap(list),
    );
    if let Some(choice) = selected
        && let Some(levels) = visible_reasoning(catalog, choice, query)
    {
        let current = choice.thinking.as_ref().or(levels.initial.as_ref());
        let mut buttons = div().flex().flex_wrap().gap_1();
        for (i, level) in levels.levels.iter().enumerate() {
            let mut next = choice.clone();
            let checked = current == Some(level);
            next.thinking = Some(level.clone());
            buttons = buttons.child(
                Button::new(("effort", i))
                    .accessible_as(accesskit::Role::RadioButton, level_name(level))
                    .accessible_properties(move |node| node.set_toggled(checked.into()))
                    .compact()
                    .small()
                    .child(
                        div()
                            .text_size(ui.metrics.font(Text::Body))
                            .child(level_name(level)),
                    )
                    .when(current == Some(level), |b| {
                        b.bg(rgb(Color::SelectedSurface))
                    })
                    .on_click(cx.listener(move |v, _, _, cx| choose(v, next.clone(), cx))),
            );
        }
        panel = panel.child(
            div()
                .flex_shrink_0()
                .border_t_1()
                .border_color(rgb(Color::Border))
                .mt_1()
                .pt_1()
                .child(ModelCatalog::heading(ui, "Reasoning"))
                .child(buttons),
        );
    }
    panel
}

pub struct ModelPicker {
    pub open: bool,
    pub context_open: bool,
    pub(crate) panel_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    pub loading: bool,
    pub catalog: Vec<HarnessModels>,
    pub selected: Option<ModelChoice>,
    pub overridden: bool,
    folder_choice: Option<ModelChoice>,
    pub(super) focus: gpui::FocusHandle,
    pub(super) trigger: gpui::FocusHandle,
    pub(super) context_trigger: gpui::FocusHandle,
    context_focus: gpui::FocusHandle,
    controls: std::cell::RefCell<Vec<gpui::FocusHandle>>,
    focus_when_ready: bool,
    scroll: gpui::ScrollHandle,
    saved_key: Option<(String, String)>,
    revision: u64,
    pub filter: Entity<InputState>,
    pub error: Option<String>,
}
impl ModelPicker {
    pub fn new(window: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search models"));
        cx.default_global::<ModelSettingsChanged>();
        cx.observe_global::<ModelSettingsChanged>(|this, cx| this.read_saved_model(true, cx))
            .detach();
        cx.subscribe(&filter, |v, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                v.chat.models.scroll.set_offset(gpui::Point::default());
                cx.notify()
            }
        })
        .detach();
        Self {
            open: false,
            context_open: false,
            panel_bounds: Default::default(),
            loading: false,
            catalog: vec![],
            selected: None,
            overridden: false,
            folder_choice: None,
            focus: cx.focus_handle(),
            trigger: cx.focus_handle().tab_stop(true),
            context_trigger: cx.focus_handle().tab_stop(true),
            context_focus: cx.focus_handle(),
            controls: Default::default(),
            focus_when_ready: false,
            scroll: gpui::ScrollHandle::new(),
            saved_key: None,
            revision: 0,
            filter,
            error: None,
        }
    }
    pub fn reset(&mut self) {
        self.revision += 1;
        self.open = false;
        self.focus_when_ready = false;
        self.context_open = false;
        self.loading = false;
        self.selected = None;
        self.folder_choice = None;
        self.controls.get_mut().clear();
        self.saved_key = None;
        self.error = None;
        self.overridden = false;
    }
    pub fn label(&self) -> String {
        if self.needs_setup() {
            return "Set Up AI".into();
        }
        let Some(c) = &self.selected else {
            return if self.loading {
                "Loading Models…"
            } else {
                "Choose Model"
            }
            .into();
        };
        let mut name = display_name(&self.catalog, c);
        let initial = model_info(&self.catalog, c)
            .and_then(|m| m.reasoning.as_ref())
            .and_then(|r| r.initial.as_ref());
        if let Some(level) = c.thinking.as_ref().or(initial) {
            name.push(' ');
            name.push_str(&level_name(level));
        }
        name
    }
    fn dismiss(&mut self, w: &mut Window, cx: &App) {
        if self.focus.contains_focused(w, cx) {
            self.trigger.focus(w);
        }
        self.open = false;
    }

    // Preserve the actual keyboard and accessibility focus of each row
    // across layout and model-catalog refreshes.
    fn control(&self, index: usize, cx: &App) -> gpui::FocusHandle {
        let mut controls = self.controls.borrow_mut();
        if index >= controls.len() {
            controls.resize_with(index + 1, || cx.focus_handle());
        }
        controls[index].clone()
    }

    pub fn filterable(&self) -> bool {
        self.catalog
            .iter()
            .filter(|p| p.ready())
            .map(|p| p.models.len())
            .sum::<usize>()
            > 8
    }
    pub fn needs_setup(&self) -> bool {
        !self.open
            && !self.loading
            && !self.catalog.is_empty()
            && !self.catalog.iter().any(HarnessModels::ready)
    }
}
#[derive(Default)]
struct ModelSettingsChanged;
impl gpui::Global for ModelSettingsChanged {}
pub fn changed(cx: &mut App) {
    crate::folder_suggestions::model_settings_changed(cx);
    cx.set_global(ModelSettingsChanged);
}
impl FileManager {
    pub fn read_saved_model(&mut self, force: bool, cx: &mut Context<Self>) {
        if force {
            // The Engine may now have a saved choice even when the resolved model is the same.
            self.inspector.folder_panel.suggestion_read = None;
            self.refresh_folder_suggestions(cx);
        }
        self.load_models(force, false, cx);
    }
    fn load_models(&mut self, force: bool, refresh: bool, cx: &mut Context<Self>) {
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        let chat = (self.chat.tab == crate::chat::PanelTab::Chat).then(|| self.chat.id.clone());
        let key = (scope, chat.clone().unwrap_or_default());
        if !force && self.chat.models.saved_key.as_ref() == Some(&key) {
            return;
        }
        let picker = &mut self.chat.models;
        picker.saved_key = Some(key.clone());
        picker.revision += 1;
        let revision = picker.revision;
        let window = self.window;
        picker.loading = true;
        let state = self.state.clone();
        let read = cx.background_executor().spawn(async move {
            let client = HostClient::launch(&state)?;
            let catalog = client.model_catalog(refresh)?;
            let prefs = client.model_preferences()?;
            let folder_choice = prefs.resolve(Some(&key.0), None, &catalog).ok();
            let choice = client.resolve_model(Some(&key.0), chat.as_deref());
            Ok::<_, std::io::Error>((
                catalog,
                choice,
                folder_choice,
                prefs.overrides(&key.0, None),
            ))
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = window.update(cx, |_, w, cx| {
                this.update(cx, |this, cx| {
                    let p = &mut this.chat.models;
                    if p.revision != revision {
                        return;
                    }
                    p.loading = false;
                    p.error = None;
                    match result {
                        Ok((catalog, choice, folder_choice, overridden)) => {
                            p.folder_choice = folder_choice;
                            let filtered = p.filterable();
                            p.catalog = catalog;
                            if p.open && filtered != p.filterable() {
                                p.focus_when_ready = true;
                            }
                            p.selected = choice.map_err(|e| p.error = Some(e.to_string())).ok();
                            p.overridden = overridden;
                        }
                        Err(e) => p.error = Some(e.to_string()),
                    }
                    this.schedule_model_menu_focus(w, cx);
                    cx.notify()
                })
            });
        })
        .detach();
    }
    pub fn show_models(&mut self, refresh: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.chat.running().is_some() || self.chat.busy {
            return;
        }
        if !refresh && self.chat.models.needs_setup() {
            if self.agent {
                settings::connect_from_agent(w, cx);
            } else {
                settings::connect_your_ai(self, w, cx);
            }
            return;
        }
        if self.chat.models.open && !refresh {
            self.chat.models.dismiss(w, cx);
        } else {
            self.chat.models.open = true;
            self.chat.models.context_open = false;
            self.chat.models.filter.update(cx, |s, cx| {
                s.set_value("", w, cx);
            });
            self.chat.models.scroll.set_offset(gpui::Point::default());
            self.chat.models.focus_when_ready = true;
            self.load_models(true, refresh, cx);
            self.schedule_model_menu_focus(w, cx);
        }
        cx.notify()
    }

    fn schedule_model_menu_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let picker = &mut self.chat.models;
        if !picker.open || !picker.focus_when_ready || (picker.loading && picker.catalog.is_empty())
        {
            return;
        }
        picker.focus_when_ready = false;
        let revision = picker.revision;
        let owner = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            if let Some(view) = owner.upgrade() {
                view.update(cx, |v, cx| {
                    let picker = &v.chat.models;
                    if !picker.open || picker.revision != revision {
                        return;
                    }
                    if picker.filterable() {
                        picker.filter.update(cx, |f, cx| f.focus(w, cx));
                    } else {
                        picker.focus.focus(w);
                    }
                });
            }
        });
    }
    pub fn choose_model(&mut self, choice: Option<ModelChoice>, cx: &mut Context<Self>) {
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        if self.chat.models.loading || self.chat.running().is_some() || self.chat.busy {
            return;
        }
        let chat = (self.chat.tab == crate::chat::PanelTab::Chat).then(|| self.chat.id.clone());
        let state = self.state.clone();
        self.chat.models.revision += 1;
        let revision = self.chat.models.revision;
        let window = self.window;
        self.chat.models.loading = true;
        let work = cx.background_executor().spawn(async move {
            let host = HostClient::launch(&state)?;
            if let Some(expected) = &choice
                && let Some(level) = &expected.thinking
            {
                host.set_model_reasoning(scope, chat, expected.clone(), level.clone())
            } else {
                host.choose_model(Some(&scope), None, choice)
            }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let succeeded = result.is_ok();
            let _ = window.update(cx, |_, w, cx| {
                this.update(cx, |this, cx| {
                    let picker = &mut this.chat.models;
                    if picker.revision != revision {
                        return;
                    }
                    picker.loading = false;
                    match result {
                        Ok(()) => picker.dismiss(w, cx),
                        Err(e) => picker.error = Some(e.to_string()),
                    }
                    cx.notify()
                })
            });
            if succeeded {
                let _ = cx.update(changed);
            }
        })
        .detach();
        cx.notify()
    }
}
