use super::*;
use crate::appearance::theme::Color;
use crate::controls::Button;
use crate::menus::{PopupMenu, PopupMenuItem};
use amplefile_core::{ChatLifecycle as Lifecycle, ChatSummary};
use amplefile_host::{ChatEdit, ConversationAct, FolderAct, HostClient, Surface};
use chrono::{DateTime, Local, TimeDelta, TimeZone, Utc};
use gpui::{Div, WeakEntity, div};
use gpui_component::{
    button::ButtonVariant,
    input::{Input, InputState},
};

#[derive(Clone, Copy)]
enum Snooze {
    Hour,
    Tomorrow,
}

impl Snooze {
    fn label(self) -> &'static str {
        match self {
            Self::Hour => "In 1 hour",
            Self::Tomorrow => "Tomorrow",
        }
    }

    fn until(self, now: DateTime<Local>) -> Option<DateTime<Local>> {
        match self {
            Self::Hour => now.checked_add_signed(TimeDelta::hours(1)),
            Self::Tomorrow => {
                let morning = now.date_naive().succ_opt()?.and_hms_opt(9, 0, 0)?;
                Local.from_local_datetime(&morning).earliest()
            }
        }
    }
}

fn edit_item(
    item: PopupMenuItem,
    owner: WeakEntity<FileManager>,
    folder: String,
    edit: impl Fn() -> Option<ChatEdit> + 'static,
) -> PopupMenuItem {
    item.on_click(move |_, w, cx| {
        if let Some(edit) = edit() {
            let _ = owner.update(cx, |v, cx| {
                v.apply_chat_edit(folder.clone(), edit, w.window_handle(), cx);
            });
        }
    })
}

#[derive(gpui::IntoElement)]
struct ChatTitle(gpui::Entity<InputState>);

impl gpui::RenderOnce for ChatTitle {
    fn render(self, _: &mut gpui::Window, cx: &mut gpui::App) -> impl gpui::IntoElement {
        crate::semantics::input("chat-title", "Chat Title", &self.0, cx, Input::new(&self.0))
    }
}

fn rename_item(
    owner: WeakEntity<FileManager>,
    folder: &ConnectedFolder,
    chat: &ChatSummary,
) -> PopupMenuItem {
    let rename_view = owner.clone();
    let rename_folder = folder.id.clone();
    let (id, title) = (chat.id.clone(), chat.title.clone());
    PopupMenuItem::new("Rename…").on_click(move |_, w, cx| {
        let value = title.clone();
        let input = cx.new(|cx| {
            let mut input =
                InputState::new(w, cx).validate(|text, _| text.encode_utf16().count() <= 80);
            input.set_value(value, w, cx);
            input
        });
        let view = rename_view.clone();
        let folder = rename_folder.clone();
        let chat = id.clone();
        let field = input.clone();
        crate::dialog::FileDialog::new("Rename Chat", move || {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child("Chat Title")
                .child(ChatTitle(field.clone()))
        })
        .select_input(input.clone())
        .confirm("Rename", ButtonVariant::Primary, move |w, cx| {
            let title = input.read(cx).value().trim().to_owned();
            if title.is_empty() {
                return false;
            }
            let _ = view.update(cx, |v, cx| {
                v.apply_chat_edit(
                    folder.clone(),
                    ChatEdit::Rename {
                        chat: chat.clone(),
                        title,
                    },
                    w.window_handle(),
                    cx,
                )
            });
            true
        })
        .show(w, cx);
    })
}

pub(super) fn sidebar_menu(
    menu: PopupMenu,
    owner: WeakEntity<FileManager>,
    folder: ConnectedFolder,
    chat: ChatSummary,
) -> PopupMenu {
    menu.entry(rename_item(owner.clone(), &folder, &chat))
        .entry(delete_item("Delete…", owner, folder, chat))
}

