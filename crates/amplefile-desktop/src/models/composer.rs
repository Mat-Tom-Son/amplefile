use super::*;
use crate::appearance::theme::Color;
use crate::semantics::{self, Description};
use accesskit::Role;
use amplefile_desktop::ui::{ComposerMenu, ComposerMeta, Field, FieldKind, tokens::*};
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
    fn groups(
        &self,
        query: &str,
        show_setup: bool,
    ) -> Vec<(String, Option<amplefile_engine::Harness>, bool, Vec<Item>)> {
        let mut groups = BTreeMap::<String, (amplefile_engine::Harness, Vec<Item>)>::new();
        let mut current = None;
        for provider in self.catalog.iter().filter(|p| p.ready()) {
            for model in &provider.models {
                let label = provider.status.harness.label();
                let group = model
                    .group
                    .as_deref()
                    .map_or_else(|| label.to_owned(), |g| format!("{label} · {g}"));
                if !matches(provider, model, query) {
                    continue;
                }
                let selected = self.folder_choice.as_ref().is_some_and(|c| {
                    c.id == provider.status.harness
                        && (c.model == model.id || model.aliases.contains(&c.model))
                });
                let item = Item::model(provider, model, selected);
                if selected {
                    current = Some((provider.status.harness, item));
                } else {
                    groups
                        .entry(group)
                        .or_insert_with(|| (provider.status.harness, Vec::new()))
                        .1
                        .push(item);
                }
            }
        }
        let mut rows = Vec::new();
        if let Some((harness, current)) = current {
            let label = if self.overridden {
                "Current"
            } else {
                "Default"
            };
            rows.push((
                label.into(),
                Some(harness),
                !self.overridden || !groups.is_empty(),
                vec![current],
            ));
        }
        if self.overridden && query.is_empty() {
            rows.push((
                String::new(),
                None,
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
                .map(|(name, (harness, items))| (name, Some(harness), true, items)),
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
            rows.push((String::new(), None, false, waiting));
        }
        rows
    }
}
fn heading(label: impl Into<SharedString>) -> Div {
    ComposerMenu::heading(crate::appearance::ui(), label)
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
                    self.nav.folder.as_ref().map(|folder| folder.id.clone())
                };
                (settings::Page::Models, scope)
            };
            settings::open_from(
                Some(w.window_handle()),
                self.state.clone(),
                self.nav.folder.clone(),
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
        let ui = crate::appearance::chat_ui();
        let query = if picker.filterable() {
            picker.filter.read(cx).value().trim().to_lowercase()
        } else {
            String::new()
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(SPACE_4)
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
                Field::render(
                    ui,
                    FieldKind::Dialog,
                    Input::new(&picker.filter).appearance(false).small().px_0(),
                    None::<Div>,
                ),
            ));
        }
        let mut first_result = None;
        let mut scroll_rows = Vec::new();
        let mut line = 0;
        let mut list = div()
            .id("composer-model-options")
            .min_h_0()
            .w_full()
            // The popover is anchored at the bottom. Keep its search field
            // still while narrowing down to a single result or an empty list.
            .when_else(
                picker.filterable(),
                |list| list.h(MODEL_OPTIONS_HEIGHT),
                |list| list.max_h(MODEL_OPTIONS_HEIGHT + SPACE_24),
            )
            .pr(SCROLLBAR_WIDTH)
            .overflow_y_scroll()
            .track_scroll(&picker.scroll);
        let mut shown_groups = 0usize;
        for (group_index, (label, harness, show_heading, items)) in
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
                    let divider = shown_groups > 0;
                    shown_groups += 1;
                    let logo = harness.map(|h| {
                        crate::views::icon(
                            crate::chat_views::harness_icon_asset(h),
                            14.,
                            Color::Text,
                        )
                        .into_any_element()
                    });
                    ComposerMenu::harness_heading(ui, label.clone(), logo, divider)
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
                let index = scroll_rows.len();
                let action = item.action;
                if index == 0 && !query.is_empty() {
                    first_result = Some(action.clone());
                }
                scroll_rows.push(line);
                line += 1;
                let desc = Description::new(
                    ("composer-model-option", index),
                    // AccessKit maps list options to static text on macOS.
                    // Keep the list and selection contract for AT-SPI.
                    if !cfg!(target_os = "macos") {
                        Role::ListBoxOption
                    } else if item.status.is_some() {
                        Role::MenuItem
                    } else {
                        Role::MenuItemRadio
                    },
                    item.title.clone(),
                )
                .focused_with(picker.control(index, cx))
                .properties(|node| {
                    if !cfg!(target_os = "macos") {
                        node.set_selected(item.selected);
                    } else if item.status.is_none() {
                        node.set_toggled(item.selected.into());
                    }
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
                        ComposerMenu::option(ui, ("composer-model", index), item.title, false)
                            .w_full()
                            .when(item.selected, |row| {
                                row.child(
                                    amplefile_desktop::ui::icons::glyph("check", SMALL_ICON)
                                        .text_color(ui.palette.link),
                                )
                            })
                            .when_some(item.status, |row, status| {
                                row.child(
                                    ui.ellipsis(status, Text::Caption)
                                        .flex_none()
                                        .text_color(ui.palette.muted),
                                )
                            }),
                        cx.listener(move |this, _, w, cx| {
                            this.pick_composer_option(action.clone(), w, cx)
                        }),
                    )
                    .inset_focus(),
                );
            }
        }
        if scroll_rows.is_empty() {
            let status = if picker.loading {
                "Loading Models…"
            } else if query.is_empty() {
                "No AI Agent App Ready"
            } else {
                "No Matching Models"
            };
            list = list
                .child(Description::new("model-empty", Role::Status, status).wrap(heading(status)));
        }
        let list = Description::new(
            "composer-model-list",
            if cfg!(target_os = "macos") {
                Role::Menu
            } else {
                Role::ListBox
            },
            "Chat Models",
        )
        .identified_by(crate::accessibility::id("composer-model-list"))
        .focused_with(picker.focus.clone())
        .wrap(list);
        panel = panel.child(
            div()
                .relative()
                .min_h_0()
                .flex()
                .flex_col()
                .child(list)
                .child(crate::controls::scrollbar(
                    "model-scroll",
                    &picker.scroll,
                    picker.focus.clone(),
                )),
        );
        let mut settings = scroll_rows.len();
        if let Some(choice) = &picker.selected
            && let Some(reasoning) =
                model_info(&picker.catalog, choice).and_then(|m| m.reasoning.as_ref())
        {
            let current = choice.thinking.as_ref().or(reasoning.initial.as_ref());
            let mut levels = div().flex().flex_wrap().gap(SPACE_3).px(SPACE_4);
            for level in &reasoning.levels {
                let index = settings;
                settings += 1;
                let mut next = choice.clone();
                next.thinking = Some(level.clone());
                let action = Pick::Model(Some(next));
                let checked = current == Some(level);
                levels = levels.child(
                    Description::new(
                        ("composer-reasoning", index),
                        Role::RadioButton,
                        level_name(level),
                    )
                    .focused_with(picker.control(index, cx))
                    .properties(move |node| node.set_toggled(checked.into()))
                    .press(
                        ComposerMenu::option(
                            ui,
                            ("composer-reasoning", index),
                            level_name(level),
                            checked,
                        ),
                        cx.listener(move |v, _, w, cx| {
                            v.pick_composer_option(action.clone(), w, cx)
                        }),
                    )
                    .inset_focus(),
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
        panel
            .child(
                Description::new("model-settings", Role::Button, "Model Settings")
                    .focused_with(picker.control(settings, cx))
                    .press(
                        ComposerMenu::option(ui, "model-settings", "Model Settings", false)
                            .border_t(BORDER)
                            .border_color(ui.palette.card_border)
                            .text_color(ui.palette.link),
                        cx.listener(|v, _, w, cx| v.pick_composer_option(Pick::Settings, w, cx)),
                    )
                    .inset_focus(),
            )
            // GPUI buttons activate on key release. Acting on key down as
            // well can apply a choice twice or reopen the returned trigger.
            .capture_key_up(cx.listener(move |v, event: &gpui::KeyUpEvent, w, cx| {
                if event.keystroke.key == "enter"
                    && !event.keystroke.modifiers.modified()
                    && v.chat.models.filter.read(cx).focus_handle(cx).is_focused(w)
                {
                    if let Some(choice) = first_result.clone() {
                        v.pick_composer_option(choice, w, cx);
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }))
            .capture_key_down(cx.listener(move |v, event: &KeyDownEvent, w, cx| {
                let p = &mut v.chat.models;
                let key = event.keystroke.key.as_str();
                let search = p.filterable() && p.filter.read(cx).focus_handle(cx).is_focused(w);
                let last = settings;
                let cursor = p
                    .controls
                    .borrow()
                    .iter()
                    .take(last + 1)
                    .position(|row| row.is_focused(w));
                let ix = match key {
                    "escape" => {
                        p.dismiss(w, cx);
                        None
                    }
                    "enter" | "space" if !search || key == "enter" => None,
                    "up" if cursor == Some(0) && p.filterable() => {
                        p.filter.update(cx, |field, cx| field.focus(w, cx));
                        None
                    }
                    "down" | "up" => Some(match (key, cursor) {
                        ("up", None | Some(0)) => last,
                        ("up", Some(i)) => i - 1,
                        (_, None) => 0,
                        (_, Some(i)) => (i + 1) % (last + 1),
                    }),
                    "left" | "right" if !search => {
                        let Some(i) = cursor.filter(|&i| i >= scroll_rows.len() && i < last) else {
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
                    let p = &v.chat.models;
                    p.control(ix, cx).focus(w);
                    if ix == 0 {
                        p.scroll.set_offset(gpui::Point::default());
                    } else if let Some(row) = scroll_rows.get(ix) {
                        p.scroll.scroll_to_item(*row);
                    }
                }
                cx.stop_propagation();
                w.prevent_default();
                cx.notify();
            }))
    }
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
        let scope = self.nav.folder.as_ref().map(|f| f.id.clone());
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
                        v.invalidate_composer_hint(cx);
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
        let ui = crate::appearance::chat_ui();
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
        let ink = if percent.is_some_and(|p| p >= 85.) {
            rgb(Color::WarningText)
        } else {
            ui.palette.muted
        };
        let control = ComposerMeta::context(
            ui,
            "conversation-context",
            if compacting {
                "Compacting…"
            } else {
                "Context"
            },
            ComposerMeta::meter(ui, percent, ink),
            expanded,
            crate::appearance::composer_context_hover(),
        )
        .when(!expanded, |button| {
            button.tooltip(move |_w, cx| crate::controls::tooltip(tooltip.clone(), cx))
        });
        let button = Description::new(
            "conversation-context",
            Role::Button,
            format!("Context. {usage}"),
        )
        .properties(move |node| {
            node.set_expanded(expanded);
            if expanded {
                node.set_controls(vec![crate::accessibility::id("context-details")]);
            }
        })
        .focused_with(self.chat.models.context_trigger.clone())
        .press(
            control,
            cx.listener(|v, event: &gpui::ClickEvent, w, cx| {
                if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                    v.set_context_open(!v.chat.models.context_open, w, cx);
                }
            }),
        );
        let title = if compacting {
            "Compacting…".into()
        } else {
            label
        };
        let details = div()
            .flex()
            .flex_col()
            .px(SPACE_8)
            .pb(SPACE_8)
            .gap(SPACE_10)
            .child(semantics::text(
                "context-detail",
                title.clone(),
                ui.metrics
                    .text(div(), Text::Body)
                    .text_color(ui.palette.muted)
                    .child(title),
            ))
            .when_some(processed, |details, line| {
                details.child(semantics::text(
                    "context-processed",
                    line.clone(),
                    ui.metrics
                        .text(div(), Text::Caption)
                        .text_color(ui.palette.muted)
                        .child(line),
                ))
            })
            .when_some(percent, |d, p| {
                d.child(ComposerMenu::usage_bar(ui, p, ui.palette.accent))
            })
            .child({
                use amplefile_desktop::ui::{Button, ButtonSize};
                let disabled = !self.can_compact_chat();
                let label = if compacting {
                    "Compacting"
                } else {
                    "Compact Chat"
                };
                let mut button = Button::new(ui, "compact-chat", label)
                    .size(ButtonSize::Compact)
                    .disabled(disabled)
                    .tooltip(self.compaction_hint());
                if compacting {
                    button = button.leading(crate::controls::spinner(
                        "compact-chat-busy",
                        f32::from(ICON),
                    ));
                }
                let description = Description::new("compact-chat", Role::Button, "Compact Chat");
                let button = button
                    .build()
                    .into_element()
                    .min_h(TITLE_ROW_HEIGHT)
                    .border(BORDER)
                    .border_color(ui.palette.card_border)
                    .opacity(1.)
                    .when(disabled, |button| button.text_color(ui.palette.muted));
                if disabled {
                    description
                        .properties(|node| node.set_disabled())
                        .wrap(button)
                        .into_any_element()
                } else {
                    description
                        .press(
                            button,
                            cx.listener(|v, _, w, cx| {
                                v.compact_current_chat(None, None, w, cx);
                            }),
                        )
                        .into_any_element()
                }
            });
        crate::motion::MotionPopover::shared(
            "conversation-context-menu",
            expanded,
            button,
            cx.listener(|v, open, w, cx| v.set_context_open(*open, w, cx)),
        )
        .track_focus(&self.chat.models.context_focus)
        .composer(self.chat.models.panel_bounds.get(), ComposerMenu::Context)
        .describe(
            Description::new("context-details", Role::Dialog, "Context")
                .identified_by(crate::accessibility::id("context-details"))
                .focused_with(self.chat.models.context_focus.clone()),
        )
        .replaced_by_menu(self.chat.models.open)
        .when(expanded, |popover| {
            popover.child(details.track_focus(&self.chat.models.context_focus))
        })
    }

    fn set_context_open(&mut self, open: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.chat.models.context_open = open;
        if open {
            self.chat.models.open = false;
            self.chat.models.context_focus.focus(w);
        } else if self.chat.models.context_focus.contains_focused(w, cx) {
            self.chat.models.context_trigger.focus(w);
        }
        w.refresh();
        cx.notify();
    }
}

fn format_tokens(value: u64) -> String {
    for (scale, whole_at, suffix) in [(1_000_000, 10_000_000, "m"), (1_000, 100_000, "k")] {
        if value >= scale {
            let precise = value < whole_at;
            let unit = if precise { scale / 10 } else { scale };
            let rounded = value / unit + u64::from(value % unit >= unit / 2);
            if precise && !rounded.is_multiple_of(10) {
                return format!("{}.{}{suffix}", rounded / 10, rounded % 10);
            }
            let whole = if precise { rounded / 10 } else { rounded };
            return format!("{whole}{suffix}");
        }
    }
    value.to_string()
}

#[cfg(test)]
mod context_tests {
    use super::format_tokens;

    #[test]
    fn context_counts_use_the_released_units_and_precision() {
        for (tokens, display) in [
            (999, "999"),
            (1_000, "1k"),
            (18_400, "18.4k"),
            (26_700, "26.7k"),
            (128_000, "128k"),
            (1_250_000, "1.3m"),
            (10_500_000, "11m"),
        ] {
            assert_eq!(format_tokens(tokens), display);
        }
    }
}
