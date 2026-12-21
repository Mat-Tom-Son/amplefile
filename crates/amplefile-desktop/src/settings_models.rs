use super::*;
use crate::appearance::theme::Color;
use crate::motion::MotionPopover;
use crate::{folder_panel::FolderStyle, models, semantics};
use accesskit::Role;
use amplefile_core::Registry;

pub(super) struct ModelRow {
    pub label: String,
    scope: Option<String>,
    pub choice: Option<ModelChoice>,
    pub overridden: bool,
    style: Option<FolderStyle>,
}

pub(super) fn read_rows(
    client: &HostClient,
    state: &Path,
    catalog: &[HarnessModels],
) -> std::io::Result<Vec<ModelRow>> {
    let prefs = client.model_preferences()?;
    let row = |label, scope: Option<String>, style| ModelRow {
        label,
        choice: prefs.resolve(scope.as_deref(), None, catalog).ok(),
        overridden: scope.as_ref().is_some_and(|s| prefs.overrides(s, None)),
        scope,
        style,
    };
    let mut rows = vec![
        row("Worker Model".into(), None, None),
        row(
            "AmpleFile Agent".into(),
            Some("amplefile-agent".into()),
            None,
        ),
    ];
    let styles = amplefile_core::read_appearances(state).unwrap_or_default();
    for folder in Registry::load(state)?.folders() {
        let style =
            FolderStyle::from_record(&folder.id, styles.get(&folder.id).unwrap_or(&Value::Null));
        rows.push(row(
            folder.name.clone(),
            Some(folder.id.clone()),
            Some(style),
        ));
    }
    Ok(rows)
}

pub(super) fn model_trigger(
    columns: ModelColumns,
    id: impl Into<gpui::ElementId>,
    name: String,
    provider: Option<gpui::SharedString>,
    enabled: bool,
    open: bool,
) -> Button {
    let ui = crate::appearance::ui();
    let width = columns.picker_width();
    Select::style(ui, Button::new(id))
        .w(width)
        .child(
            Select::label_with_secondary_text(ui, name.clone(), provider)
                .w(Select::content_width(width))
                .max_w(Select::content_width(width)),
        )
        .when(!open, |trigger| trigger.tooltip(name))
        .disabled(!enabled)
}

