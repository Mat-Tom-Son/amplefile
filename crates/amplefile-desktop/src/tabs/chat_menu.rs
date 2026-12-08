use super::*;
use crate::menus::MenuItems;
use gpui_component::menu::{PopupMenu, PopupMenuItem};

impl FileTabs {
    pub(super) fn tab_context_menu(
        &self,
        tab_id: u64,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let owner = cx.weak_entity();
        move |mut menu, window, cx| {
            let Some(tabs) = owner.upgrade() else {
                return menu;
            };
            let tabs = tabs.read(cx);
            let Some(index) = tabs.index_of(tab_id) else {
                return menu;
            };
            let has_others = tabs.tabs.len() > 1;
            let has_right = index + 1 < tabs.tabs.len();
            if let Some((folder, chat, view)) = tabs.shown_chat(index, cx) {
                menu = crate::chat_lifecycle::tab_menu(menu, view, folder, chat, window, cx)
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
                                tabs.close_group(|i| i <= index, tabs.active.min(index), w, cx);
                            }
                        });
                    }),
            )
            .separator()
            .entry(PopupMenuItem::new("Reopen Closed Tab").disabled(true))
        }
    }

    fn shown_chat(
        &self,
        index: usize,
        cx: &App,
    ) -> Option<(
        ConnectedFolder,
        amplefile_core::ChatSummary,
        gpui::WeakEntity<FileManager>,
    )> {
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
        let summary = amplefile_core::chat_summary(&folder.root, chat).ok()?;
        Some((folder.clone(), summary, owner.downgrade()))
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
