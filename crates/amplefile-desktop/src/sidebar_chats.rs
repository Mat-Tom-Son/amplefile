use super::*;
use crate::appearance::theme::Color;
use crate::menus::{ContextMenuExt, MenuButton, PopupMenuItem};
use crate::semantics::Description;
use crate::{
    appearance::rgb,
    chat::PanelTab,
    controls::{Button, ControlFeedback},
    folder_panel::SidebarChat,
    views::{ACTIVE, BLUE, MUTED, SIDE, column, icon, row, styled_glyph},
};
use accesskit::Role;
use amplefile_desktop::ui::{
    IconButton, IconButtonSize, NavRow, NavRowKind, SectionHeader, chat_heading_label, tokens,
};
use gpui::{Div, SharedString, Stateful, div};
use gpui_component::Disableable;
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

struct ChatRowInteraction {
    focus_scope: FocusHandle,
    hovered: bool,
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
                .nav
                .folder
                .as_ref()
                .is_some_and(|folder| folder.id == record.folder.id)
            && self.chat.id == record.chat.id;
        let branch = self
            .chat
            .branches
            .attention(&record.folder.id, &record.chat.id);
        if record.question
            || branch == Some(crate::child_chats::Attention::Question)
            || visible
                && self
                    .chat
                    .turns
                    .iter()
                    .any(|t| !t.status.is_terminal() && t.interaction.is_some())
        {
            Some(Status::Question)
        } else if self.sidebar.chats_list.is_unread(record) {
            Some(Status::NewReply)
        } else if record.working || branch.is_some() || visible && self.chat.running().is_some() {
            Some(Status::Working)
        } else {
            None
        }
    }

    pub(super) fn observe_chat_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        self.sidebar.chats_list.focus = Some(focus.clone());
        self.sidebar.chats_list._focus_events = vec![
            cx.on_focus_in(&focus, window, |v, _, cx| {
                v.sidebar.chats_list.focus_inside = true;
                v.update_chat_order(cx);
            }),
            cx.on_focus_out(&focus, window, |v, _, _, cx| {
                v.sidebar.chats_list.focus_inside = false;
                v.update_chat_order(cx);
            }),
        ];
        self.chat_window_activation(window);
    }

    pub(super) fn chat_window_activation(&mut self, window: &Window) {
        self.sidebar.chats_list.window_active = window.is_window_active();
        self.mark_current_reply_seen();
    }

    pub(super) fn mark_current_reply_seen(&mut self) {
        if self.chat.opening
            || self.chat.unavailable
            || !self.nav.front_tab
            || !self.inspector.visible
            || self.chat.tab != PanelTab::Chat
            || self.chat.child.is_some()
            || !self.sidebar.chats_list.window_active
        {
            return;
        }
        let Some(folder) = self.nav.folder.as_ref() else {
            return;
        };
        let Some(record) = self
            .sidebar
            .chats
            .iter()
            .find(|r| r.folder.id == folder.id && r.chat.id == self.chat.id)
        else {
            return;
        };
        let list = &mut self.sidebar.chats_list;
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
        let list = &self.sidebar.chats_list;
        let order = (list.pointer_inside || list.focus_inside).then(|| {
            self.ordered_chats()
                .into_iter()
                .map(|(row, _)| (row.folder.id.clone(), row.chat.id.clone()))
                .collect::<Vec<_>>()
        });
        if self.sidebar.chats_list.held_order != order {
            self.sidebar.chats_list.held_order = order;
            cx.notify();
        }
    }

    pub(super) fn ordered_chats(&self) -> Vec<(&SidebarChat, Option<Status>)> {
        let held: HashMap<_, _> = self
            .sidebar
            .chats_list
            .held_order
            .as_deref()
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(index, (folder, chat))| ((folder.as_str(), chat.as_str()), index))
            .collect();
        let filter = self.sidebar.chats_list.filter;
        let mut rows = self
            .sidebar
            .chats
            .iter()
            .filter(|row| filter.includes(row, self.nav.folder.as_ref()))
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
        let list = &mut self.sidebar.chats_list;
        if list.filter != filter {
            list.filter = filter;
            list.held_order = None;
            self.update_chat_order(cx);
            cx.notify();
        }
    }

    fn chats_filter_button(&self, cx: &Context<Self>) -> MenuButton {
        let owner = cx.weak_entity();
        let filter = self.sidebar.chats_list.filter;
        let folder = self
            .nav
            .folder
            .as_ref()
            .map(|folder| format!("{} Chats", folder.name));
        MenuButton::popup(
            "sidebar-chats-filter",
            "Filter Chats",
            "",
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
        .icon("options", IconButtonSize::ChatHeading)
    }

    pub(super) fn sidebar_chats_folded(&self) -> Option<bool> {
        let touring = self.chrome.tour.step.is_some();
        (!self.sidebar.chats.is_empty() || touring)
            .then_some(self.sidebar.chats_list.folded && !touring)
    }

    pub(super) fn toggle_sidebar_chats(&mut self, cx: &mut Context<Self>) {
        let Some(folded) = self.sidebar_chats_folded() else {
            return;
        };
        let list = &mut self.sidebar.chats_list;
        list.folded = !folded;
        if let Err(error) = preferences::write(&self.state.join(FOLDED), &list.folded) {
            self.chrome.operation_notice = Some(OperationNotice::Error(error.to_string()));
        }
        cx.notify();
    }

    pub(super) fn sidebar_chats(
        &self,
        frame_time: std::time::Instant,
        width: gpui::Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let folded = self.sidebar_chats_folded()?;
        let mut motion = self.sidebar.chats_list.disclosure.borrow_mut();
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
        let ui = crate::appearance::ui();
        let disclosure_focus = window
            .use_keyed_state("sidebar-chats-disclosure-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let new_chat = self.nav.folder.is_some().then(|| {
            Description::new("new-worker-chat", Role::Button, "New Chat")
                .reveal_in(&self.sidebar.focus_scroll())
                .press(
                    IconButton::new(ui, "new-chat", "New Chat", "plus")
                        .size(IconButtonSize::ChatHeading)
                        .build(),
                    cx.listener(|v, _, w, cx| v.new_worker_message(w, cx)),
                )
                .inset_focus()
        });
        let actions_inset = tokens::NAV_ACTION_INSET
            + if new_chat.is_some() {
                tokens::CHAT_HEADING_ACTION + tokens::SPACE_4
            } else {
                gpui::Pixels::ZERO
            };
        let chats = column()
            .id("sidebar-chats")
            .relative()
            .w(width)
            .flex_shrink_0()
            .when_some(self.sidebar.chats_list.focus.as_ref(), |chats, focus| {
                chats.track_focus(focus)
            })
            .on_hover(cx.listener(|v, hovered: &bool, _, cx| {
                v.sidebar.chats_list.pointer_inside = *hovered;
                v.update_chat_order(cx);
            }))
            .child(
                SectionHeader::disclosure(
                    ui,
                    Description::new("fold-sidebar-chats", Role::Button, fold_label)
                        .reveal_in(&self.sidebar.focus_scroll())
                        .focused_with(disclosure_focus.clone())
                        .properties(|node| node.set_expanded(!folded))
                        .press(
                            chat_heading_label(
                                ui,
                                crate::motion::disclosure_chevron(opening)
                                    .size(tokens::SPACE_12)
                                    .text_color(ui.palette.subtle),
                                (folded && attention > 0).then(|| {
                                    crate::motion::sidebar_chat_entrance(
                                        ui.metrics
                                            .text(div(), tokens::Text::Caption)
                                            .child(attention.to_string()),
                                        "sidebar-chat-count",
                                        false,
                                    )
                                }),
                            )
                            .id("fold-sidebar-chats")
                            .file_manager_feedback(None),
                            cx.listener(|v, _, _, cx| v.toggle_sidebar_chats(cx)),
                        )
                        .inset_focus(),
                    new_chat,
                )
                .id("sidebar-chats-heading")
                .group("sidebar-chats-heading")
                .relative()
                .on_drag(
                    crate::sidebar::layout::DraggedSidebarSection {
                        section: crate::sidebar::layout::SidebarSection::Chats,
                        owner: cx.entity_id(),
                        title: "Chats".into(),
                    },
                    {
                        let drag_source = cx.weak_entity();
                        move |dragged, _, _, cx| {
                            let _ = drag_source.update(cx, |this, _| {
                                this.sidebar.section_drop = None;
                                this.sidebar.item_drop = None;
                            });
                            cx.new(|_| dragged.clone())
                        }
                    },
                )
                .child(
                    NavRow::action(
                        self.chats_filter_button(cx)
                            .reveal_in("sidebar-chats-heading", disclosure_focus),
                        actions_inset,
                    )
                    .pt(tokens::SPACE_6),
                ),
            );
        if folded {
            return Some(chats.children(motion.exit(opening, opacity)));
        }
        let limit = if self.chat.branches.show_all {
            usize::MAX
        } else {
            6
        };
        let has_more = rows.len() > 6;
        let row_height = f32::from(ui.metrics.chat_row());
        let child_height = ui.metrics.chat_row();
        let mut height = 0.;
        let mut selected_row = None;
        let mut list = column().flex_none().w(width).min_w_0();
        for (record, status) in rows.into_iter().take(limit) {
            let top = height;
            height += row_height;
            let id = record.chat.id.clone();
            let folder = record.folder.clone();
            let key = reply_key(&folder.id, &id);
            let (dy, capture) = motion.row(&key, top, window);
            let dy = gpui::Pixels::from(dy);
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
                && self.nav.folder.as_ref().is_some_and(|f| f.id == folder.id)
                && self.chat.child.is_none();
            if selected {
                selected_row = Some((top, row_height));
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
            let row_focus = window
                .use_keyed_state(
                    SharedString::from(format!("sidebar-chat-focus-{key}")),
                    cx,
                    |_, cx| cx.focus_handle().tab_stop(true),
                )
                .read(cx)
                .clone();
            let interaction = window.use_keyed_state(
                SharedString::from(format!("sidebar-chat-action-layout-{key}")),
                cx,
                |_, cx| ChatRowInteraction {
                    focus_scope: cx.focus_handle().tab_stop(false),
                    hovered: false,
                },
            );
            let row_state = interaction.read(cx);
            let row_scope = row_state.focus_scope.clone();
            let reserve_action = row_state.hovered || row_scope.contains_focused(window, cx);
            let accessible_name = label.clone();
            let glyph = styled_glyph(
                true,
                true,
                self.sidebar.styles.get(&folder.id),
                f32::from(ui.metrics.sidebar_folder_icon()),
            )
            .when_some(
                status.filter(|status| *status != Status::Archived),
                |glyph, status| {
                    glyph.child(crate::motion::sidebar_chat_entrance(
                        div()
                            .absolute()
                            .bottom_0()
                            .right_0()
                            .rounded_full()
                            .size(tokens::SPACE_7)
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
            );
            let lines = column()
                .min_w_0()
                .gap(tokens::SPACE_1)
                .child(
                    ui.ellipsis(record.chat.title.clone(), tokens::Text::Body)
                        .when(selected, |label| {
                            label.font_weight(gpui::FontWeight::MEDIUM)
                        }),
                )
                .child(
                    row()
                        .min_w_0()
                        .gap(tokens::SPACE_3)
                        .when_some(status, |meta, status| {
                            meta.child(crate::motion::sidebar_chat_entrance(
                                ui.ellipsis(format!("{} ·", status.label()), tokens::Text::Caption)
                                    .flex_shrink_0()
                                    .text_color(rgb(status.color()))
                                    .when(!crate::appearance::reduce_motion(), |words| {
                                        words.capture_paint(words_paint)
                                    }),
                                SharedString::from(format!("chat-words-{key}-{}", status.label())),
                                false,
                            ))
                        })
                        .child(
                            ui.folder_label(
                                "folder-name",
                                folder.name.clone(),
                                tokens::Text::Caption,
                            )
                            .text_color(rgb(MUTED))
                            .flex_auto(),
                        ),
                );
            let chat_row = NavRow::render(
                ui,
                SharedString::from(key.clone()),
                NavRowKind::Chat { reserve_action },
                false,
                glyph,
                lines,
            )
            .in_focus(|row| row.bg(rgb(ACTIVE)))
            .tooltip(move |_, cx| crate::controls::tooltip(label.clone(), cx));
            let actions = MenuButton::popup(
                SharedString::from(format!("chat-actions-{key}")),
                format!("Actions for {} in {}", record.chat.title, folder.name),
                "",
                self.focus.clone(),
                menu,
            )
            .icon("more-16", IconButtonSize::ChatHeading)
            .reveal_in("sidebar-chat-row", row_focus.clone());
            let branch = self.branch_toggle(&folder.id, &id, &record.chat.title, frame_time, cx);
            list = list.child(crate::motion::sidebar_chat_entrance(
                div().flex_none().w(width).min_w_0().child(
                    div()
                        .id(SharedString::from(format!(
                            "sidebar-chat-action-hover-{key}"
                        )))
                        .group("sidebar-chat-row")
                        .track_focus(&row_scope)
                        .on_hover(move |hovered, _, cx| {
                            interaction.update(cx, |state, cx| {
                                if state.hovered != *hovered {
                                    state.hovered = *hovered;
                                    cx.notify();
                                }
                            });
                        })
                        .relative()
                        .flex_none()
                        .w(width)
                        .min_w_0()
                        .when(!crate::appearance::reduce_motion(), |row| {
                            row.capture_paint(capture)
                        })
                        .paint_transform(gpui::PaintTransform::new(
                            1.,
                            gpui::point(gpui::Pixels::ZERO, dy),
                            gpui::point(0., 0.),
                        ))
                        .child(
                            Description::new(
                                SharedString::from(format!("chat-row-{key}")),
                                Role::Button,
                                accessible_name,
                            )
                            .selectable_in(&self.sidebar.places_scroll, selected)
                            .focused_with(row_focus)
                            .press(
                                chat_row,
                                cx.listener(move |v, _, w, cx| {
                                    v.visit_chat(folder.clone(), id.clone(), w, cx)
                                }),
                            )
                            .inset_focus()
                            .context_menu(
                                SharedString::from(format!("chat-context-{key}")),
                                context_menu,
                            ),
                        )
                        .children(branch.map(|branch| NavRow::branch_caret(branch, 0)))
                        .child(NavRow::action(actions, tokens::NAV_ACTION_INSET)),
                ),
                SharedString::from(format!("chat-row-in-{key}")),
                false,
            ));
            for branch in self.chat.branches.sidebar_rows(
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
                    selected_row = Some((height, f32::from(child_height) * branch.fraction));
                }
                let label = format!("{}, {}", child.title, child.status);
                let key = SharedString::from(format!("child-chat-{}-{id}", folder.id));
                let content = NavRow::render(
                    ui,
                    SharedString::from(format!("child-row-{}-{}", folder.id, id)),
                    NavRowKind::ChildChat {
                        depth: branch.depth,
                    },
                    false,
                    icon("chat", f32::from(tokens::SMALL_ICON), BLUE),
                    column()
                        .min_w_0()
                        .gap(tokens::SPACE_1)
                        .child(ui.ellipsis(child.title.clone(), tokens::Text::Body))
                        .child(
                            ui.ellipsis(self.child_meta(child), tokens::Text::Caption)
                                .text_color(rgb(MUTED)),
                        ),
                );
                let content = if branch.interactive {
                    let visit_folder = folder.clone();
                    let visit_id = id.clone();
                    Description::new(key, Role::Button, label)
                        .selectable_in(&self.sidebar.places_scroll, selected)
                        .press(
                            content,
                            cx.listener(move |v, _, w, cx| {
                                v.visit_chat(visit_folder.clone(), visit_id.clone(), w, cx)
                            }),
                        )
                        .inset_focus()
                        .into_any_element()
                } else {
                    content.into_any_element()
                };
                let content = div()
                    .relative()
                    .w_full()
                    .paint_transform(gpui::PaintTransform::new(
                        1.,
                        gpui::point(gpui::Pixels::ZERO, dy),
                        gpui::point(0., 0.),
                    ))
                    .child(content)
                    .children(
                        self.branch_toggle(&folder.id, &id, &child.title, frame_time, cx)
                            .map(|button| {
                                NavRow::branch_caret(
                                    button.disabled(!branch.interactive),
                                    branch.depth,
                                )
                            }),
                    )
                    .when(branch.fraction < 1., |row| {
                        row.top(-tokens::SPACE_7 * (1. - branch.fraction))
                            .opacity(branch.fraction)
                    });
                height += f32::from(child_height) * branch.fraction;
                list = list.child(if branch.fraction < 1. {
                    div()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .h(child_height * branch.fraction)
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
            .w(width)
            .min_w_0()
            .h(gpui::Pixels::from(list_height))
            .overflow_hidden()
            .children(marker.map(|(top, row_height)| {
                div()
                    .absolute()
                    .top(gpui::Pixels::from(top))
                    .left_0()
                    .right_0()
                    .h(gpui::Pixels::from(row_height))
                    .rounded(tokens::RADIUS_CONTROL)
                    .bg(ui.palette.selected)
            }))
            .child(list)
            .children(motion.row_exits(window));
        let more_height = ui.metrics.settings_button();
        let mut body = column().flex_none().w(width).min_w_0().child(list);
        if has_more {
            body = body.child(
                Button::file_manager("more-sidebar-chats")
                    .accessible()
                    .ghost()
                    .compact()
                    .h(more_height)
                    .label(if self.chat.branches.show_all {
                        "Show Less"
                    } else {
                        "Show All"
                    })
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.chat.branches.show_all = !v.chat.branches.show_all;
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
                    .w(width)
                    .min_w_0()
                    .when(opening < 1. || opacity < 1., |slot| {
                        let body_height = gpui::Pixels::from(list_height)
                            + if has_more {
                                more_height
                            } else {
                                gpui::Pixels::ZERO
                            };
                        slot.h(body_height * opening)
                            .overflow_hidden()
                            .opacity(opacity)
                    })
                    .child(body),
            ),
        )
    }
}
