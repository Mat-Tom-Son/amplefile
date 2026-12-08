use super::*;

impl FileManager {
    pub(super) fn transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        use crate::transcript::{FirstMessage, LastMessage, PageDownMessages, PageUpMessages};
        self.chat.transcript.update_appearance(&self.chat.turns);
        let focus = self.chat.transcript.focus.clone();
        let mut log = column()
            .id("transcript")
            .flex_1()
            .min_h_0()
            .key_context("ChatTranscript")
            .track_focus(&focus)
            .on_action(cx.listener(|this, _: &FirstMessage, _, cx| {
                this.chat.transcript.first();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &LastMessage, _, cx| {
                this.chat.transcript.end();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageUpMessages, w, cx| {
                this.chat.transcript.page(-w.viewport_size().height * 0.65);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageDownMessages, w, cx| {
                this.chat.transcript.page(w.viewport_size().height * 0.65);
                cx.notify();
            }));
        if self.chat.transcript.virtualized() {
            let list = gpui::list(
                self.chat.transcript.list.clone(),
                cx.processor(|this, i, w, cx| this.transcript_line(i, w, cx)),
            )
            .flex_1()
            .min_h_0();
            log.child(list)
        } else {
            log = log
                .track_scroll(&self.chat.transcript.compact_scroll)
                .overflow_y_scroll()
                .py(px(9.));
            for i in 0..self.chat.transcript.len() {
                log = log.child(self.transcript_line(i, window, cx));
            }
            self.chat.transcript.compact_view(log)
        }
    }
    fn transcript_line(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use crate::appearance as style;
        use crate::transcript::Line;
        let viewport = if self.agent {
            f32::from(window.viewport_size().width)
        } else {
            self.panel_width(window)
        };
        // The panel includes a one-pixel divider. Give Markdown its actual reading
        // width during layout so wrapped lines count toward their message's height.
        let column_width = (viewport - 1.).min(style::chat_width());
        let wrap = column()
            .w(px(column_width))
            .flex_shrink_0()
            .mx_auto()
            .px(px(20.))
            .py(px(7.));
        let Some(line) = self.chat.transcript.line(index) else {
            return wrap.into_any_element();
        };
        let mut pictures = Vec::<amplefile_engine::ChatToolImage>::new();
        let text = match line {
            Line::Portable(i) => {
                let m = &self.chat.messages[i];
                if m.kind.as_deref() == Some("context_compaction") {
                    return wrap.child(caption(m.content.clone())).into_any_element();
                }
                pictures.extend(
                    crate::chat_pictures::portable(m)
                        .filter_map(|item| serde_json::from_value(item.clone()).ok()),
                );
                (
                    m.id.clone(),
                    m.role == "user",
                    m.content.clone(),
                    chrono::DateTime::parse_from_rfc3339(&m.created_at)
                        .ok()
                        .map(|time| time.to_utc()),
                )
            }
            Line::Prompt(i) => {
                let t = &self.chat.turns[i];
                (
                    t.user_message_id(),
                    true,
                    t.request.prompt.clone(),
                    chrono::DateTime::from_timestamp_millis(t.started_at_ms as i64),
                )
            }
            Line::Reply(i) => {
                let t = &self.chat.turns[i];
                (
                    t.assistant_message_id(),
                    false,
                    t.reply.clone(),
                    t.ended_at_ms
                        .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64)),
                )
            }
            Line::Error(i) => {
                let t = &self.chat.turns[i];
                (
                    format!("{}-error", t.request.id),
                    false,
                    t.error.clone().unwrap_or_default(),
                    None,
                )
            }
            Line::Compacted => {
                return wrap
                    .child(caption(
                        "Earlier messages were summarized. Your Chat history is still available.",
                    ))
                    .into_any_element();
            }
            Line::Working(i) => {
                let t = &self.chat.turns[i];
                (
                    format!("{}-working", t.request.id),
                    false,
                    format!("{} is working…", t.request.harness.label()),
                    None,
                )
            }
            Line::Tool(i, j) => {
                let tool = &self.chat.turns[i].tools[j];
                if let Some(picture) = tool.image.clone() {
                    return wrap
                        .child(self.chat_picture(&tool.id, picture, cx))
                        .into_any_element();
                }
                return wrap
                    .child(caption(format!("{} · {}", tool.name, tool.status)))
                    .into_any_element();
            }
            Line::Question => {
                return wrap
                    .children(self.interaction_form(window, cx))
                    .into_any_element();
            }
        };
        let (id, user, content, timestamp) = text;
        let content: SharedString = content.into();
        let available = column_width - 40.;
        let mut text_width = available - 4.;
        if user {
            // Short prompts hug their text. A long or multiline prompt uses the
            // same 85% maximum as the release, regardless of the selected font.
            let limit = (available * 0.85 - 24.).max(1.);
            text_width = if content.len() > 512 {
                limit
            } else {
                content
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(|line| {
                        let mut run = window.text_style().to_run(line.len());
                        run.font.family = style::reading_family().into();
                        let shaped = window.text_system().shape_line(
                            line.to_owned().into(),
                            px(style::reading_size()),
                            &[run],
                            None,
                        );
                        f32::from(shaped.width).ceil() + 1.
                    })
                    .fold(1., f32::max)
                    .min(limit)
            };
        }
        let saved_reply = match line {
            Line::Portable(i) => self.chat.messages[i].role == "assistant",
            Line::Reply(i) => self.chat.turns[i].status.is_terminal(),
            _ => false,
        };
        let links = saved_reply.then(|| self.reply_file_links(cx)).flatten();
        let body = crate::transcript::prose::message(&id, content.clone(), text_width, links, window, cx);
        let surface = column()
            .flex_shrink_0()
            .when(user, |d| {
                d.px(px(12.))
                    .pt(px(7.))
                    .pb(px(7. + style::paragraph_gap()))
                    .rounded(px(16.))
                    .bg(style::chat_bubble())
            })
            .when(!user, |d| d.px(px(2.)).py(px(6.)))
            .child(body);
        wrap.group("chat-message")
            .when(user, |d| d.items_end())
            .child(surface)
            .when_some(timestamp, |d, time| {
                let copy = Button::new(SharedString::from(format!("copy-{id}")))
                    .ghost()
                    .compact()
                    .tooltip("Copy Message")
                    .w(px(22.))
                    .h(px(20.))
                    .cursor_default()
                    .child(icon("copy", 13., MUTED))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(content.to_string()));
                    });
                d.child(
                    row()
                        .id(SharedString::from(format!("footer-{id}")))
                        .focusable()
                        .h(px(24.))
                        .mt(px(2.))
                        .gap(px(4.))
                        .when(user, |d| d.mb(px(-8.)))
                        .opacity(0.)
                        .group_hover("chat-message", |d| d.opacity(1.))
                        .in_focus(|d| d.opacity(1.))
                        .child(copy)
                        .child(
                            div().text_size(px(11.)).text_color(rgb(MUTED)).child(
                                time.with_timezone(&chrono::Local)
                                    .format("%b %-d, %-I:%M %p")
                                    .to_string(),
                            ),
                        ),
                )
            })
            .children(
                pictures
                    .into_iter()
                    .map(|image| self.chat_picture(&id, image, cx)),
            )
            .into_any_element()
    }
    pub(super) fn worker_chat_header(&self, cx: &Context<Self>) -> gpui::AnyElement {
        let title = self
            .chat
            .chats
            .iter()
            .find(|c| c.id == self.chat.id)
            .map_or("New Chat", |c| c.title.as_str())
            .to_owned();
        let view = cx.weak_entity();
        let back_label = self.back_label();
        let actions = self.folder.clone().zip(
            self.chat
                .chats
                .iter()
                .find(|chat| chat.id == self.chat.id)
                .cloned(),
        );
        let menu_owner = view.clone();
        let header = row()
            .id("worker-chat-header")
            .w_full()
            .h(px(56.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(6.))
            .child(
                row()
                    .id("back-from-chat")
                    .w(px(28.))
                    .h(px(26.))
                    .flex_shrink_0()
                    .justify_center()
                    .rounded_full()
                    .control_feedback()
                    .focusable()
                    .tooltip(move |w, cx| Tooltip::new(back_label).build(w, cx))
                    .child(icon("back", 16., MUTED))
                    .on_key_down(cx.listener(|v, e: &gpui::KeyDownEvent, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            v.show_folder_panel(v.chat.return_to_history, w, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.show_folder_panel(v.chat.return_to_history, w, cx)
                    })),
            )
            .child(
                Button::new("worker-chat-title")
                    .ghost()
                    .compact()
                    .min_w_0()
                    .px(px(6.))
                    .h(px(26.))
                    .gap(px(4.))
                    .cursor_default()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(crate::appearance::text_size()))
                            .font_family(
                                if crate::appearance::reading_family()
                                    == crate::appearance::interface_family()
                                {
                                    crate::appearance::strong_reading_family()
                                } else {
                                    crate::appearance::interface_family()
                                },
                            )
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(icon("chevron", 10., MUTED))
                    .dropdown_menu(move |mut menu, w, cx| {
                        let new_view = view.clone();
                        menu = menu.item(
                            gpui_component::menu::PopupMenuItem::new("New Chat").on_click(
                                move |_, w, cx| {
                                    let _ =
                                        new_view.update(cx, |v, cx| v.new_worker_message(w, cx));
                                },
                            ),
                        );
                        crate::child_chats::chat_menu(menu, view.clone(), w, cx)
                    }),
            );
        if let Some((folder, chat)) = actions {
            header
                .context_menu(move |menu, w, cx| {
                    crate::chat_lifecycle::menu(
                        menu,
                        menu_owner.clone(),
                        folder.clone(),
                        chat.clone(),
                        w,
                        cx,
                    )
                })
                .into_any_element()
        } else {
            header.into_any_element()
        }
    }
    pub(super) fn composer(&self, footer: Div, window: &Window, cx: &Context<Self>) -> Div {
        let running = self.chat.running().is_some();
        let can_send = self.chat.has_message && self.chat.refs.checking == 0
            && (!self.chat.busy || self.chat.opening) && self.chat.deferred_send.is_none();
        let panel_width = if self.agent {
            f32::from(window.viewport_size().width)
        } else {
            self.panel_width(window)
        };
        // GPUI's text input needs a measured width for its text and caret layout.
        let input_width = px((panel_width - 68.).max(1.));
        let mentions = self.worker_mentions(cx);
        let mention_keys = mentions.is_some();
        footer
            .children(mentions)
            .children(self.reference_chips(cx))
            .child(
                row()
                    .id("composer-drop").relative().children(self.tour.mark(tour::Step::Message,cx))
                    .w_full()
                    .when(!self.agent,|row|row
                        .drag_over::<crate::transfers::Dragged>(|s,_,_,_|s.border_color(rgb(0x55adff)))
                        .drag_over::<gpui::ExternalPaths>(|s,_,_,_|s.border_color(rgb(0x55adff)))
                        .on_drop(cx.listener(|s,files:&crate::transfers::Dragged,_,cx|{cx.stop_propagation();s.drop_worker_files(files.paths(),cx)}))
                        .on_drop(cx.listener(|s,files:&gpui::ExternalPaths,_,cx|{cx.stop_propagation();s.drop_worker_files(files.paths().to_vec(),cx)})))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, w, cx| {
                            this.chat.input.update(cx, |s, cx| s.focus(w, cx))
                        }),
                    )
                    .bg(rgb(CONTROL))
                    .rounded(px(17.))
                    .border_1()
                    .border_color(rgb(ACTIVE))
                    .p(px(3.))
                    .pl(px(10.))
                    .child(
                        div()
                            .relative()
                            .w(input_width)
                            .when(!self.agent, |d|d.h(px(32.)))
                            .when(self.agent, |d|d.min_h(px(32.)).key_context("AgentComposer").capture_action(cx.listener(|s,a:&gpui_component::input::Enter,w,cx|{
                                if !a.secondary {cx.stop_propagation();s.send(w,cx);}
                            })))
                            .when(mention_keys, |input| self.mention_keys(input, cx))
                            .child(
                                Input::new(&self.chat.input)
                                    .w(input_width)
                                    .when(!self.agent, |d|d.h(px(32.)))
                                    .appearance(false),
                            )
                            .children(self.accessibility.composer_bounds(cx)),
                    )
                    .child(
                        icon_button("send-stop", if running { "Stop" } else { "Send Message" },
                            if running { "stop" } else { "send" }, running || can_send, running || can_send)
                            .flex_shrink_0()
                            .when(running || can_send, |b| b.on_click(cx.listener(move |this, _, w, cx| {
                                if running { this.stop(cx) } else { this.send(w, cx) }
                            }))),
                    ),
            )
            .child(self.model_control(cx))
    }
    fn model_control(&self, cx: &Context<Self>) -> Div {
        let picker = &self.chat.models;
        let control = Button::new("harness-picker")
            .relative()
            .children(self.tour.mark(tour::Step::Model, cx))
            .compact()
            .ghost()
            .disabled(self.chat.running().is_some() || self.chat.busy)
            .child(caption(picker.label()).truncate());
        if picker.needs_setup() {
            return row().child(control.on_click(cx.listener(|v, _, w, cx| v.show_models(false, w, cx))));
        }
        row().child(
            Popover::new("chat-models")
                .anchor(gpui::Corner::BottomLeft)
                .open(picker.open)
                .track_focus(&picker.focus)
                .trigger(control.child(icon("chevron",12.,MUTED)))
                .on_open_change(cx.listener(|v, open, w, cx| {
                    if *open != v.chat.models.open {
                        v.show_models(false, w, cx);
                    }
                }))
                .when(picker.open, |p| p.child(self.model_picker(cx).w(px(280.)))),
        ).when(self.chat.tab==PanelTab::Chat && picker.selected.is_some(),|row|row.justify_between().child(self.context_control(cx)))
    }
}
