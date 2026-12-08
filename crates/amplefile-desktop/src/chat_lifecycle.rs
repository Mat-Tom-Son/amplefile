use super::*;
use amplefile_core::ChatSummary;
use amplefile_host::{ChatEdit, FolderAct, HostClient, Surface};
use gpui::{WeakEntity, div};
use gpui_component::{
    button::ButtonVariant,
    input::{Input, InputState},
    menu::{PopupMenu, PopupMenuItem},
};

pub(super) fn menu(
    menu: PopupMenu,
    owner: WeakEntity<FileManager>,
    folder: ConnectedFolder,
    chat: ChatSummary,
    _: &mut Window,
    _: &mut Context<PopupMenu>,
) -> PopupMenu {
    let rename_view = owner.clone();
    let rename_folder = folder.id.clone();
    let rename_chat = chat.clone();
    menu.item(PopupMenuItem::new("Rename…").on_click(move |_, w, cx| {
        let value = rename_chat.title.clone();
        let input = cx.new(|cx| {
            let mut input =
                InputState::new(w, cx).validate(|text, _| text.encode_utf16().count() <= 80);
            input.set_value(value, w, cx);
            input
        });
        let view = rename_view.clone();
        let folder = rename_folder.clone();
        let chat = rename_chat.id.clone();
        let field = input.clone();
        crate::dialog::FileDialog::new("Rename Chat", move || {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child("Chat Title")
                .child(Input::new(&field))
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
    }))
    .item(PopupMenuItem::new("Delete…").on_click(move |_, w, cx| {
        let title = format!("Delete “{}”?", chat.title);
        let body = format!(
            "This Chat from {} goes to Recently Deleted, where you can restore it.",
            folder.name
        );
        let view = owner.clone();
        let scope = folder.id.clone();
        let chat = chat.id.clone();
        crate::dialog::FileDialog::new(title, move || body.clone())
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
    }))
}
impl FileManager {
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
                            if let Some(id) = removed {
                                let recovery = &result["recentlyDeleted"];
                                if recovery["sourceRemoval"].is_string() {
                                    v.operation_notice = Some(
                                        recovery["note"]
                                            .as_str()
                                            .unwrap_or("The original Chat was retained.")
                                            .to_owned(),
                                    );
                                } else {
                                    if v.chat.id == id
                                        && v.folder.as_ref().is_some_and(|f| f.id == folder)
                                    {
                                        v.show_folder_panel(v.chat.return_to_history, w, cx);
                                    }
                                    v.drafts.remove(&(folder, id));
                                }
                            }
                            v.read_sidebar_chats(true, cx);
                            v.refresh_chat_list(cx);
                        }
                        Err(e) => v.operation_notice = Some(e.to_string()),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}
