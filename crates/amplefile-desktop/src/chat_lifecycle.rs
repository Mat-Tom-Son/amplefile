use super::*;
use crate::appearance::theme::Color;
use crate::controls::Button;
use crate::menus::{PopupMenu, PopupMenuItem};
use amplefile_core::ChatSummary;
use amplefile_desktop::ui::tokens::*;
use amplefile_host::{ChatEdit, ConversationAct, FolderAct, HostClient, Surface};
use gpui::{Div, WeakEntity, div};
use gpui_component::{
    button::ButtonVariant,
    input::{Input, InputState},
};

fn edit_item(
    item: PopupMenuItem,
    owner: WeakEntity<FileManager>,
    folder: String,
    edit: impl Fn() -> ChatEdit + 'static,
) -> PopupMenuItem {
    item.on_click(move |_, w, cx| {
        let _ = owner.update(cx, |v, cx| {
            v.apply_chat_edit(folder.clone(), edit(), w.window_handle(), cx);
        });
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
                .gap(SPACE_6)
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
        .entry(archive_item(owner.clone(), &folder, &chat))
        .entry(delete_item("Delete…", owner, folder, chat.id))
}

pub(super) fn tab_menu(
    menu: PopupMenu,
    owner: WeakEntity<FileManager>,
    folder: ConnectedFolder,
    chat: ChatSummary,
) -> PopupMenu {
    let id = chat.id.clone();
    let scope = folder.id.clone();
    let copy_view = owner.clone();
    let menu = menu
        .entry(rename_item(owner.clone(), &folder, &chat))
        .entry(PopupMenuItem::new("Make a Copy").on_click(move |_, w, cx| {
            let _ = copy_view.update(cx, |v, cx| v.copy_chat(scope.clone(), id.clone(), w, cx));
        }))
        .separator();

    menu.entry(archive_item(owner.clone(), &folder, &chat))
        .entry(delete_item("Delete Chat", owner, folder, chat.id))
}

fn archive_item(
    owner: WeakEntity<FileManager>,
    folder: &ConnectedFolder,
    chat: &ChatSummary,
) -> PopupMenuItem {
    let id = chat.id.clone();
    let scope = folder.id.clone();
    if chat.archived_at.is_some() {
        edit_item(
            PopupMenuItem::new("Restore to Active"),
            owner,
            scope,
            move || ChatEdit::Resume(id.clone()),
        )
    } else {
        edit_item(PopupMenuItem::new("Archive"), owner, scope, move || {
            ChatEdit::Archive(id.clone())
        })
    }
}

fn delete_item(
    label: &'static str,
    owner: WeakEntity<FileManager>,
    folder: ConnectedFolder,
    chat: String,
) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(move |_, w, cx| {
        let folder = folder.clone();
        let chat = chat.clone();
        let _ = owner.update(cx, |view, cx| view.confirm_chat_delete(folder, chat, w, cx));
    })
}
impl FileManager {
    fn confirm_chat_delete(
        &self,
        folder: ConnectedFolder,
        chat: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = folder.root;
        let id = chat.clone();
        // A completed Rename can reach the transcript before the menus refresh.
        let read = cx
            .background_executor()
            .spawn(async move { amplefile_core::chat_summary(&root, &id) });
        cx.spawn_in(window, async move |owner, cx| {
            let summary = read.await;
            let _ = owner.update_in(cx, |view, w, cx| {
                let summary = match summary {
                    Ok(summary) => summary,
                    Err(error) => {
                        view.chrome.operation_notice =
                            Some(OperationNotice::Error(error.to_string()));
                        cx.notify();
                        return;
                    }
                };
                let title = format!("Delete “{}”?", summary.title);
                let body = format!(
                    "This Chat from {} goes to Recently Deleted, where you can restore it.",
                    folder.name
                );
                let owner = cx.weak_entity();
                crate::dialog::FileDialog::message(title, body)
                    .confirm("Delete", ButtonVariant::Danger, move |w, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            view.apply_chat_edit(
                                folder.id.clone(),
                                ChatEdit::Delete(chat.clone()),
                                w.window_handle(),
                                cx,
                            );
                        });
                        true
                    })
                    .show(w, cx);
            });
        })
        .detach();
    }

    pub(super) fn chat_archived(&self) -> bool {
        if self.agent || self.chat.tab != crate::chat::PanelTab::Chat {
            return false;
        }
        self.chat
            .chats
            .iter()
            .find(|chat| chat.id == self.chat.id)
            .map_or_else(
                || {
                    self.chat.messages.iter().rev().find_map(|message| {
                        (message.kind.as_deref() == Some("conversation_lifecycle"))
                            .then(|| message.details["lifecycle"]["archived"].as_bool())
                            .flatten()
                    }) == Some(true)
                },
                |chat| chat.archived_at.is_some(),
            )
    }

    pub(super) fn lifecycle_banner(&self, cx: &Context<Self>) -> Option<Div> {
        if !self.chat_archived() {
            return None;
        }
        let folder = self.nav.folder.as_ref()?.id.clone();
        let chat = self.chat.id.clone();
        Some(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(SPACE_8)
                .mx(SPACE_10)
                .mb(SPACE_10)
                .p(SPACE_10)
                .rounded(RADIUS_SOFT)
                .bg(crate::appearance::rgb(Color::Button))
                .child(
                    gpui::svg()
                        .path("chat-archive")
                        .size(SPACE_16)
                        .text_color(crate::appearance::rgb(Color::Text)),
                )
                .child(
                    div()
                        .flex_1()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(
                            crate::semantics::Description::new(
                                "archived-chat-label",
                                accesskit::Role::Paragraph,
                                "This Chat is archived",
                            )
                            .wrap(div().child("This Chat is archived")),
                        ),
                )
                .child(
                    Button::new("resume-chat")
                        .accessible()
                        .label("Restore")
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
                            && v.nav.folder.as_ref().is_some_and(|f| f.id == folder)
                        {
                            if v.nav.front_tab {
                                v.open_chat(id.into(), w, cx);
                            } else {
                                v.restore_chat(id.into(), w, cx);
                            }
                        }
                    }
                    Err(e) => {
                        v.chrome.operation_notice = Some(OperationNotice::Error(e.to_string()))
                    }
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
                            if v.nav.folder.as_ref().is_some_and(|f| f.id == folder)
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
                                    v.chrome.operation_notice = Some(OperationNotice::Error(
                                        recovery["note"]
                                            .as_str()
                                            .unwrap_or("The original Chat was retained.")
                                            .to_owned(),
                                    ));
                                } else {
                                    if v.chat.id == id
                                        && v.nav.folder.as_ref().is_some_and(|f| f.id == folder)
                                    {
                                        v.show_folder_panel(v.chat.return_to_history, w, cx);
                                    }
                                    let key = (folder, id);
                                    v.chat.drafts.by_chat.remove(&key);
                                    if let Err(error) =
                                        crate::chat_drafts::write(&v.state, &key, None)
                                    {
                                        v.chrome.operation_notice = Some(OperationNotice::Error(
                                            format!("Could not remove the Chat draft: {error}"),
                                        ));
                                    }
                                }
                            }
                            v.read_sidebar_chats(true, cx);
                            v.refresh_chat_list(cx);
                        }
                        Err(e) => {
                            v.chrome.operation_notice = Some(OperationNotice::Error(e.to_string()))
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}
