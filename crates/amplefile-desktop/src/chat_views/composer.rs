//! Worker and AmpleFile Agent composer controls.
use super::*;

impl FileManager {
    pub(crate) fn composer(&self, footer: Div, window: &Window, cx: &Context<Self>) -> Div {
        let running = self.blocks_new_message();
        let can_send = self.chat.has_message
            && self.chat.refs.checking == 0
            && (!self.chat.busy || !self.agent && self.chat.opening)
            && self.chat.deferred_send.is_none();
        let panel_width = if self.agent {
            f32::from(window.viewport_size().width)
        } else {
            self.panel_width(window)
        };
        // GPUI's text input needs a measured width for its text and caret layout.
        let chat_panel = !self.agent && self.chat.tab == PanelTab::Chat;
        let ui = crate::appearance::chat_ui();
        let input_width = Field::composer_text_width(gpui::Pixels::from(panel_width));
        let (entry_height, entry_line) = Field::composer_entry(ui, chat_panel || self.agent);
        let field_focused = self.chat.input.read(cx).focus_handle(cx).is_focused(window)
            || self.chat.send_focus.is_focused(window);
        let accent = gpui::rgb(crate::appearance::accent_roles().focus);
        let mentions = self.worker_mentions(window, cx);
        let mention_keys = mentions.is_some();
        let enabled = !self.chat.stopping && (running || can_send);
        let label = if self.chat.stopping {
            "Stopping"
        } else if running && self.agent {
            "Stop"
        } else if running {
            "Stop Worker"
        } else if can_send {
            "Send Message"
        } else {
            "Send"
        };
        let tooltip = match label {
            "Stopping" if cfg!(target_os = "macos") => "Stopping (⌘.)",
            "Stop Worker" if cfg!(target_os = "macos") => "Stop Worker (⌘.)",
            "Stop" if cfg!(target_os = "macos") => "Stop (⌘.)",
            "Stopping" => "Stopping (Ctrl+.)",
            "Stop Worker" => "Stop Worker (Ctrl+.)",
            "Stop" => "Stop (Ctrl+.)",
            _ => "Send Message (Return)",
        };
        let command = if self.agent {
            crate::controls::agent_composer_button(tooltip, running, enabled)
        } else {
            IconButton::new(
                ui,
                "send-stop",
                tooltip,
                if running {
                    "stop"
                } else if chat_panel {
                    "send"
                } else {
                    "message-send"
                },
            )
            .size(IconButtonSize::Send)
            .selected(enabled)
            .disabled(!enabled)
            .build()
        }
        .flex_shrink_0();
        let command = if chat_panel {
            command
                .opacity(1.)
                .transition_feedback(110, enabled.then_some(crate::controls::CONTROL_PRESS_SCALE))
                .on_hover(cx.listener(|view, hovered, _, cx| {
                    let motion = view.chat.send_motion.get_mut();
                    if motion.hovered != *hovered {
                        motion.hovered = *hovered;
                        cx.notify();
                    }
                }))
                .when(enabled, |command| {
                    command
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|view, _, _, cx| {
                                view.chat.send_motion.get_mut().pressed = true;
                                cx.notify();
                            }),
                        )
                        .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::release_send))
                        .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::release_send))
                })
        } else {
            command
        };
        let desc = Description::new("composer-command", Role::Button, label);
        let desc = if enabled {
            desc.focused_with(self.chat.send_focus.clone())
        } else {
            desc
        };
        let command = if enabled {
            desc.press(
                command,
                cx.listener(move |this, _, w, cx| {
                    if running {
                        this.stop(w, cx)
                    } else {
                        this.send(w, cx)
                    }
                }),
            )
            .into_any_element()
        } else {
            desc.properties(|node| node.set_disabled())
                .wrap(command)
                .into_any_element()
        };
        let command = if chat_panel {
            let focused = self.chat.send_focus.is_focused(window);
            self.chat
                .send_motion
                .borrow_mut()
                .paint(command, enabled, focused, window)
        } else {
            command
        };
        footer
            .relative()
            .when_some(mentions, |footer, menu| {
                footer.child(
                    div()
                        .absolute()
                        .bottom(gpui::relative(1.))
                        .left(tokens::SPACE_12)
                        .right(tokens::SPACE_12)
                        .mb(tokens::SPACE_4)
                        .child(
                            gpui::deferred(menu.when(
                                !crate::appearance::reduce_motion(),
                                |menu| {
                                    menu.capture_paint(self.chat.composer_motion.mentions.clone())
                                },
                            ))
                            .with_priority(1),
                        ),
                )
            })
            .children(
                self.follow_up_prompt(cx)
                    .map(|prompt| div().min_w_0().mb(SPACE_8).child(prompt)),
            )
            .children(self.reference_chips(cx))
            .child(
                Field::layout(ui, FieldKind::Message)
                    .when(field_focused, |field| field.border_color(accent))
                    .id("composer-drop")
                    .map(|mut row| {
                        row.interactivity()
                            .set_style_transition(gpui::StyleTransition {
                                easing: crate::motion::smooth,
                                ..crate::controls::transition(180, None)
                            });
                        row
                    })
                    .relative()
                    .children(self.chrome.tour.mark(tour::Step::Message, cx))
                    .w_full()
                    .when(!self.agent, |row| {
                        row.drag_over::<crate::transfers::Dragged>(|s, _, _, _| {
                            s.border_color(rgb(Color::AccentText))
                        })
                        .drag_over::<gpui::ExternalPaths>(|s, _, _, _| {
                            s.border_color(rgb(Color::AccentText))
                        })
                        .on_drop(cx.listener(|s, files: &crate::transfers::Dragged, _, cx| {
                            cx.stop_propagation();
                            s.drop_worker_files(files.paths(), cx)
                        }))
                        .on_drop(cx.listener(
                            |s, files: &gpui::ExternalPaths, _, cx| {
                                cx.stop_propagation();
                                s.drop_worker_files(files.paths().to_vec(), cx)
                            },
                        ))
                    })
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, w, cx| {
                            this.chat.input.update(cx, |s, cx| s.focus(w, cx))
                        }),
                    )
                    .child(
                        div()
                            .relative()
                            .w(input_width)
                            .min_h(entry_height)
                            .map(|input| self.delivery_input(input, mention_keys, cx))
                            .child(self.composer_entry(input_width, entry_height, entry_line, cx)),
                    )
                    .child(command)
                    .when(chat_panel || self.agent, |row| {
                        row.children(self.chat.composer_motion.field_ring(
                            field_focused,
                            accent,
                            window,
                        ))
                    }),
            )
            .children(self.delivery_actions(cx))
            .child(ComposerMeta::place(self.model_control(cx)))
            .children(self.chat.composer_motion.mention_exit(mention_keys, window))
    }
    fn release_send(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.chat.send_motion.get_mut().pressed) {
            cx.notify();
        }
    }

    fn composer_entry(
        &self,
        width: gpui::Pixels,
        height: gpui::Pixels,
        line: gpui::Pixels,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let disabled = self.agent_send_pending();
        let input = self.chat.input.read(cx);
        let label = if self.agent {
            crate::agent::MESSAGE_HINT.into()
        } else if self.chat.tab == PanelTab::Chat || self.reference_summary().0 > 0 {
            self.composer_hint()
        } else {
            "Message the Worker".into()
        };
        let description = Description::new("composer-entry", Role::TextInput, label)
            .focused_with(input.focus_handle(cx))
            .editing(&self.chat.input)
            .properties(|node| {
                node.set_value(input.value().to_string());
                self.describe_worker_mentions(node);
                if disabled {
                    node.set_disabled();
                }
            });
        let description = if disabled {
            description
        } else {
            description.actions(
                &[Action::SetValue],
                Rc::new(cx.listener(|view, request: &ActionRequest, w, cx| {
                    if view.agent_send_pending() {
                        return;
                    }
                    if let Some(ActionData::Value(value)) = &request.data {
                        view.chat.input.update(cx, |input, cx| {
                            input.set_value(value.to_string(), w, cx);
                            input.focus(w, cx);
                        });
                    }
                })),
            )
        };
        description.wrap(
            row().min_h(height).child(
                Input::new(&self.chat.input)
                    .disabled(disabled)
                    .w(width)
                    .appearance(false)
                    .with_size(height)
                    .text_size(crate::appearance::ui().metrics.font(tokens::Text::Body))
                    .line_height(line)
                    .px_0()
                    .py_0(),
            ),
        )
    }

    fn model_control(&self, cx: &Context<Self>) -> Div {
        let picker = &self.chat.models;
        let setup = picker.needs_setup();
        let caption_text = picker.label();
        let name = if setup {
            caption_text.clone()
        } else {
            let owner = if self.agent {
                "the AmpleFile Agent"
            } else {
                self.nav
                    .folder
                    .as_ref()
                    .map_or("the Worker", |folder| folder.name.as_str())
            };
            format!("Change the model saved for {owner}. Selected model: {caption_text}")
        };
        let expanded = picker.open;
        let disabled = self.chat.running().is_some() || self.chat.busy;
        let leading = (!setup)
            .then(|| self.active_chat_harness())
            .flatten()
            .map(|harness| {
                icon(crate::chat_views::harness_icon_asset(harness), 14., MUTED).into_any_element()
            });
        let control = ComposerMeta::model(
            crate::appearance::ui(),
            "harness-picker",
            caption_text,
            leading,
            self.agent,
            setup,
            expanded,
            disabled,
        )
        .relative()
        .children(self.chrome.tour.mark(tour::Step::Model, cx));
        let description =
            Description::new("harness-picker", Role::Button, name).properties(move |node| {
                if disabled {
                    node.set_disabled();
                }
                if !setup {
                    node.set_has_popup(if cfg!(target_os = "macos") {
                        accesskit::HasPopup::Menu
                    } else {
                        accesskit::HasPopup::Listbox
                    });
                    node.set_expanded(expanded);
                    if expanded {
                        node.set_controls(vec![crate::accessibility::id("composer-model-list")]);
                    }
                }
            });
        if disabled {
            return self
                .composer_context(ComposerMeta::layout().child(description.wrap(control)), cx);
        }
        if setup {
            return ComposerMeta::layout().child(description.press(
                control,
                cx.listener(|v, _, w, cx| v.show_models(false, w, cx)),
            ));
        }
        let meta = ComposerMeta::layout().child(
            crate::motion::MotionPopover::shared(
                "chat-models",
                picker.open,
                description.focused_with(picker.trigger.clone()).press(
                    control,
                    cx.listener(|v, event: &gpui::ClickEvent, w, cx| {
                        if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                            v.show_models(false, w, cx);
                        }
                    }),
                ),
                cx.listener(|v, open, w, cx| {
                    if *open != v.chat.models.open {
                        v.show_models(false, w, cx);
                    }
                }),
            )
            .composer(
                picker.panel_bounds.get(),
                ComposerMenu::Models { agent: self.agent },
            )
            .replaced_by_menu(picker.context_open)
            .track_focus(&picker.focus)
            .when(picker.open, |p| p.child(self.model_picker(cx))),
        );
        self.composer_context(meta, cx)
    }

    fn composer_context(&self, meta: Div, cx: &Context<Self>) -> Div {
        meta.when(
            !self.agent && self.chat.tab == PanelTab::Chat && self.chat.models.selected.is_some(),
            |row| row.justify_between().child(self.context_control(cx)),
        )
    }

    fn follow_up_prompt(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.agent
            || self.chat.opening
            || self.chat.unavailable
            || self.blocks_new_message()
            || self.chat.tab != PanelTab::Chat
        {
            return None;
        }
        let index = self.chat.transcript.latest_assistant?;
        let prompt = self
            .chat
            .messages
            .get(index)?
            .details
            .get("landing")?
            .get("followUpPrompt")?
            .as_str()?
            .trim()
            .to_owned();
        if prompt.is_empty() {
            return None;
        }
        let accent = self
            .nav
            .folder
            .as_ref()
            .and_then(|folder| self.sidebar.styles.get(&folder.id).map(|style| style.color))
            .unwrap_or(crate::appearance::theme::SUGGESTED_PROMPT_ACCENT);
        let text = rgb(Color::AccentText);
        let outline = gpui::rgb(accent);
        let tint = |a| gpui::Rgba { a, ..outline };
        let highlight = move |mut style: gpui::StyleRefinement| {
            style.box_shadow = Some(vec![crate::controls::focus_ring(tint(0.12), 3.)]);
            style.bg(tint(0.17)).text_color(text).border_color(outline)
        };
        let tooltip = SharedString::from(prompt.clone());
        Some(
            Description::new(
                "suggested-follow-up",
                Role::Button,
                format!("Use suggested prompt: {prompt}"),
            )
            .press(
                row()
                    .id("suggested-follow-up")
                    .h(TOOL_WIDTH)
                    .px(SPACE_9)
                    .rounded(RADIUS_TIGHT)
                    .border_1()
                    .border_color(tint(0.38))
                    .bg(tint(0.11))
                    .text_color(text)
                    .cursor_default()
                    .transition_feedback_with(160, None, crate::motion::smooth)
                    .hover(highlight)
                    .in_focus(highlight)
                    .tooltip(move |_w, cx| crate::controls::tooltip(tooltip.clone(), cx))
                    .child(
                        div()
                            .truncate()
                            .text_size(crate::appearance::ui().metrics.font(Text::Compact))
                            .child(prompt.clone()),
                    ),
                cx.listener(move |view, _, w, cx| {
                    if !view.blocks_new_message() {
                        view.chat.input.update(cx, |input, cx| {
                            input.set_value(prompt.clone(), w, cx);
                            input.focus(w, cx);
                        });
                    }
                }),
            ),
        )
    }
}
