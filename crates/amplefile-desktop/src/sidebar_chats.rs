use super::*;
use crate::appearance::theme::Color;
use crate::menus::{ContextMenuExt, MenuButton, PopupMenuItem};
use crate::semantics::Description;
use crate::{
    appearance::rgb,
    chat::PanelTab,
    controls::{Button, ControlFeedback},
    folder_panel::SidebarChat,
    views::{
        ACTIVE, BLUE, MUTED, SIDE, button, caption, column, icon, row, selection_marker,
        styled_glyph,
    },
};
use accesskit::Role;
use gpui::{Div, SharedString, Stateful, div};
use gpui_component::{Disableable, tooltip::Tooltip};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::BTreeMap;

const FOLDED: &str = "native-window/chats-folded.json";
const SEEN: &str = "native-window/chat-replies-seen.json";

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Filter {
    folder_only: bool,
    show_archived: bool,
}

impl Filter {
    fn includes(self, row: &SidebarChat, current: Option<&ConnectedFolder>) -> bool {
        (self.show_archived || row.chat.archived_at.is_none())
            && (!self.folder_only || current.is_some_and(|folder| folder.id == row.folder.id))
    }
}

#[derive(Default)]
pub(crate) struct ChatList {
    pub(crate) filter: Filter,
    folded: bool,
    seen: SeenReplies,
    held_order: Option<Vec<(String, String)>>,
    pointer_inside: bool,
    focus_inside: bool,
    focus: Option<FocusHandle>,
    _focus_events: Vec<gpui::Subscription>,
    window_active: bool,
    disclosure: RefCell<crate::motion::ChatsDisclosure>,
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
            ..Self::default()
        }
    }

    pub(super) fn is_unread(&self, row: &SidebarChat) -> bool {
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
    Archived,
}

impl Status {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Question => "Question",
            Self::NewReply => "New Reply",
            Self::Working => "Working",
            Self::Archived => "Archived",
        }
    }

    fn color(self) -> Color {
        match self {
            Self::Question => Color::ChatQuestion,
            Self::NewReply => Color::SuccessText,
            Self::Working => BLUE,
            Self::Archived => MUTED,
        }
    }

    fn badge_color(self) -> Color {
        match self {
            Self::Question => Color::ChatQuestionBadge,
            _ => self.color(),
        }
    }
}

impl FileManager {
    pub(crate) fn chat_status(&self, record: &SidebarChat) -> Option<Status> {
        if record.chat.archived_at.is_some() {
            return Some(Status::Archived);
        }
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

    pub(super) fn observe_chat_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        self.extras.sidebar_chats.focus = Some(focus.clone());
        self.extras.sidebar_chats._focus_events = vec![
            cx.on_focus_in(&focus, window, |v, _, cx| {
                v.extras.sidebar_chats.focus_inside = true;
                v.update_chat_order(cx);
            }),
            cx.on_focus_out(&focus, window, |v, _, _, cx| {
                v.extras.sidebar_chats.focus_inside = false;
                v.update_chat_order(cx);
            }),
        ];
        self.chat_window_activation(window);
    }

    pub(super) fn chat_window_activation(&mut self, window: &Window) {
        self.extras.sidebar_chats.window_active = window.is_window_active();
        self.mark_current_reply_seen();
    }

    pub(super) fn mark_current_reply_seen(&mut self) {
        if self.chat.opening
            || self.chat.unavailable
            || !self.front_tab
            || !self.panel
            || self.chat.tab != PanelTab::Chat
            || self.chat.child.is_some()
            || !self.extras.sidebar_chats.window_active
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
        if list.is_unread(record) {
            list.seen.replies.insert(key, at);
            let _ = preferences::write(&path, &list.seen);
        }
        self.refresh_folder_activity();
    }

    pub(super) fn update_chat_order(&mut self, cx: &mut Context<Self>) {
        let list = &self.extras.sidebar_chats;
        let order = (list.pointer_inside || list.focus_inside).then(|| {
            self.ordered_chats()
                .into_iter()
                .map(|(row, _)| (row.folder.id.clone(), row.chat.id.clone()))
                .collect::<Vec<_>>()
        });
        if self.extras.sidebar_chats.held_order != order {
            self.extras.sidebar_chats.held_order = order;
            cx.notify();
        }
    }

