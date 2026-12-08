use super::*;
use crate::menus::{PopupMenu, PopupMenuItem};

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
        let popup = PopupMenu::build(window, cx, |menu, window, cx| {
            let mut menu = menu.when_some(focus, PopupMenu::action_context);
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
            tab_menu_items(has_others, has_right)
                .into_iter()
                .fold(menu, |menu, item| {
                    let Some((command, label, enabled)) = item else {
                        return menu.separator();
                    };
                    let item = PopupMenuItem::new(label).disabled(!enabled);
                    if !enabled {
                        return menu.entry(item);
                    }
                    let owner = owner.clone();
                    menu.entry(item.on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |tabs, cx| {
                            let Some(index) = tabs.index_of(tab_id) else {
                                return;
                            };
                            match command {
                                TabMenuCommand::Close => tabs.close(index, w, cx),
                                TabMenuCommand::CloseOthers => {
                                    tabs.close_group(|i| i == index, 0, w, cx)
                                }
                                TabMenuCommand::CloseRight => {
                                    tabs.close_group(|i| i <= index, tabs.active.min(index), w, cx);
                                }
                                TabMenuCommand::Reopen => (),
                            }
                        });
                    }))
                })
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

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Serialize), serde(rename_all = "kebab-case"))]
enum TabMenuCommand {
    Close,
    CloseOthers,
    CloseRight,
    Reopen,
}

fn tab_menu_items(others: bool, right: bool) -> [Option<(TabMenuCommand, &'static str, bool)>; 5] {
    use TabMenuCommand::*;
    [
        Some((Close, "Close Tab", true)),
        Some((CloseOthers, "Close Other Tabs", others)),
        Some((CloseRight, "Close Tabs to the Right", right)),
        None,
        Some((Reopen, "Reopen Closed Tab", false)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Case {
        has_others: bool,
        has_right: bool,
        expected: Vec<Value>,
    }

    #[test]
    fn folder_tab_menu_matches_the_release_order_and_enablement() -> Result<(), serde_json::Error> {
        let cases: Vec<Case> = serde_json::from_str(include_str!(
            "../../../../benchmarks/native/product-parity/file-window/tab-menu-contract.json"
        ))?;
        for case in cases {
            let items: Vec<_> = tab_menu_items(case.has_others, case.has_right)
                .into_iter()
                .map(|item| match item {
                    Some((command, label, true)) => {
                        json!({"type":"item", "label":label, "command":command})
                    }
                    Some((command, label, false)) => {
                        json!({"type":"item", "label":label, "command":command, "enabled":false})
                    }
                    None => json!({"type":"separator"}),
                })
                .collect();
            assert_eq!(items, case.expected);
        }
        Ok(())
    }
}
