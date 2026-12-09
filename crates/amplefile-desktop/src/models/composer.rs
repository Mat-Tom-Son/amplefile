use super::*;
use crate::appearance::theme::Color;
use crate::controls::ControlFeedback;
use crate::semantics::{self, Description};
use accesskit::Role;
use amplefile_engine::HarnessReadiness;
use gpui::KeyDownEvent;
use gpui_component::input::Input;
use std::collections::BTreeMap;

#[derive(Clone)]
enum Pick {
    Model(Option<ModelChoice>),
    Providers,
    Settings,
}
struct Item {
    title: String,
    status: Option<&'static str>,
    action: Pick,
    selected: bool,
}
impl Item {
    fn model(provider: &HarnessModels, model: &ModelInfo, selected: bool) -> Self {
        Self {
            title: model.name.clone(),
            action: Pick::Model(Some(ModelChoice {
                id: provider.status.harness,
                model: model.id.clone(),
                thinking: None,
            })),
            status: None,
            selected,
        }
    }
}
impl ModelPicker {
    fn groups(&self, query: &str, show_setup: bool) -> Vec<(String, bool, Vec<Item>)> {
        let mut groups = BTreeMap::<String, Vec<Item>>::new();
        let mut current = None;
        let mut all_groups = std::collections::BTreeSet::new();
        for provider in self.catalog.iter().filter(|p| p.ready()) {
            for model in &provider.models {
                let label = provider.status.harness.label();
                let group = model
                    .group
                    .as_deref()
                    .map_or_else(|| label.to_owned(), |g| format!("{label} · {g}"));
                all_groups.insert(group.clone());
                if !matches(provider, model, query) {
                    continue;
                }
                let selected = self.folder_choice.as_ref().is_some_and(|c| {
                    c.id == provider.status.harness
                        && (c.model == model.id || model.aliases.contains(&c.model))
                });
                let item = Item::model(provider, model, selected);
                if selected {
                    current = Some(item);
                } else {
                    groups.entry(group).or_default().push(item);
                }
            }
        }
        let mut rows = Vec::new();
        if let Some(current) = current {
            let label = if self.overridden {
                "Current"
            } else {
                "Default"
            };
            rows.push((
                label.into(),
                !self.overridden || !groups.is_empty(),
                vec![current],
            ));
        }
        if self.overridden && query.is_empty() {
            rows.push((
                String::new(),
                false,
                vec![Item {
                    title: "Use Default".into(),
                    status: None,
                    action: Pick::Model(None),
                    selected: false,
                }],
            ));
        }
        rows.extend(
            groups
                .into_iter()
                .map(|(name, items)| (name, all_groups.len() > 1, items)),
        );
        if show_setup && query.is_empty() {
            let waiting = self
                .catalog
                .iter()
                .filter(|p| !p.ready())
                .map(|p| Item {
                    title: p.status.harness.label().into(),
                    selected: false,
                    action: Pick::Providers,
                    status: Some(match p.status.readiness {
                        HarnessReadiness::NotInstalled => "Not Installed",
                        HarnessReadiness::SignInNeeded => "Sign In Needed",
                        _ => "Not Ready",
                    }),
                })
                .collect();
            rows.push((String::new(), false, waiting));
        }
        rows
    }
}
fn heading(label: impl Into<SharedString>) -> Div {
    div()
        .pt(px(4.))
        .pb(px(2.))
        .px(px(7.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(crate::appearance::rgb(Color::TextMuted))
        .child(label.into())
}
impl FileManager {
    pub(crate) fn open_composer_settings(
        &mut self,
        providers: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        self.chat.models.open = false;
        if providers && self.agent {
            settings::connect_from_agent(w, cx);
        } else {
            let (page, scope) = if providers {
                (settings::Page::Providers, None)
            } else {
                let scope = if self.agent {
                    Some(crate::agent::SCOPE.into())
                } else {
                    self.folder.as_ref().map(|folder| folder.id.clone())
                };
                (settings::Page::Models, scope)
            };
            settings::open_from(
                Some(w.window_handle()),
                self.state.clone(),
                self.folder.clone(),
                page,
                scope,
                cx,
            );
        }
        cx.notify();
    }

    fn pick_composer_option(&mut self, action: Pick, w: &Window, cx: &mut Context<Self>) {
        match action {
            Pick::Model(choice) => self.choose_model(choice, cx),
            action => self.open_composer_settings(matches!(action, Pick::Providers), w, cx),
        }
    }

    pub(crate) fn model_picker(&self, cx: &Context<Self>) -> Div {
        let picker = &self.chat.models;
        let query = if picker.filterable() {
            picker.filter.read(cx).value().trim().to_lowercase()
        } else {
            String::new()
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(px(4.))
            .track_focus(&picker.focus)
            .child(
                Description::new(
                    "composer-model-heading",
                    Role::Heading,
                    "Model for Next Message",
                )
                .wrap(heading("Model for Next Message")),
            );
        if picker.filterable() {
            panel = panel.child(semantics::input(
                "composer-model-search",
                "Search Chat Models",
                &picker.filter,
                cx,
                Input::new(&picker.filter).small(),
            ));
        }
        let mut actions = Vec::new();
        let mut scroll_rows = Vec::new();
        let mut line = 0;
        let mut list = div()
            .id("composer-model-options")
            .min_h_0()
            .max_h(px(260.))
            .overflow_y_scroll()
            .track_scroll(&picker.scroll);
        for (group_index, (label, show_heading, items)) in
            picker.groups(&query, !self.agent).into_iter().enumerate()
        {
            if items.is_empty() {
                continue;
            }
            let group = (!label.is_empty()).then(|| {
                crate::accessibility::id(("composer-model-group", cx.entity_id(), group_index))
            });
            if let Some(group) = group {
                let label_element = if show_heading {
                    heading(label.clone())
                } else {
                    div().h_0()
                };
                list = list.child(
                    Description::new(("composer-model-group", group_index), Role::Group, label)
                        .identified_by(group)
                        .wrap(label_element),
                );
                line += 1;
            }
            for item in items {
                let index = actions.len();
                let action = item.action;
                actions.push(action.clone());
                scroll_rows.push(line);
                line += 1;
                let desc = Description::new(
                    ("composer-model-option", index),
                    Role::ListBoxOption,
                    item.title.clone(),
                )
                .properties(|node| {
                    node.set_selected(item.selected);
                    if let Some(status) = item.status {
                        node.set_description(status);
                    }
                });
                let desc = if let Some(group) = group {
                    desc.with_parent(group)
                } else {
                    desc
                };
                list = list.child(
                    desc.press(
                        div()
                            .id(("composer-model", index))
                            .w_full()
                            .min_w_0()
                            .h(px(27.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(7.))
                            .rounded(px(5.))
                            .map(|d| {
                                if picker.cursor == Some(index) {
                                    d.filled_feedback(crate::appearance::rgb(Color::ButtonHover))
                                } else if item.selected {
                                    d.filled_feedback(crate::appearance::rgb(
                                        Color::SelectedSurface,
                                    ))
                                } else {
                                    d.control_feedback()
                                }
                            })
                            .child(div().flex_1().min_w_0().truncate().child(item.title))
                            .when_some(item.status, |d, status| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(crate::appearance::rgb(Color::TextMuted))
                                        .child(status),
                                )
                            }),
                        cx.listener(move |this, _, w, cx| {
                            this.pick_composer_option(action.clone(), w, cx)
                        }),
                    ),
                );
            }
        }
        if actions.is_empty() {
            list = list.child(heading(if picker.loading {
                "Loading Models…"
            } else if query.is_empty() {
                "No AI Agent App Ready"
            } else {
                "No Matching Models"
            }));
        }
        panel = panel.child(
            Description::new("composer-model-list", Role::ListBox, "Chat Models")
                .identified_by(crate::accessibility::id("composer-model-list"))
                .wrap(list),
        );
        if let Some(choice) = &picker.selected
            && let Some(reasoning) =
                model_info(&picker.catalog, choice).and_then(|m| m.reasoning.as_ref())
        {
            let current = choice.thinking.as_ref().or(reasoning.initial.as_ref());
            let mut levels = div().flex().flex_wrap().gap(px(3.)).px(px(4.));
            for level in &reasoning.levels {
                let index = actions.len();
                let mut next = choice.clone();
                next.thinking = Some(level.clone());
                let action = Pick::Model(Some(next));
                let checked = current == Some(level);
                actions.push(action.clone());
                levels = levels.child(
                    Button::new(("composer-reasoning", index))
                        .accessible_as(Role::RadioButton, level_name(level))
                        .accessible_properties(move |node| node.set_toggled(checked.into()))
                        .ghost()
                        .compact()
                        .small()
                        .child(level_name(level))
                        .when(current == Some(level), |b| {
                            b.bg(crate::appearance::rgb(Color::SelectedSurface))
                        })
                        .when(picker.cursor == Some(index), |b| {
                            b.bg(crate::appearance::rgb(Color::ButtonHover))
                        })
                        .on_click(cx.listener(move |v, _, w, cx| {
                            v.pick_composer_option(action.clone(), w, cx)
                        })),
                );
            }
            let label = if self.chat.tab == crate::chat::PanelTab::Chat {
                "Reasoning for This Chat"
            } else {
                "Reasoning"
            };
            panel = panel.child(heading(label)).child(
                Description::new("composer-reasoning", Role::RadioGroup, label).wrap(levels),
            );
        }
        if let Some(error) = &picker.error {
            panel = panel.child(heading(error.clone()));
        }
        let settings = actions.len();
        actions.push(Pick::Settings);
        panel
            .child(
                Button::new("model-settings")
                    .accessible_as(Role::Button, "Model Settings")
                    .ghost()
                    .compact()
                    .small()
                    .w_full()
                    .justify_start()
                    .child("Model Settings")
                    .when(picker.cursor == Some(settings), |b| {
                        b.bg(crate::appearance::rgb(Color::ButtonHover))
                    })
                    .on_click(
                        cx.listener(|v, _, w, cx| v.pick_composer_option(Pick::Settings, w, cx)),
                    ),
            )
            .capture_key_down(cx.listener(move |v, event: &KeyDownEvent, w, cx| {
                let p = &mut v.chat.models;
                let key = event.keystroke.key.as_str();
                let search = p.filterable() && p.filter.read(cx).focus_handle(cx).is_focused(w);
                let last = actions.len() - 1;
                let ix = match key {
                    "escape" => {
                        p.open = false;
                        v.chat.input.read(cx).focus_handle(cx).focus(w);
                        None
                    }
                    "enter" | "space" if !search || key == "enter" => {
                        if let Some(ix) = p.cursor.or((search && !query.is_empty()).then_some(0))
                            && (!search || ix < scroll_rows.len())
                            && let Some(action) = actions.get(ix)
                        {
                            v.pick_composer_option(action.clone(), w, cx);
                        }
                        None
                    }
                    "down" | "up" => Some(match (key, p.cursor) {
                        ("up", None | Some(0)) => last,
                        ("up", Some(i)) => i - 1,
                        (_, None) => 0,
                        (_, Some(i)) => (i + 1) % actions.len(),
                    }),
                    "left" | "right" if !search => {
                        let Some(i) = p.cursor.filter(|&i| i >= scroll_rows.len() && i < last)
                        else {
                            return;
                        };
                        let start = scroll_rows.len();
                        Some(if key == "right" {
                            if i + 1 == last { start } else { i + 1 }
                        } else if i == start {
                            last - 1
                        } else {
                            i - 1
                        })
                    }
                    "home" | "end" if !search => Some(if key == "home" { 0 } else { last }),
                    _ => return,
                };
                if let Some(ix) = ix {
                    v.chat.models.cursor = Some(ix);
                    v.chat.models.focus.focus(w);
                    if let Some(row) = scroll_rows.get(ix) {
                        v.chat.models.scroll.scroll_to_item(*row);
                    }
                }
                cx.stop_propagation();
                w.prevent_default();
                cx.notify();
            }))
    }
}

fn context_ring(percent: Option<f32>) -> Div {
    let color = rgb(if percent.is_some_and(|p| p >= 85.) {
        Color::WarningText
    } else {
        Color::TextMuted
    });
    div()
        .size(px(13.))
        .rounded_full()
        .border_1()
        .border_color(color)
        .child(
            gpui::canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let Some(p) = percent.filter(|p| *p > 0.) else {
                        return;
                    };
                    let radius = f32::from(bounds.size.width) / 2.;
                    let center = bounds.center();
                    let steps = ((p / 100.) * 24.).ceil() as usize;
                    let mut path = gpui::PathBuilder::fill();
                    path.move_to(center);
                    for i in 0..=steps {
                        let angle = std::f32::consts::TAU * (p / 100.) * (i as f32 / steps as f32)
                            - std::f32::consts::FRAC_PI_2;
                        path.line_to(
                            center
                                + gpui::point(px(angle.cos() * radius), px(angle.sin() * radius)),
                        );
                    }
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
}

impl FileManager {
    fn current_model_turn(&self) -> Option<&amplefile_engine::TurnRecord> {
        let selected = self.chat.models.selected.as_ref()?;
        self.chat
            .turns
            .iter()
            .filter(|r| {
                r.request.harness == selected.id
                    && r.request.model.as_deref() == Some(&selected.model)
            })
            .max_by_key(|r| r.started_at_ms)
    }
    pub(crate) fn can_compact_chat(&self) -> bool {
        !self.chat.busy
            && self.chat.running().is_none()
            && self.current_model_turn().is_some_and(|r| {
                r.session_id.is_some()
                    && r.offers_compaction()
                    && self
                        .chat
                        .turns
                        .iter()
                        .max_by_key(|t| t.started_at_ms)
                        .is_some_and(|t| t.request.id == r.request.id)
            })
    }
    fn compaction_hint(&self) -> &'static str {
        if self.chat.busy || self.chat.running().is_some() {
            "Compact between turns"
        } else if let Some(turn) = self
            .current_model_turn()
            .filter(|turn| turn.session_id.is_some())
        {
            if turn.offers_compaction() {
                "Summarize earlier messages to free up context"
            } else {
                "This harness does not offer compaction"
            }
        } else {
            "This Chat has no working context to compact yet."
        }
    }

    pub(crate) fn compact_current_chat(
        &mut self,
        instructions: Option<String>,
        draft: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_compact_chat() {
            if draft.is_some() {
                self.chat.error = Some(self.compaction_hint().into());
                cx.notify();
            }
            return;
        }
        self.chat.models.context_open = false;
        self.chat.busy = true;
        self.chat.error = None;
        let generation = self.chat.generation;
        let state = self.state.clone();
        let chat = self.chat.id.clone();
        let scope = self.folder.as_ref().map(|f| f.id.clone());
        let task = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.compact_chat(scope, chat, instructions)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |v, w, cx| {
                if v.chat.generation != generation {
                    return;
                }
                v.chat.busy = false;
                match result {
                    Ok(turn) => {
                        if draft
                            .as_deref()
                            .is_some_and(|draft| draft == v.chat.input.read(cx).value().trim())
                        {
                            v.chat
                                .input
                                .update(cx, |input, cx| input.set_value("", w, cx));
                        }
                        let id = turn.request.id;
                        v.chat.turns.retain(|t| t.request.id != id);
                        v.chat.turns.push(turn);
                        v.watch(id, cx);
                    }
                    Err(e) => v.chat.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn context_details(&self) -> (String, Option<f32>) {
        if let Some(r) = self.current_model_turn()
            && let Some(usage) = r.context_usage
        {
            let capacity = usage.capacity.or_else(|| {
                model_info(
                    &self.chat.models.catalog,
                    self.chat.models.selected.as_ref()?,
                )?
                .context_window
            });
            if let Some(capacity) = capacity.filter(|c| *c > 0) {
                let percent = (100. * usage.used as f64 / capacity as f64).clamp(0., 100.) as f32;
                return (
                    format!(
                        "{percent:.0}% used · {} of {} tokens",
                        format_tokens(usage.used),
                        format_tokens(capacity)
                    ),
                    Some(percent),
                );
            }
        }
        ("Updates after the next reply".into(), None)
    }
    pub(crate) fn context_control(&self, cx: &Context<Self>) -> impl IntoElement {
        use gpui_component::Disableable;
        let (label, percent) = self.context_details();
        let compacting = self
            .chat
            .turns
            .iter()
            .any(|r| r.compaction && !r.status.is_terminal());
        let processed = self
            .chat
            .turns
            .iter()
            .filter_map(|turn| {
                let usage = turn.usage.as_ref()?;
                usage.input_tokens.checked_add(usage.output_tokens)
            })
            .reduce(u64::saturating_add)
            .map(|n| format!("{} tokens processed in this Chat", format_tokens(n)));
        let usage = if compacting {
            "Compacting conversation context".into()
        } else if percent.is_none() {
            "Usage updates after the next reply".into()
        } else {
            label.clone()
        };
        let tooltip = processed.as_ref().map_or_else(
            || usage.clone(),
            |processed| format!("{usage} · {processed}"),
        );
        let expanded = self.chat.models.context_open;
        let button = Button::new("conversation-context")
            .without_press_scale()
            .feedback_timing(110, crate::motion::ease)
            .when(expanded, |button| button.bg(rgb(Color::ButtonHover)))
            .accessible_as(Role::Button, format!("Context. {usage}"))
            .accessible_properties(move |node| {
                node.set_expanded(expanded);
                if expanded {
                    node.set_controls(vec![crate::accessibility::id("context-details")]);
                }
            })
            .on_click(cx.listener(|v, event: &gpui::ClickEvent, w, cx| {
                if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                    v.set_context_open(!v.chat.models.context_open, w, cx);
                }
            }))
            .tooltip(tooltip)
            .ghost()
            .compact()
            .small()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(crate::appearance::rgb(Color::TextMuted))
                    .child(if compacting {
                        "Compacting…"
                    } else {
                        "Context"
                    }),
            )
            .child(context_ring(percent));
        let title = if compacting {
            "Compacting…".into()
        } else {
            label
        };
        let details = div()
            .w(px(216.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(semantics::text(
                "context-detail",
                title.clone(),
                heading(title),
            ))
            .when_some(processed, |details, line| {
                details.child(semantics::text(
                    "context-processed",
                    line.clone(),
                    crate::views::caption(line),
                ))
            })
            .when_some(percent, |d, p| {
                d.child(
                    div()
                        .h(px(4.))
                        .bg(crate::appearance::rgb(Color::Border))
                        .rounded_full()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(p / 100.))
                                .rounded_full()
                                .bg(crate::appearance::rgb(Color::AccentText)),
                        ),
                )
            })
            .child(
                Button::new("compact-chat")
                    .accessible_as(Role::Button, "Compact Chat")
                    .compact()
                    .small()
                    .disabled(!self.can_compact_chat())
                    .tooltip(self.compaction_hint())
                    .when(compacting, |button| {
                        button.child(crate::controls::spinner("compact-chat-busy", 13.))
                    })
                    .child(if compacting {
                        "Compacting"
                    } else {
                        "Compact Chat"
                    })
                    .on_click(cx.listener(|v, _, w, cx| v.compact_current_chat(None, None, w, cx))),
            );
        crate::motion::MotionPopover::new(
            "conversation-context-menu",
            expanded,
            button,
            cx.listener(|v, open, w, cx| v.set_context_open(*open, w, cx)),
        )
        .composer(self.chat.models.panel_bounds.get(), true, px(9.))
        .replaced_by_menu(self.chat.models.open)
        .when(expanded, |popover| {
            popover.child(
                Description::new("context-details", Role::Dialog, "Context")
                    .identified_by(crate::accessibility::id("context-details"))
                    .wrap(details),
            )
        })
    }

    fn set_context_open(&mut self, open: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.chat.models.context_open = open;
        if open {
            self.chat.models.open = false;
        }
        w.refresh();
        cx.notify();
    }
}

fn format_tokens(value: u64) -> String {
    for (scale, suffix) in [(1_000_000, "M"), (1_000, "K")] {
        if value >= scale {
            let rounded = format!("{:.1}", value as f64 / scale as f64);
            return format!(
                "{}{}",
                rounded.strip_suffix(".0").unwrap_or(&rounded),
                suffix
            );
        }
    }
    value.to_string()
}