impl Settings {
    pub(super) fn open_model_row(
        &mut self,
        index: usize,
        open: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            if (index < self.model_rows.len() && !self.catalog.iter().any(HarnessModels::ready))
                || (index == self.model_rows.len() && self.image_choices().len() <= 1)
            {
                return;
            }
            self.model_row = Some(index);
            self.filter.update(cx, |s, cx| {
                s.set_value("", w, cx);
                s.focus(w, cx);
            });
        } else if self.model_row == Some(index) {
            self.model_row = None;
            // The popover may consume Escape before the Settings handler.
            // Keep keyboard focus inside the dialog when Search disappears.
            if self.filter.read(cx).focus_handle(cx).is_focused(w) {
                self.focus_page_tab(self.page, w);
            }
        }
        cx.notify();
    }
    pub(super) fn save_model_row(
        &mut self,
        i: usize,
        choice: Option<ModelChoice>,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.model_rows.get(i) else {
            return;
        };
        let scope = row.scope.clone();
        self.model_row = None;
        self.change(move |h| h.choose_model(scope.as_deref(), None, choice), cx);
    }
    pub(super) fn model(&self, width: gpui::Pixels, cx: &Context<Self>) -> Div {
        let columns = ModelColumns::for_width(width, crate::appearance::ui().metrics);
        let ready = self.catalog.iter().any(HarnessModels::ready);
        let mut content = col().gap(SPACE_18);
        if self.model_rows.is_empty() && self.busy {
            return content
                .child(
                    Description::new("loading-chat-models", Role::Status, "Loading Chat Models…")
                        .wrap(note("Loading Chat Models…")),
                )
                .child(
                    Description::new(
                        "loading-image-models",
                        Role::Status,
                        "Loading Image Models…",
                    )
                    .wrap(note("Loading Image Models…")),
                );
        }
        let mut group = settings_card();
        for (i, model) in self.model_rows.iter().enumerate() {
            if i == 2 {
                content = content.child(default_models(group));
                group = settings_card();
            }
            let open = self.model_row == Some(i);
            let label = model
                .choice
                .as_ref()
                .map(|c| models::display_name(&self.catalog, c))
                .unwrap_or_else(|| "No Models Available".into());
            let target =
                ready && self.model_destination.is_some() && self.model_destination == model.scope;
            let value = label.clone();
            let provider = model.choice.as_ref().map(|choice| choice.id.label().into());
            let trigger = model_trigger(
                columns,
                ("settings-model-row", i),
                label,
                provider,
                ready,
                open,
            )
            .accessible_as(Role::ComboBox, model.label.clone())
            .accessible_properties(move |node| {
                node.set_has_popup(accesskit::HasPopup::Listbox);
                node.set_expanded(open);
                node.set_value(value);
            })
            .when(target, |trigger| {
                trigger.accessible_focus(self.model_destination_focus.clone())
            })
            .on_click(cx.listener(move |s, event: &gpui::ClickEvent, w, cx| {
                if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                    s.open_model_row(i, !open, w, cx);
                }
            }));
            let mut picker = MotionPopover::new(
                ("settings-picker", i),
                open,
                trigger,
                cx.listener(move |s, open, w, cx| s.open_model_row(i, *open, w, cx)),
            )
            .track_focus(&self.filter.read(cx).focus_handle(cx));
            if open {
                picker = picker.child(
                    Description::new(
                        ("settings-model-options", i),
                        Role::Group,
                        format!("Models for {}", model.label),
                    )
                    .with_parent(page_panel_id())
                    .wrap(
                        col()
                            .min_h_0()
                            .w(columns.picker_width().max(SETTINGS_MODEL_PICKER_MIN_WIDTH))
                            .gap(SPACE_4)
                            .child(semantics::input(
                                "settings-model-search",
                                "Search Models",
                                &self.filter,
                                cx,
                                Field::input(
                                    crate::appearance::ui(),
                                    FieldKind::Settings,
                                    Input::new(&self.filter),
                                )
                                .flex_shrink_0(),
                            ))
                            .child(models::options(
                                &self.catalog,
                                model.choice.as_ref(),
                                &self.filter.read(cx).value().to_lowercase(),
                                move |s: &mut Self, choice, cx| {
                                    s.save_model_row(i, Some(choice), cx)
                                },
                                cx,
                            )),
                    ),
                );
            }
            let description = if model.scope.is_none() {
                "Every Worker uses this unless its folder has its own."
            } else if model.overridden {
                "Uses its own model."
            } else {
                "Follows the Worker Model."
            };
            let name = col()
                .min_w_0()
                .gap(SPACE_1)
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(model.label.clone()),
                )
                .child(note(description));
            let label = columns.label().child(
                row()
                    .items_start()
                    .when_some(model.style.as_ref(), |r, style| {
                        r.child(crate::connected_folder_icons::glyph(
                            style.icon.unwrap_or("folder"),
                            true,
                            17.,
                            gpui::rgb(style.color),
                        ))
                    })
                    .child(name),
            );
            let controls = columns
                .controls()
                .id(("model-destination", i))
                .when(target, |row| {
                    let focus = &self.model_destination_focus;
                    Select::focus_target(crate::appearance::ui(), row.relative().track_focus(focus))
                        .on_key_down(cx.listener(move |s, event: &gpui::KeyDownEvent, w, cx| {
                            if s.model_destination_focus.is_focused(w)
                                && matches!(event.keystroke.key.as_ref(), "enter" | "space")
                            {
                                s.open_model_row(i, true, w, cx);
                                cx.stop_propagation();
                            }
                        }))
                        .when(!self.model_destination_focused, |row| {
                            let view = cx.weak_entity();
                            let destination = self.model_destination.clone();
                            row.child(
                                gpui::canvas(
                                    move |bounds, w, _| {
                                        w.on_next_frame(move |w, cx| {
                                            let _ = view.update(cx, |s, cx| {
                                                if s.page != Page::Models
                                                    || s.model_destination != destination
                                                    || s.model_destination_focused
                                                {
                                                    return;
                                                }
                                                let scroll = &s.navigation.body;
                                                let mut offset = scroll.offset();
                                                let viewport = scroll.bounds();
                                                if bounds.top() < viewport.top()
                                                    || bounds.bottom() > viewport.bottom()
                                                {
                                                    offset.y +=
                                                        viewport.center().y - bounds.center().y;
                                                    scroll.set_offset(offset);
                                                }
                                                s.model_destination_focus.focus(w);
                                                s.model_destination_focused = true;
                                                cx.notify();
                                            });
                                        });
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                        })
                })
                .child(picker)
                .when(model.overridden, |r| {
                    r.child(
                        Button::new(("reset-model", i))
                            .design(ButtonSize::Compact)
                            .small()
                            .compact()
                            .ghost()
                            .label("Use Default")
                            .accessible_as(
                                Role::Button,
                                format!("Use the Worker Model for {}", model.label),
                            )
                            .text_color(crate::appearance::rgb(Color::AccentText))
                            .on_click(
                                cx.listener(move |s, _, _, cx| s.save_model_row(i, None, cx)),
                            ),
                    )
                });
            group = group.child(
                columns
                    .row(crate::appearance::ui(), i != 0 && i != 2)
                    .child(label)
                    .child(controls),
            );
        }
        if self.model_rows.len() > 2 {
            content = content.child(
                col()
                    .gap(SPACE_6)
                    .child(settings_heading("Connected Folders"))
                    .child(group),
            );
        } else {
            content = content.child(default_models(group));
        }
        content = content.child(self.image_models(columns, cx));
        let images = self.image_choices().len() > 1;
        if !ready || !images || self.data["selectedAvailable"] == false {
            content = content.child(
                row()
                    .flex_wrap()
                    .gap(SPACE_8)
                    .when(!ready, |d| {
                        let device = if cfg!(target_os = "macos") {
                            "Mac"
                        } else {
                            "computer"
                        };
                        d.child(note(format!("No AI agent app is ready on this {device}.")))
                    })
                    .when(!images, |d| {
                        d.child(note(
                            "Pictures need Codex signed in, or an OpenAI or Google API key.",
                        ))
                    })
                    .child(
                        Button::new("open-model-providers")
                            .design(ButtonSize::Compact)
                            .small()
                            .compact()
                            .ghost()
                            .text_color(crate::appearance::rgb(Color::AccentText))
                            .label("Open AI Providers")
                            .accessible()
                            .on_click(
                                cx.listener(|s, _, w, cx| s.select_page(Page::Providers, w, cx)),
                            ),
                    ),
            );
        }
        if self.error.is_some() && !self.read_failed {
            content = content.child(
                Button::new("refresh-models")
                    .design(ButtonSize::Compact)
                    .small()
                    .compact()
                    .label("Try Again")
                    .accessible()
                    .on_click(cx.listener(|s, _, _, cx| s.load(Page::Models, true, cx))),
            );
        }
        content
    }
}

fn default_models(rows: Div) -> impl IntoElement {
    Description::new(
        "default-models",
        Role::Group,
        "Worker and AmpleFile Agent Models",
    )
    .wrap(rows)
}
