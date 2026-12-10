//! Actions pinned to the Connected Folder whose menu the person opened.
use super::*;
use crate::menus::{PopupMenu, PopupMenuItem};
use amplefile_host::{FolderAct, HostClient, Surface, folder_setup::Choice};
use gpui::WeakEntity;
use gpui_component::button::ButtonVariant;

pub fn menu(menu: PopupMenu, view: WeakEntity<FileManager>, folder: ConnectedFolder) -> PopupMenu {
    connected_menu(menu, view, folder, false)
}

pub(super) fn sidebar_menu(
    menu: PopupMenu,
    view: WeakEntity<FileManager>,
    folder: ConnectedFolder,
) -> PopupMenu {
    let menu = crate::commands::folder_navigation_menu(menu, &view, &folder.root);
    connected_menu(menu, view, folder, true)
}

fn connected_menu(
    menu: PopupMenu,
    view: WeakEntity<FileManager>,
    folder: ConnectedFolder,
    from_sidebar: bool,
) -> PopupMenu {
    let target = folder.clone();
    let owner = view.clone();
    let menu = menu.entry(PopupMenuItem::new("Customize Connected Folder").on_click(
        move |_, _, cx| {
            if let Some(view) = owner.upgrade() {
                crate::customize::open(target.clone(), view.read(cx).state.clone(), cx);
            }
        },
    ));
    let organizer = view.clone();
    let target = folder.clone();
    let mut menu = menu.entry(PopupMenuItem::new("Organize").on_click(move |_, w, cx| {
        let _ = organizer.update(cx, |v, cx| {
            v.folder_prompt(target.clone(), Choice::Organize, w, cx)
        });
    }));
    if from_sidebar {
        let owner = view.clone();
        let path = folder.root.clone();
        menu = menu.entry(
            PopupMenuItem::new("Open Terminal Here").on_click(move |_, w, cx| {
                let _ = owner.update(cx, |v, cx| v.terminal_here(path.clone(), w, cx));
            }),
        );
        #[cfg(target_os = "macos")]
        {
            let path = folder.root.clone();
            menu = menu.entry(
                PopupMenuItem::new("Show in Finder").on_click(move |_, _, cx| {
                    cx.reveal_path(&path);
                }),
            );
        }
    }
    let (item, confirm, body) = match folder.location.storage.as_str() {
        "linked" => (
            "Disconnect…",
            "Disconnect",
            "AmpleFile stops using this folder as a Connected Folder. The folder and its files stay where they are.",
        ),
        "managed" => (
            "Delete Connected Folder…",
            "Delete",
            "Its folder moves to Recently Deleted, where you can restore it.",
        ),
        _ => return menu,
    };
    menu.separator()
        .entry(PopupMenuItem::new(item).on_click(move |_, w, cx| {
            let view = view.clone();
            let folder = folder.clone();
            crate::dialog::FileDialog::message(format!("{confirm} {}?", folder.name), body)
                .confirm(confirm, ButtonVariant::Danger, move |_, cx| {
                    if let Some(owner) = view.upgrade() {
                        let state = owner.read(cx).state.clone();
                        remove(folder.clone(), state, view.clone(), cx);
                    }
                    true
                })
                .show(w, cx);
        }))
}

fn remove(folder: ConnectedFolder, state: PathBuf, owner: WeakEntity<FileManager>, cx: &mut App) {
    let linked = folder.location.storage == "linked";
    let act = if linked {
        FolderAct::UnregisterFolder
    } else {
        FolderAct::DeleteFolder
    };
    let scope = folder.id.clone();
    let work = cx.background_executor().spawn(async move {
        let receipt =
            HostClient::launch(&state)?.act(Uuid::new_v4(), &scope, act, Surface::MainWindow)?;
        let note = receipt["note"].as_str().map(str::to_owned);
        Ok::<_, std::io::Error>((amplefile_core::Registry::load(&state)?, note))
    });
    cx.spawn(async move |cx| {
        let result = work.await;
        let _ = cx.update(|cx| {
            let notice = match result {
                Ok((registry, note)) => {
                    crate::window_book::folder_removed(&folder, registry.folders(), cx);
                    OperationNotice::Notice(if linked {
                        format!(
                            "{} was removed. The folder is still on your computer.",
                            folder.name
                        )
                    } else {
                        match note {
                            Some(note) => {
                                format!("{} moved to Recently Deleted. {note}", folder.name)
                            }
                            None => format!("{} moved to Recently Deleted.", folder.name),
                        }
                    })
                }
                Err(error) => OperationNotice::Error(error.to_string()),
            };
            let _ = owner.update(cx, |v, cx| {
                v.chrome.operation_notice = Some(notice);
                cx.notify();
            });
        });
    })
    .detach();
}

impl FileManager {
    pub(crate) fn pick(&mut self, connect: bool, window: &mut Window, cx: &mut Context<Self>) {
        let title = if connect {
            "Connect Folder"
        } else {
            "Open Folder"
        };
        let label = if connect { "Connect" } else { "Open" };
        let prompt = folder_prompt::choose(&self.state, title, label, window, cx);
        cx.spawn_in(window, async move |this, window| match prompt.await {
            Ok(Some(path)) => {
                let _ = this.update_in(window, |this, w, cx| {
                    if connect {
                        this.connect_at(path, w, cx);
                    } else {
                        this.go(path, w, cx);
                    }
                });
            }
            Err(err) => {
                let _ = this.update(window, |this, cx| {
                    this.chrome.error = Some(err.to_string());
                    cx.notify()
                });
            }
            _ => {}
        })
        .detach();
    }
    pub(crate) fn connect(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.nav.special.is_some() || self.nav.folder.is_some() || self.nav.loading {
            return;
        }
        self.connect_at(self.nav.path.clone(), window, cx);
    }
    pub(crate) fn connect_at(&mut self, path: PathBuf, window: &Window, cx: &mut Context<Self>) {
        self.connect_at_in(path, None, window, cx);
    }

    pub(crate) fn connect_at_in(
        &mut self,
        path: PathBuf,
        container: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (state, revision) = (self.state.clone(), self.nav.load_revision);
        self.nav.loading = true;
        let read = cx.background_executor().spawn(async move {
            let client = amplefile_host::HostClient::launch(&state)?;
            let id = Uuid::new_v4();
            if let Some(container) = container {
                client.register_nested(id, container, &path)?;
            } else {
                client.register(id, &path, amplefile_host::Surface::MainWindow)?;
            }
            Ok::<_, std::io::Error>(path)
        });
        cx.spawn_in(window, async move |this, window| {
            let result = read.await;
            let _ = this.update_in(window, |this, window, cx| {
                if this.nav.load_revision != revision {
                    return;
                }
                match result {
                    Ok(path) if this.nav.path != path => this.go(path, window, cx),
                    Ok(_) => this.load(window, cx),
                    Err(err) => {
                        this.finish_location_load();
                        this.chrome.error = Some(err.to_string());
                        this.advance_tour_for_location(window, cx);
                        cx.notify()
                    }
                }
            });
        })
        .detach();
        cx.notify()
    }
}
