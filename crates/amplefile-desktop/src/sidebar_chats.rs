use super::*;
use crate::folder_panel::SidebarChat;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const FOLDED: &str = "native-window/chats-folded.json";
const SEEN: &str = "native-window/chat-replies-seen.json";

#[derive(Default)]
pub(crate) struct ChatList {
    folded: bool,
    seen: SeenReplies,
    held_order: Vec<(String, String)>,
}

#[derive(Default, Serialize, Deserialize)]
struct SeenReplies {
    #[serde(default)]
    baseline: String,
    #[serde(default)]
    replies: BTreeMap<String, String>,
}

impl ChatList {
    pub(crate) fn load(state: &Path) -> Self {
        let mut seen: SeenReplies = preferences::read(&state.join(SEEN))
            .ok()
            .flatten()
            .unwrap_or_default();
        if seen.baseline.is_empty() {
            seen.baseline = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let _ = preferences::write(&state.join(SEEN), &seen);
        }
        Self {
            folded: preferences::read(&state.join(FOLDED))
                .ok()
                .flatten()
                .unwrap_or(false),
            seen,
            held_order: Vec::new(),
        }
    }

    fn is_unread(&self, row: &SidebarChat) -> bool {
        let Some(at) = row.replied_at.as_deref() else {
            return false;
        };
        at > self
            .seen
            .replies
            .get(&reply_key(&row.folder.id, &row.chat.id))
            .map_or(self.seen.baseline.as_str(), String::as_str)
    }
}

fn reply_key(folder: &str, chat: &str) -> String {
    format!("{folder}/{chat}")
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Status {
    Question,
    NewReply,
    Working,
}

impl Status {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Question => "Question",
            Self::NewReply => "New Reply",
            Self::Working => "Working",
        }
    }

    fn color(self) -> u32 {
        match self {
            Self::Question => 0xedbe72,
            Self::NewReply => 0x69ce90,
            Self::Working => BLUE,
        }
    }
}

impl FileManager {
    pub(crate) fn chat_status(&self, record: &SidebarChat) -> Option<Status> {
        let visible = self.chat.tab == PanelTab::Chat
            && self
                .folder
                .as_ref()
                .is_some_and(|folder| folder.id == record.folder.id)
            && self.chat.id == record.chat.id;
        let branch = self
            .extras
            .branches
            .attention(&record.folder.id, &record.chat.id);
        if record.question
            || branch == Some("Question · ")
            || visible
                && self
                    .chat
                    .turns
                    .iter()
                    .any(|t| !t.status.is_terminal() && t.interaction.is_some())
        {
            Some(Status::Question)
        } else if self.extras.sidebar_chats.is_unread(record) {
            Some(Status::NewReply)
        } else if record.working || branch.is_some() || visible && self.chat.running().is_some() {
            Some(Status::Working)
        } else {
            None
        }
    }

    pub(super) fn mark_current_reply_seen(&mut self, window: &Window) {
        if self.chat.opening
            || !self.front_tab
            || !self.panel
            || self.chat.tab != PanelTab::Chat
            || self.chat.child.is_some()
            || !window.is_window_active()
        {
            return;
        }
        let Some(folder) = self.folder.as_ref() else {
            return;
        };
        let Some(record) = self
            .extras
            .chats
            .iter()
            .find(|r| r.folder.id == folder.id && r.chat.id == self.chat.id)
        else {
            return;
        };
        let list = &mut self.extras.sidebar_chats;
        if !list.is_unread(record) {
            return;
        }
        let Some(at) = record.replied_at.clone() else {
            return;
        };
        let key = reply_key(&record.folder.id, &record.chat.id);
        let path = self.state.join(SEEN);
        if let Ok(Some(seen)) = preferences::read::<SeenReplies>(&path) {
            list.seen = seen;
        }
        list.seen.replies.insert(key, at);
        let _ = preferences::write(&path, &list.seen);
    }