    pub(super) fn ordered_chats(&self) -> Vec<(&SidebarChat, Option<Status>)> {
        let held: HashMap<_, _> = self
            .extras
            .sidebar_chats
            .held_order
            .as_deref()
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(index, (folder, chat))| ((folder.as_str(), chat.as_str()), index))
            .collect();
        let filter = self.extras.sidebar_chats.filter;
        let mut rows = self
            .extras
            .chats
            .iter()
            .filter(|row| filter.includes(row, self.folder.as_ref()))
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
                    let priority = |status| match status {
                        Some(Status::Archived) => 4,
                        Some(status) => status as u8,
                        None => 3,
                    };
                    priority(*sa).cmp(&priority(*sb))
                })
                .then_with(|| b.chat.updated_at.cmp(&a.chat.updated_at))
                .then_with(|| (&a.folder.id, &a.chat.id).cmp(&(&b.folder.id, &b.chat.id)))
        });
        rows
    }

    pub(super) fn set_sidebar_chats_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        let list = &mut self.extras.sidebar_chats;
        if list.filter != filter {
            list.filter = filter;
            list.held_order = None;
            self.update_chat_order(cx);
            cx.notify();
        }
    }

    fn chats_filter_button(&self, cx: &Context<Self>) -> MenuButton {
        let owner = cx.weak_entity();
        let filter = self.extras.sidebar_chats.filter;
        let folder = self
            .folder
            .as_ref()
            .map(|folder| format!("{} Chats", folder.name));
        MenuButton::popup(
            "sidebar-chats-filter",
            "Filter Chats",
            "Filter",
            self.focus.clone(),
            move |mut menu, _, _| {
                let set = |next: Filter| {
                    let owner = owner.clone();
                    move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                        let _ = owner.update(cx, |view, cx| {
                            view.set_sidebar_chats_filter(next, cx);
                            cx.emit(crate::tabs::TabEvent::ChatsFilter(next));
                        });
                    }
                };
                menu = menu.entry(
                    PopupMenuItem::new("All Chats")
                        .radio(!filter.folder_only)
                        .on_click(set(Filter {
                            folder_only: false,
                            ..filter
                        })),
                );
                if let Some(label) = &folder {
                    menu = menu.entry(
                        PopupMenuItem::new(label.clone())
                            .radio(filter.folder_only)
                            .on_click(set(Filter {
                                folder_only: true,
                                ..filter
                            })),
                    );
                }
                menu.separator().entry(
                    PopupMenuItem::new("Show Archived")
                        .checked(filter.show_archived)
                        .on_click(set(Filter {
                            show_archived: !filter.show_archived,
                            ..filter
                        })),
                )
            },
        )
    }

    pub(super) fn sidebar_chats_folded(&self) -> Option<bool> {
        let touring = self.tour.step.is_some();
        (!self.extras.chats.is_empty() || touring)
            .then_some(self.extras.sidebar_chats.folded && !touring)
    }

    pub(super) fn toggle_sidebar_chats(&mut self, cx: &mut Context<Self>) {
        let Some(folded) = self.sidebar_chats_folded() else {
            return;
        };
        let list = &mut self.extras.sidebar_chats;
        list.folded = !folded;
        if let Err(error) = preferences::write(&self.state.join(FOLDED), &list.folded) {
            self.operation_notice = Some(OperationNotice::Error(error.to_string()));
        }
        cx.notify();
    }

    pub(super) fn sidebar_chats(
        &self,
        frame_time: std::time::Instant,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let folded = self.sidebar_chats_folded()?;
        let mut motion = self.extras.sidebar_chats.disclosure.borrow_mut();
        let (opening, opacity) = motion.sample(!folded, window);
        let rows = self.ordered_chats();
        let attention = rows
            .iter()
            .filter(|(_, status)| matches!(status, Some(Status::Question | Status::NewReply)))
            .count();
        let fold_label = if folded && attention > 0 {
            format!("Show Chats, {attention} needing attention")
        } else if folded {
            "Show Chats".into()
        } else {
            "Hide Chats".into()
        };
        let chats = column()
            .id("sidebar-chats")
            .relative()
            .flex_shrink_0()
            .when_some(self.extras.sidebar_chats.focus.as_ref(), |chats, focus| {
                chats.track_focus(focus)
            })
            .on_hover(cx.listener(|v, hovered: &bool, _, cx| {
                v.extras.sidebar_chats.pointer_inside = *hovered;
                v.update_chat_order(cx);
            }))
            .child(
                row()
                    .justify_between()
                    .mx(px(9.))
                    .mt(px(20.))
                    .mb(px(5.))
                    .child(
                        Button::file_manager("fold-sidebar-chats")
                            .accessible_as(Role::Button, fold_label)
                            .compact()
                            .ghost()
                            .gap(px(4.))
                            .child(caption("Chats"))
                            .child(crate::motion::disclosure_chevron(opening))
                            .when(folded && attention > 0, |button| {
                                button.child(crate::motion::sidebar_chat_entrance(
                                    caption(attention.to_string()),
                                    "sidebar-chat-count",
                                    false,
                                ))
                            })
                            .on_click(cx.listener(|v, _, _, cx| v.toggle_sidebar_chats(cx))),
                    )
                    .child(
                        row()
                            .gap(px(3.))
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(self.chats_filter_button(cx))
                            .when(self.folder.is_some(), |actions| {
                                actions.child(
                                    Description::new("new-worker-chat", Role::Button, "New Chat")
                                        .press(
                                            button("new-chat", "New Chat", "plus", false),
                                            cx.listener(|v, _, w, cx| v.new_worker_message(w, cx)),
                                        ),
                                )
                            }),
                    ),
            );
        if folded {
            return Some(chats.children(motion.exit(opening, opacity)));
        }
        let limit = if self.extras.branches.show_all {
            usize::MAX
        } else {
            6
        };
        let has_more = rows.len() > 6;
        let mut height = 0.;
        let mut selected_row = None;
        let mut list = column().flex_none();
        for (record, status) in rows.into_iter().take(limit) {
            let top = height;
            height += 42.;
            let id = record.chat.id.clone();
            let folder = record.folder.clone();
            let key = reply_key(&folder.id, &id);
            let (dy, capture) = motion.row(&key, top, window);
            let (badge_paint, words_paint) = motion.marks(&key, status.map(Status::label), window);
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
            if selected {
                selected_row = Some((top, 42.));
            }
            let menu_owner = cx.weak_entity();
            let menu_folder = folder.clone();
            let menu_chat = record.chat.clone();
            let menu = move |menu: crate::menus::PopupMenu,
                             _: &mut Window,
                             _: &mut Context<crate::menus::PopupMenu>| {
                crate::chat_lifecycle::sidebar_menu(
                    menu,
                    menu_owner.clone(),
                    menu_folder.clone(),
                    menu_chat.clone(),
                )
            };
            let context_menu = menu.clone();
            let accessible_name = label.clone();
            let chat_row = row()
                .id(SharedString::from(key.clone()))
                .in_focus(|row| row.bg(rgb(ACTIVE)))
                .h(px(42.))
                .gap(px(8.))
                .px(px(10.))
                .rounded(px(6.))
                .control_feedback()
                .children(self.branch_toggle(&folder.id, &id, &record.chat.title, frame_time, cx))
                .child(
                    styled_glyph(true, true, self.extras.styles.get(&folder.id), 18.).when_some(
                        status.filter(|status| *status != Status::Archived),
                        |glyph, status| {
                            glyph.child(crate::motion::sidebar_chat_entrance(
                                div()
                                    .absolute()
                                    .bottom_0()
                                    .right_0()
                                    .rounded_full()
                                    .size(px(7.))
                                    .border_1()
                                    .border_color(rgb(SIDE))
                                    .bg(rgb(status.badge_color()))
                                    .when(!crate::appearance::reduce_motion(), |badge| {
                                        badge.capture_paint(badge_paint)
                                    }),
                                SharedString::from(format!("chat-badge-{key}-{}", status.label())),
                                true,
                            ))
                        },
                    ),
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
                                    meta.child(crate::motion::sidebar_chat_entrance(
                                        caption(format!("{} ·", status.label()))
                                            .text_color(rgb(status.color()))
                                            .when(!crate::appearance::reduce_motion(), |words| {
                                                words.capture_paint(words_paint)
                                            }),
                                        SharedString::from(format!(
                                            "chat-words-{key}-{}",
                                            status.label()
                                        )),
                                        false,
                                    ))
                                })
                                .child(caption(folder.name.clone()).truncate()),
                        ),
                )
                .child(
                    MenuButton::popup(
                        SharedString::from(format!("chat-actions-{key}")),
                        format!("Actions for {} in {}", record.chat.title, folder.name),
                        "…",
                        self.focus.clone(),
                        menu,
                    )
                    .file_manager(),
                )
                .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx));
            list = list.child(crate::motion::sidebar_chat_entrance(
                div()
                    .flex_none()
                    .when(!crate::appearance::reduce_motion(), |row| {
                        row.capture_paint(capture)
                    })
                    .paint_transform(gpui::PaintTransform::new(
                        1.,
                        gpui::point(px(0.), px(dy)),
                        gpui::point(0., 0.),
                    ))
                    .child(
                        Description::new(
                            SharedString::from(format!("chat-row-{key}")),
                            Role::Button,
                            accessible_name,
                        )
                        .properties(|node| node.set_selected(selected))
                        .press(
                            chat_row,
                            cx.listener(move |v, _, w, cx| {
                                v.visit_chat(folder.clone(), id.clone(), w, cx)
                            }),
                        )
                        .context_menu(
                            SharedString::from(format!("chat-context-{key}")),
                            context_menu,
                        ),
                    ),
                SharedString::from(format!("chat-row-in-{key}")),
                false,
            ));
            for branch in self.extras.branches.sidebar_rows(
                &record.folder.id,
                &record.chat.id,
                Some(frame_time),
            ) {
                let child = branch.child;
                let folder = record.folder.clone();
                let id = child.chat.clone();
                let selected = self.chat.child.as_ref().is_some_and(|current| {
                    current.folder == child.folder && current.chat == child.chat
                });
                if selected {
                    selected_row = Some((height, 37. * branch.fraction));
                }
                let label = format!("{}, {}", child.title, child.status);
                let key = SharedString::from(format!("child-chat-{}-{id}", folder.id));
                let content = row()
                    .id(SharedString::from(format!(
                        "child-row-{}-{}",
                        folder.id, id
                    )))
                    .pl(px(12. + 10. * branch.depth.min(3) as f32))
                    .pr(px(5.))
                    .gap(px(5.))
                    .min_h(px(37.))
                    .paint_transform(gpui::PaintTransform::new(
                        1.,
                        gpui::point(px(0.), px(dy)),
                        gpui::point(0., 0.),
                    ))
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
                    .when(branch.fraction < 1., |row| {
                        row.relative()
                            .top(px(-7. * (1. - branch.fraction)))
                            .opacity(branch.fraction)
                    });
                let content = if branch.interactive {
                    Description::new(key, Role::Button, label)
                        .properties(|node| node.set_selected(selected))
                        .press(
                            content,
                            cx.listener(move |v, _, w, cx| {
                                v.visit_chat(folder.clone(), id.clone(), w, cx)
                            }),
                        )
                        .into_any_element()
                } else {
                    content.into_any_element()
                };
                height += 37. * branch.fraction;
                list = list.child(if branch.fraction < 1. {
                    div()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .h(px(37. * branch.fraction))
                        .child(content)
                        .into_any_element()
                } else {
                    content.into_any_element()
                });
            }
        }
        let (list_height, marker) = motion.layout(height, selected_row, window);
        let list = div()
            .relative()
            .flex_none()
            .h(px(list_height))
            .overflow_hidden()
            .children(marker.map(|(top, row_height)| {
                div()
                    .absolute()
                    .top(px(top))
                    .left_0()
                    .right_0()
                    .h(px(row_height))
                    .rounded(px(7.))
                    .bg(rgb(selection_marker(true)))
            }))
            .child(list)
            .children(motion.row_exits(window));
        let mut body = column().flex_none().child(list);
        if has_more {
            body = body.child(
                Button::file_manager("more-sidebar-chats")
                    .accessible()
                    .ghost()
                    .compact()
                    .h(px(26.))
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
        if !crate::appearance::reduce_motion() {
            body = body.capture_paint(motion.capture());
        }
        Some(
            chats.child(
                div()
                    .flex_none()
                    .when(opening < 1. || opacity < 1., |slot| {
                        slot.h(px((list_height + if has_more { 26. } else { 0. }) * opening))
                            .overflow_hidden()
                            .opacity(opacity)
                    })
                    .child(body),
            ),
        )
    }
}
