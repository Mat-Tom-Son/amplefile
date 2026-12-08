use super::*;
use crate::menus::MenuItems;
use gpui_component::menu::{PopupMenu, PopupMenuItem};

struct TabChat {
    folder: ConnectedFolder,
    id: String,
    owner: gpui::WeakEntity<FileManager>,
}

impl FileTabs {
    pub(super) fn open_tab_menu(
        &mut self,
        tab_id: u64,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(tab_id) else {
            return;
        };
        self.tab_menu = Default::default();
        let Some(chat) = self.shown_chat(index, cx) else {
            self.show_tab_menu(tab_id, position, None, window, cx);
            return;
        };
        let root = chat.folder.root.clone();
        let id = chat.id.clone();
        let read = cx
            .background_executor()
            .spawn(async move { amplefile_core::chat_summary(&root, &id).ok() });
        self.tab_menu.pending = Some(cx.spawn_in(window, async move |owner, cx| {
            let summary = read.await;
            let _ = owner.update_in(cx, |tabs, w, cx| {
                let Some(index) = tabs.index_of(tab_id) else {
                    return;
                };
                let detail = tabs
                    .shown_chat(index, cx)
                    .filter(|current| {
                        current.id == chat.id
                            && current.folder.id == chat.folder.id
                            && current.folder.root == chat.folder.root
                            && current.owner == chat.owner
                    })
                    .and(summary)
                    .map(|summary| (chat, summary));
                tabs.show_tab_menu(tab_id, position, detail, w, cx);
            });
        }));
        cx.notify();
    }

    fn show_tab_menu(
        &mut self,
        tab_id: u64,
        position: gpui::Point<gpui::Pixels>,
        chat: Option<(TabChat, amplefile_core::ChatSummary)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(tab_id) else {
            return;
        };
        let has_others = self.tabs.len() > 1;
        let has_right = index + 1 < self.tabs.len();
        let owner = cx.weak_entity();
        let focus = window.focused(cx);
        let popup = PopupMenu::build(window, cx, |menu, w, cx| {
            let menu = menu.when_some(focus.clone(), |menu, focus| menu.action_context(focus));
            crate::menus::describe(
                menu,
                "Context Menu",
                focus.clone(),
                focus,
                w,
                cx,
                |mut menu, window, cx| {
                    if let Some((chat, summary)) = chat {
                        menu = crate::chat_lifecycle::tab_menu(
                            menu,
                            chat.owner,
                            chat.folder,
                            summary,
                            window,
                            cx,
                        )
                        .separator();
                    }
                    let close = owner.clone();
                    let others = owner.clone();
                    let right = owner.clone();
                    menu.entry(PopupMenuItem::new("Close Tab").on_click(move |_, w, cx| {
                        let _ = close.update(cx, |tabs, cx| {
                            if let Some(index) = tabs.index_of(tab_id) {
                                tabs.close(index, w, cx);
                            }
                        });
                    }))
                    .entry(
                        PopupMenuItem::new("Close Other Tabs")
                            .disabled(!has_others)
                            .on_click(move |_, w, cx| {
                                let _ = others.update(cx, |tabs, cx| {
                                    if let Some(index) = tabs.index_of(tab_id) {
                                        tabs.close_group(|i| i == index, 0, w, cx);
                                    }
                                });
                            }),
                    )
                    .entry(
                        PopupMenuItem::new("Close Tabs to the Right")
                            .disabled(!has_right)
                            .on_click(move |_, w, cx| {
                                let _ = right.update(cx, |tabs, cx| {
                                    if let Some(index) = tabs.index_of(tab_id) {
                                        tabs.close_group(
                                            |i| i <= index,
                                            tabs.active.min(index),
                                            w,
                                            cx,
                                        );
                                    }
                                });
                            }),
                    )
                    .separator()
                    .entry(PopupMenuItem::new("Reopen Closed Tab").disabled(true))
                },
            )
        });
        self.tab_menu
            .show(position, popup, window, cx, |tabs| &mut tabs.tab_menu);
    }

    fn shown_chat(&self, index: usize, cx: &App) -> Option<TabChat> {
        let tab = self.tabs.get(index)?;
        let active = self.tabs[self.active].view.as_ref()?;
        let owner = tab.view.as_ref().unwrap_or(active);
        let (folder, chat) = if let Some(view) = &tab.view {
            let view = view.read(cx);
            let folder = view
                .folder
                .as_ref()
                .filter(|_| view.panel && view.chat.tab == chat::PanelTab::Chat)?;
            (folder, view.chat.id.as_str())
        } else {
            let (folder, chat) = tab
                .saved
                .view
                .chat
                .as_ref()
                .filter(|_| tab.saved.view.panel != Some(false))?;
            let folder = active
                .read(cx)
                .folders
                .iter()
                .find(|item| item.id == *folder)?;
            (folder, chat.as_str())
        };
        Some(TabChat {
            folder: folder.clone(),
            id: chat.to_owned(),
            owner: owner.downgrade(),
        })
    }

    fn close_group(
        &mut self,
        keep: impl Fn(usize) -> bool,
        next: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut index = 0;
        self.tabs.retain(|tab| {
            let keep = keep(index);
            index += 1;
            if !keep && let Some(view) = &tab.view {
                view.read(cx).flush_chat_draft(cx);
            }
            keep
        });
        self.activate(next, window, cx);
    }
}
