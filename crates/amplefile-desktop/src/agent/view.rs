use super::*;
use crate::appearance::{rgb, theme::Color};
use crate::semantics::{self, Description};
use accesskit::Role;
use amplefile_desktop::ui::{ChatHeader, IconButton, tokens::*};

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
        let history = self
            .chat
            .agent_history
            .as_ref()
            .is_some_and(|history| history.open);
        let child = self.selected_child();
        let title = if history {
            "Chats".into()
        } else {
            self.agent_chat_title()
        };
        let ui = crate::appearance::ui();
        let cap = |id, label, glyph| IconButton::new(ui, id, label, glyph).build();
        ChatHeader::Agent {
            back: history || child.is_some(),
        }
        .layout(ui)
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
                ChatHeader::title(ui, title.clone())
                    .id("agent-title")
                    .flex_1()
                    .when(!history, |label| {
                        label.tooltip(move |_w, cx| crate::controls::tooltip(title.clone(), cx))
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
        })
    }

    pub(crate) fn render_agent(&mut self, w: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        use crate::{
            controls::Button,
            views::{caption, column},
        };

        let branch_time = if self
            .chat
            .agent_history
            .as_ref()
            .is_some_and(|history| history.open)
        {
            self.chat.branches.motion.update(w)
        } else {
            std::time::Instant::now()
        };
        let pane = column()
            .relative()
            .track_focus(&self.focus)
            .key_context("AgentPopover")
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape" && !this.agent_escape_in_composer(w, cx) {
                    if this.chat.agent_history.as_ref().is_some_and(|h| h.open) {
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
            .text_size(crate::appearance::ui().metrics.font(Text::Body))
            .child(self.agent_header(cx));
        let pane = if let Some(error) = &self.chat.agent_state.load_error {
            pane.child(
                column()
                    .p(SPACE_12)
                    .gap(SPACE_7)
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
        } else if self.chat.agent_state.loading_chat {
            pane.child(
                column().p(SPACE_12).child(
                    Description::new("agent-loading-chat", Role::Status, "Loading Chat…")
                        .wrap(caption("Loading Chat…")),
                ),
            )
        } else if let Some(history) = self.agent_history_contents(branch_time, w, cx) {
            pane.child(history)
        } else if self.chat.unavailable {
            pane.child(
                column()
                    .p(SPACE_12)
                    .gap(SPACE_7)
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
                        && Bounds::new(
                            gpui::point(gpui::Pixels::ZERO, gpui::Pixels::ZERO),
                            w.viewport_size(),
                        )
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
                                            .gap(SPACE_4)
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
