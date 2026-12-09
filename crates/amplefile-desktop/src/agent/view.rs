use super::*;
use crate::appearance::{rgb, theme::Color};
use crate::semantics::{self, Description};
use accesskit::Role;

impl FileManager {
    pub(crate) fn agent_chat_title(&self) -> String {
        if let Some(child) = self.selected_child() {
            return child.title.clone();
        }
        self.chat
            .chats
            .iter()
            .find(|chat| chat.id == self.chat.id)
            .map_or_else(|| "New Chat".into(), |chat| chat.title.clone())
    }

    fn agent_header(&self, cx: &Context<Self>) -> gpui::Div {
        use crate::views::{row, with_separator};
        use gpui_component::tooltip::Tooltip;

        let history = self
            .agent_history
            .as_ref()
            .is_some_and(|history| history.open);
        let child = self.selected_child();
        let title = if history {
            "Chats".into()
        } else {
            self.agent_chat_title()
        };
        let cap = |id: &'static str, label: &'static str, glyph: &'static str| {
            row()
                .id(id)
                .justify_center()
                .size(px(25.))
                .rounded_full()
                .border_1()
                .border_color(gpui::transparent_black())
                .text_color(rgb(Color::TextMuted))
                .hover(|style| style.bg(rgb(Color::CapHover)).text_color(rgb(Color::Text)))
                .child(crate::motion::chat::control_icon(glyph, 14.))
                .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                .map(|mut cap| {
                    cap.interactivity()
                        .set_style_transition(crate::controls::transition(110, None));
                    cap
                })
        };
        let pane = row()
            .w_full()
            .h(px(44.))
            .flex_shrink_0()
            .px(px(14.))
            .gap(px(5.))
            .when(history, |pane| {
                pane.child(
                    Description::new("agent-back", Role::Button, "Back to Chat").press(
                        cap("agent-back", "Back to Chat", "back"),
                        cx.listener(|this, _, w, cx| this.toggle_agent_chats(w, cx)),
                    ),
                )
            })
            .when(!history && child.is_some(), |pane| {
                pane.child(
                    Description::new(
                        "agent-parent",
                        Role::Button,
                        child.map_or_else(
                            || "Back to Parent Chat".to_owned(),
                            |child| format!("Back to {}", self.parent_chat_title(child)),
                        ),
                    )
                    .press(
                        cap("agent-parent", "Back to Parent Chat", "back"),
                        cx.listener(|this, _, w, cx| this.chat_back(w, cx)),
                    ),
                )
            })
            .child(
                Description::new("agent-chat-title", Role::Heading, title.clone()).wrap(
                    gpui::div()
                        .id("agent-title")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title.clone())
                        .when(!history, |label| {
                            label.tooltip(move |w, cx| Tooltip::new(title.clone()).build(w, cx))
                        }),
                ),
            )
            .when(!history, |pane| {
                pane.child(
                    Description::new("agent-conversations", Role::Button, "Chats").press(
                        cap("agent-conversations", "Chats", "history"),
                        cx.listener(|this, _, w, cx| this.toggle_agent_chats(w, cx)),
                    ),
                )
            })
            .child({
                let desc = Description::new("agent-new-chat", Role::Button, "New Chat");
                let button = cap("agent-new-chat", "New Chat", "agent-new-chat");
                if self.agent_send_pending() {
                    desc.properties(|node| node.set_disabled())
                        .wrap(button.opacity(0.45))
                        .into_any_element()
                } else {
                    desc.press(
                        button,
                        cx.listener(|this, _, w, cx| this.new_agent_chat(w, cx)),
                    )
                    .into_any_element()
                }
            })
            .when(!history && child.is_none(), |pane| {
                pane.children(self.chat_harness_mark())
            });
        with_separator(pane, gpui_component::Placement::Bottom)
    }

    pub(crate) fn render_agent(&mut self, w: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        use crate::{
            controls::Button,
            views::{caption, column},
        };

        let branch_time = if self
            .agent_history
            .as_ref()
            .is_some_and(|history| history.open)
        {
            self.extras.branches.motion.update(w)
        } else {
            std::time::Instant::now()
        };
        let pane = column()
            .relative()
            .track_focus(&self.focus)
            .key_context("AgentPopover")
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape" && !this.agent_escape_in_composer(w, cx) {
                    if this.agent_history.as_ref().is_some_and(|h| h.open) {
                        this.agent_history_escape(w, cx);
                    } else if this.selected_child().is_some() {
                        this.chat_back(w, cx);
                    } else {
                        this.dismiss_agent(w, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::tabs::CloseTab, w, cx| this.dismiss_agent(w, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleAgent, w, cx| this.dismiss_agent(w, cx)))
            .on_action(cx.listener(|this, _: &StopWorker, w, cx| this.stop(w, cx)))
            .size_full()
            .bg(rgb(Color::Panel))
            .text_color(rgb(Color::Text))
            .font_family(crate::appearance::interface_family())
            .text_size(px(crate::appearance::text_size()))
            .child(self.agent_header(cx));
        let pane = if let Some(error) = &self.agent_state.load_error {
            pane.child(
                column()
                    .p(px(12.))
                    .gap(px(7.))
                    .child(
                        Description::new(
                            "agent-load-error",
                            Role::Alert,
                            format!("The AmpleFile Agent is unavailable. {error}"),
                        )
                        .wrap(
                            column()
                                .child("The AmpleFile Agent is unavailable.")
                                .child(caption(error.clone())),
                        ),
                    )
                    .child(
                        Button::new("retry-agent")
                            .compact()
                            .label("Try Again")
                            .accessible()
                            .on_click(cx.listener(|this, _, w, cx| this.load_agent(w, cx))),
                    ),
            )
        } else if self.agent_state.loading_chat {
            pane.child(
                column().p(px(12.)).child(
                    Description::new("agent-loading-chat", Role::Status, "Loading Chat…")
                        .wrap(caption("Loading Chat…")),
                ),
            )
        } else if let Some(history) = self.agent_history_contents(branch_time, w, cx) {
            pane.child(history)
        } else if self.chat.unavailable {
            pane.child(
                column()
                    .p(px(12.))
                    .gap(px(7.))
                    .child(semantics::text(
                        "agent-missing-chat",
                        "This Chat is unavailable.",
                        gpui::div().child("This Chat is unavailable."),
                    ))
                    .child(
                        Button::new("choose-agent-chat")
                            .compact()
                            .label("Choose Another Chat")
                            .accessible()
                            .on_click(cx.listener(|this, _, w, cx| this.toggle_agent_chats(w, cx))),
                    ),
            )
        } else {
            pane.children(self.agent_background_work(cx))
                .child(column().flex_1().min_h_0().child(self.inspector(w, cx)))
        };
        column().size_full().child(
            column()
                .size_full()
                .relative()
                .id("agent-drop-target")
                .capture_action(cx.listener(Self::capture_agent_paste))
                .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, w, cx| {
                    this.drop_agent_paths(paths.paths(), paths.links(), w, cx);
                    cx.stop_propagation();
                }))
                .on_drop(cx.listener(|this, text: &gpui::ExternalText, w, cx| {
                    this.drop_agent_text(text.text(), w, cx);
                    cx.stop_propagation();
                }))
                .on_drop(
                    cx.listener(|this, drag: &crate::transfers::Dragged, w, cx| {
                        this.drop_agent_paths(&drag.paths(), &[], w, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(pane)
                .when(
                    cx.has_active_drag()
                        && Bounds::new(gpui::point(px(0.), px(0.)), w.viewport_size())
                            .contains(&w.mouse_position()),
                    |pane| {
                        pane.child(
                            Description::new(
                                "agent-drop-overlay",
                                Role::Status,
                                "Drop to Add. Files, folders, or links",
                            )
                            .properties(|node| node.set_live(accesskit::Live::Polite))
                            .wrap(
                                gpui::div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .border_2()
                                    .border_color(rgb(crate::views::BLUE))
                                    .bg(rgb(Color::Panel))
                                    .child(
                                        column()
                                            .items_center()
                                            .gap(px(4.))
                                            .child(
                                                gpui::div()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .child("Drop to Add"),
                                            )
                                            .child(caption("Files, folders, or links")),
                                    ),
                            ),
                        )
                    },
                ),
        )
    }
}