    fn ordered_chats(&self) -> Vec<(&SidebarChat, Option<Status>)> {
        let held: HashMap<_, _> = self
            .extras
            .sidebar_chats
            .held_order
            .iter()
            .enumerate()
            .map(|(index, (folder, chat))| ((folder.as_str(), chat.as_str()), index))
            .collect();
        let mut rows = self
            .extras
            .chats
            .iter()
            .map(|row| (row, self.chat_status(row)))
            .collect::<Vec<_>>();
        rows.sort_by(|(a, sa), (b, sb)| {
            let position = |r: &SidebarChat| {
                *held
                    .get(&(r.folder.id.as_str(), r.chat.id.as_str()))
                    .unwrap_or(&usize::MAX)
            };
            position(a)
                .cmp(&position(b))
                .then_with(|| {
                    sa.map_or(3, |status| status as u8)
                        .cmp(&sb.map_or(3, |status| status as u8))
                })
                .then_with(|| b.chat.updated_at.cmp(&a.chat.updated_at))
                .then_with(|| (&a.folder.id, &a.chat.id).cmp(&(&b.folder.id, &b.chat.id)))
        });
        rows
    }

    pub(super) fn sidebar_chats(
        &self,
        frame_time: std::time::Instant,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        if self.extras.chats.is_empty() && self.tour.step.is_none() {
            return None;
        }
        let rows = self.ordered_chats();
        let folded = self.extras.sidebar_chats.folded;
        let attention = rows
            .iter()
            .filter(|(_, status)| matches!(status, Some(Status::Question | Status::NewReply)))
            .count();
        let mut chats = column()
            .id("sidebar-chats")
            .relative()
            .flex_shrink_0()
            .on_hover(cx.listener(|v, hovered: &bool, _, cx| {
                v.extras.sidebar_chats.held_order = if *hovered {
                    v.ordered_chats()
                        .into_iter()
                        .map(|(row, _)| (row.folder.id.clone(), row.chat.id.clone()))
                        .collect()
                } else {
                    Vec::new()
                };
                cx.notify();
            }))
            .child(
                row()
                    .justify_between()
                    .mx(px(9.))
                    .mt(px(20.))
                    .mb(px(5.))
                    .child(
                        Button::new("fold-sidebar-chats")
                            .compact()
                            .ghost()
                            .gap(px(4.))
                            .child(caption("Chats"))
                            .child(caption(if folded { "›" } else { "⌄" }))
                            .when(folded && attention > 0, |button| {
                                button.child(caption(attention.to_string()))
                            })
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.extras.sidebar_chats.folded = !v.extras.sidebar_chats.folded;
                                if let Err(e) = preferences::write(
                                    &v.state.join(FOLDED),
                                    &v.extras.sidebar_chats.folded,
                                ) {
                                    v.operation_notice = Some(e.to_string());
                                }
                                cx.notify();
                            })),
                    )
                    .when(self.folder.is_some(), |header| {
                        header.child(
                            button("new-chat", "New Chat", "plus", false)
                                .on_click(cx.listener(|v, _, w, cx| v.new_worker_message(w, cx))),
                        )
                    }),
            );
        if folded {
            return Some(chats);
        }
        let limit = if self.extras.branches.show_all {
            usize::MAX
        } else {
            6
        };
        for (record, status) in rows.into_iter().take(limit) {
            let id = record.chat.id.clone();
            let folder = record.folder.clone();
            let key = reply_key(&folder.id, &id);
            let label = format!(
                "{} — {}{}",
                record.chat.title,
                folder.name,
                status.map_or_else(String::new, |status| format!(
                    " · {}",
                    if status == Status::Question {
                        "Asked You a Question"
                    } else {
                        status.label()
                    }
                ))
            );
            let selected = self.chat.tab == PanelTab::Chat
                && self.chat.id == id
                && self.folder.as_ref().is_some_and(|f| f.id == folder.id)
                && self.chat.child.is_none();
            let menu_owner = cx.weak_entity();
            let menu_folder = folder.clone();
            let menu_chat = record.chat.clone();
            let menu =
                move |menu: gpui_component::menu::PopupMenu,
                      w: &mut Window,
                      cx: &mut Context<gpui_component::menu::PopupMenu>| {
                    crate::chat_lifecycle::menu(
                        menu,
                        menu_owner.clone(),
                        menu_folder.clone(),
                        menu_chat.clone(),
                        w,
                        cx,
                    )
                };
            let context_menu = menu.clone();
            chats = chats.child(
                row()
                    .id(SharedString::from(key.clone()))
                    .h(px(42.))
                    .gap(px(8.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .filled_feedback(rgb(selection_marker(selected)))
                    .children(self.branch_toggle(
                        &folder.id,
                        &id,
                        &record.chat.title,
                        frame_time,
                        cx,
                    ))
                    .child(
                        styled_glyph(true, true, self.extras.styles.get(&folder.id), 18.)
                            .when_some(status, |glyph, status| {
                                glyph.child(
                                    div()
                                        .absolute()
                                        .bottom_0()
                                        .right_0()
                                        .rounded_full()
                                        .size(px(7.))
                                        .border_1()
                                        .border_color(rgb(SIDE))
                                        .bg(rgb(status.color())),
                                )
                            }),
                    )
                    .child(
                        column()
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().child(record.chat.title.clone()))
                            .child(
                                row()
                                    .gap(px(3.))
                                    .when_some(status, |meta, status| {
                                        meta.child(
                                            caption(format!("{} ·", status.label()))
                                                .text_color(rgb(status.color())),
                                        )
                                    })
                                    .child(caption(folder.name.clone()).truncate()),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("chat-actions-{key}")))
                            .ghost()
                            .compact()
                            .w(px(23.))
                            .h(px(22.))
                            .label("…")
                            .tooltip("Chat Actions")
                            .dropdown_menu(menu),
                    )
                    .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        v.visit_chat(folder.clone(), id.clone(), w, cx)
                    }))
                    .context_menu(context_menu),
            );
            for branch in self.extras.branches.sidebar_rows(
                &record.folder.id,
                &record.chat.id,
                Some(frame_time),
            ) {
                let child = branch.child;
                let folder = record.folder.clone();
                let id = child.chat.clone();
                let content = row()
                    .id(SharedString::from(format!(
                        "child-row-{}-{}",
                        folder.id, id
                    )))
                    .pl(px(12. + 10. * branch.depth.min(3) as f32))
                    .pr(px(5.))
                    .gap(px(5.))
                    .min_h(px(37.))
                    .flex_shrink_0()
                    .rounded(px(5.))
                    .when(branch.interactive, |r| r.control_feedback())
                    .children(
                        self.branch_toggle(&folder.id, &id, &child.title, frame_time, cx)
                            .map(|button| button.disabled(!branch.interactive)),
                    )
                    .child(icon("chat", 14., BLUE))
                    .child(
                        column()
                            .min_w_0()
                            .child(div().truncate().child(child.title.clone()))
                            .child(caption(self.child_meta(child)).truncate()),
                    )
                    .when(branch.interactive, |r| {
                        r.on_click(cx.listener(move |v, _, w, cx| {
                            v.visit_chat(folder.clone(), id.clone(), w, cx)
                        }))
                    });
                chats = chats.child(if branch.fraction < 1. {
                    div()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .h(px(37. * branch.fraction))
                        .child(
                            content
                                .relative()
                                .top(px(-7. * (1. - branch.fraction)))
                                .opacity(branch.fraction),
                        )
                        .into_any_element()
                } else {
                    content.into_any_element()
                });
            }
        }
        if self.extras.chats.len() > 6 {
            chats = chats.child(
                Button::new("more-sidebar-chats")
                    .ghost()
                    .compact()
                    .label(if self.extras.branches.show_all {
                        "Show Less"
                    } else {
                        "Show All"
                    })
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.extras.branches.show_all = !v.extras.branches.show_all;
                        cx.notify();
                    })),
            );
        }
        Some(chats)
    }
}