pub(super) fn tab_menu(
    menu: PopupMenu,
    owner: WeakEntity<FileManager>,
    folder: ConnectedFolder,
    chat: ChatSummary,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let id = chat.id.clone();
    let scope = folder.id.clone();
    let copy_view = owner.clone();
    let mut menu = menu
        .entry(rename_item(owner.clone(), &folder, &chat))
        .entry(PopupMenuItem::new("Make a Copy").on_click(move |_, w, cx| {
            let _ = copy_view.update(cx, |v, cx| v.copy_chat(scope.clone(), id.clone(), w, cx));
        }))
        .separator();

    let id = chat.id.clone();
    let scope = folder.id.clone();
    let lifecycle = chat.lifecycle(Utc::now());
    match lifecycle {
        Lifecycle::Active => {
            let view = owner.clone();
            let folder_id = scope.clone();
            let chat_id = id.clone();
            menu = menu.submenu("Snooze", window, cx, move |mut menu, _, _| {
                for preset in [Snooze::Hour, Snooze::Tomorrow] {
                    let Some(until) = preset.until(Local::now()) else {
                        continue;
                    };
                    let time = until.format("%-I:%M %p").to_string();
                    let preset_item = PopupMenuItem::new(preset.label()).content(move |_, _| {
                        div()
                            .flex()
                            .flex_col()
                            .py(px(3.))
                            .child(preset.label())
                            .child(crate::views::caption(time.clone()))
                    });
                    let chat = chat_id.clone();
                    menu = menu.entry(edit_item(
                        preset_item,
                        view.clone(),
                        folder_id.clone(),
                        move || {
                            Some(ChatEdit::Snooze {
                                chat: chat.clone(),
                                until: preset.until(Local::now())?.to_rfc3339(),
                            })
                        },
                    ));
                }
                menu
            });
        }
        Lifecycle::Snoozed => {
            let chat = id.clone();
            menu = menu.entry(edit_item(
                PopupMenuItem::new("Resume Now"),
                owner.clone(),
                scope.clone(),
                move || Some(ChatEdit::Resume(chat.clone())),
            ));
        }
        Lifecycle::Archived => {}
    }
    menu = if lifecycle == Lifecycle::Archived {
        menu.entry(edit_item(
            PopupMenuItem::new("Restore to Active"),
            owner.clone(),
            scope,
            move || Some(ChatEdit::Resume(id.clone())),
        ))
    } else {
        menu.entry(edit_item(
            PopupMenuItem::new("Archive"),
            owner.clone(),
            scope,
            move || Some(ChatEdit::Archive(id.clone())),
        ))
    };
    menu.entry(delete_item("Delete Chat", owner, folder, chat))
}

fn delete_item(
    label: &'static str,
    owner: WeakEntity<FileManager>,
    folder: ConnectedFolder,
    chat: ChatSummary,
) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(move |_, w, cx| {
        let title = format!("Delete “{}”?", chat.title);
        let body = format!(
            "This Chat from {} goes to Recently Deleted, where you can restore it.",
            folder.name
        );
        let view = owner.clone();
        let scope = folder.id.clone();
        let chat = chat.id.clone();
        crate::dialog::FileDialog::message(title, body)
            .confirm("Delete", ButtonVariant::Danger, move |w, cx| {
                let _ = view.update(cx, |v, cx| {
                    v.apply_chat_edit(
                        scope.clone(),
                        ChatEdit::Delete(chat.clone()),
                        w.window_handle(),
                        cx,
                    )
                });
                true
            })
            .show(w, cx);
    })
}
impl FileManager {
    pub(super) fn chat_lifecycle(&self) -> Lifecycle {
        if self.agent || self.chat.tab != crate::chat::PanelTab::Chat {
            return Lifecycle::Active;
        }
        self.chat
            .chats
            .iter()
            .find(|chat| chat.id == self.chat.id)
            .map_or(Lifecycle::Active, |chat| chat.lifecycle(Utc::now()))
    }

    pub(super) fn lifecycle_banner(&self, cx: &Context<Self>) -> Option<Div> {
        let (label, action, icon) = match self.chat_lifecycle() {
            Lifecycle::Active => return None,
            Lifecycle::Archived => ("This Chat is archived", "Restore", "chat-archive"),
            Lifecycle::Snoozed => ("This Chat is snoozed", "Resume Now", "chat-clock"),
        };
        let folder = self.folder.as_ref()?.id.clone();
        let chat = self.chat.id.clone();
        Some(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.))
                .mx(px(10.))
                .mb(px(10.))
                .p(px(10.))
                .rounded(px(8.))
                .bg(crate::appearance::rgb(Color::Button))
                .child(
                    gpui::svg()
                        .path(icon)
                        .size(px(16.))
                        .text_color(crate::appearance::rgb(Color::Text)),
                )
                .child(
                    div()
                        .flex_1()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(label),
                )
                .child(
                    Button::new("resume-chat")
                        .label(action)
                        .compact()
                        .on_click(cx.listener(move |v, _, w, cx| {
                            v.apply_chat_edit(
                                folder.clone(),
                                ChatEdit::Resume(chat.clone()),
                                w.window_handle(),
                                cx,
                            );
                        })),
                ),
        )
    }

    fn copy_chat(&mut self, folder: String, chat: String, window: &Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let scope = folder.clone();
        let work = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.conversation(
                Uuid::new_v4(),
                Some(&scope),
                ConversationAct::Copy {
                    chat,
                    title: None,
                    prompt: None,
                    caller: None,
                    agent_parent: None,
                },
                Surface::MainWindow,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |v, w, cx| {
                match result {
                    Ok(result) => {
                        v.read_sidebar_chats(true, cx);
                        if let Some(id) = result["conversation"]["id"].as_str()
                            && v.folder.as_ref().is_some_and(|f| f.id == folder)
                        {
                            if v.front_tab {
                                v.open_chat(id.into(), w, cx);
                            } else {
                                v.restore_chat(id.into(), w, cx);
                            }
                        }
                    }
                    Err(e) => v.operation_notice = Some(OperationNotice::Error(e.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_chat_edit(
        &mut self,
        folder: String,
        edit: ChatEdit,
        window: gpui::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.clone();
        let removed = match &edit {
            ChatEdit::Delete(id) => Some(id.clone()),
            _ => None,
        };
        let scope = folder.clone();
        let run = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.act(
                Uuid::new_v4(),
                &scope,
                FolderAct::ChatEdit(edit),
                Surface::MainWindow,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = run.await;
            let _ = window.update(cx, |_, w, cx| {
                let _ = this.update(cx, |v, cx| {
                    match result {
                        Ok(result) => {
                            if v.folder.as_ref().is_some_and(|f| f.id == folder)
                                && let Ok(summary) = serde_json::from_value::<ChatSummary>(
                                    result["conversation"].clone(),
                                )
                                && let Some(chat) =
                                    v.chat.chats.iter_mut().find(|c| c.id == summary.id)
                            {
                                *chat = summary;
                            }
                            if let Some(id) = removed {
                                let recovery = &result["recentlyDeleted"];
                                if recovery["sourceRemoval"].is_string() {
                                    v.operation_notice = Some(OperationNotice::Error(
                                        recovery["note"]
                                            .as_str()
                                            .unwrap_or("The original Chat was retained.")
                                            .to_owned(),
                                    ));
                                } else {
                                    if v.chat.id == id
                                        && v.folder.as_ref().is_some_and(|f| f.id == folder)
                                    {
                                        v.show_folder_panel(v.chat.return_to_history, w, cx);
                                    }
                                    let key = (folder, id);
                                    v.drafts.remove(&key);
                                    if let Err(error) =
                                        crate::chat_drafts::write(&v.state, &key, None)
                                    {
                                        v.operation_notice = Some(OperationNotice::Error(format!(
                                            "Could not remove the Chat draft: {error}"
                                        )));
                                    }
                                }
                            }
                            v.read_sidebar_chats(true, cx);
                            v.refresh_chat_list(cx);
                        }
                        Err(e) => v.operation_notice = Some(OperationNotice::Error(e.to_string())),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}
