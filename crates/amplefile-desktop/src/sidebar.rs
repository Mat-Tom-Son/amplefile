//! The file window’s places, Drives, and Chats.
use super::*;
mod folder_tree;
use crate::appearance::rgb;
use crate::controls::{Button, ControlFeedback};
use crate::views::{
    BLUE, MUTED, column, icon, row, selection_marker, styled_glyph, with_separator,
};
pub(super) use folder_tree::FolderTree;
use gpui::{ClickEvent, Div, FontWeight, MouseButton, Stateful, WeakEntity, div};
use gpui_component::{
    Placement,
    menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
    tooltip::Tooltip,
};
use std::io;

pub(super) const ADD_STANDARD_FOLDER: &str = "Add a Folder to the Sidebar";

#[derive(Default)]
pub(super) struct AddedFolders(Vec<PathBuf>);

impl gpui::Global for AddedFolders {}

impl AddedFolders {
    fn file(state: &Path) -> PathBuf {
        state.join("native-window/sidebar-folders.json")
    }

    fn load(state: &Path) -> io::Result<Self> {
        let paths: Option<Vec<PathBuf>> = preferences::read(&Self::file(state))?;
        Ok(Self(paths.unwrap_or_default()))
    }

    pub(super) fn observe(state: &Path, cx: &mut Context<FileManager>) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::load(state).unwrap_or_default());
        }
        cx.observe_global::<Self>(|_, cx| cx.notify()).detach();
    }

    fn add(&self, state: &Path, path: PathBuf) -> io::Result<Option<Self>> {
        if self.0.contains(&path) {
            return Ok(None);
        }
        // Re-read the file to avoid replacing saved places after a read error.
        let mut next = Self::load(state)?;
        if next.0.contains(&path) {
            return Ok(Some(next));
        }
        next.0.push(path);
        preferences::write(&Self::file(state), &next.0)?;
        Ok(Some(next))
    }

    fn remove(state: &Path, path: &Path) -> io::Result<Self> {
        let mut next = Self::load(state)?;
        next.0.retain(|saved| saved != path);
        preferences::write(&Self::file(state), &next.0)?;
        Ok(next)
    }
}

fn section(label: &'static str) -> Div {
    div()
        .mt(px(20.))
        .mb(px(5.))
        .mx(px(9.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(MUTED))
        .child(label)
}
impl FileManager {
    pub(super) fn observe_sidebar(&mut self, cx: &mut Context<Self>) {
        AddedFolders::observe(&self.state, cx);
        folder_tree::ExpandedFolders::observe(&self.state, cx);
    }

    pub(super) fn added_places<'a>(cx: &'a App) -> impl Iterator<Item = &'a PathBuf> {
        cx.global::<AddedFolders>()
            .0
            .iter()
            .filter(|path| path.is_absolute())
    }

    pub(super) fn pick_sidebar_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, window| {
            let result = match prompt.await {
                Ok(Ok(Some(paths))) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    background
                        .spawn(async move {
                            let path = std::fs::canonicalize(path)?;
                            if path.is_dir() {
                                Ok(path)
                            } else {
                                Err(io::Error::other("Choose a folder."))
                            }
                        })
                        .await
                }
                Ok(Err(error)) => Err(io::Error::other(error)),
                _ => return,
            };
            let _ = this.update_in(window, |this, window, cx| {
                if let Err(error) = result.and_then(|path| {
                    if !this.standard.iter().any(|(root, _, _)| root == &path)
                        && let Some(places) =
                            cx.global::<AddedFolders>().add(&this.state, path.clone())?
                    {
                        cx.set_global(places);
                    }
                    this.go(path, window, cx);
                    Ok(())
                }) {
                    this.error = Some(error.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn remove_sidebar_folder(&mut self, path: &Path, w: &mut Window, cx: &mut Context<Self>) {
        match AddedFolders::remove(&self.state, path) {
            Ok(next) => {
                cx.set_global(next);
                let removed = path.to_owned();
                let registrations = self.folders.clone();
                let owner = cx.weak_entity();
                let notice = format!(
                    "{} was removed from the sidebar. The folder is still on your computer.",
                    places::folder_name(path),
                );
                w.defer(cx, move |w, cx| {
                    crate::window_book::sidebar_folder_removed(&removed, &registrations, cx);
                    if let Ok(tabs) = gpui_component::Root::read(w, cx)
                        .view()
                        .clone()
                        .downcast::<tabs::FileTabs>()
                        && let Some(front) = tabs.read(cx).front_view()
                    {
                        front.update(cx, |view, cx| {
                            view.operation_notice = Some(notice);
                            cx.notify();
                        });
                    } else {
                        let _ = owner.update(cx, |view, cx| {
                            view.operation_notice = Some(notice);
                            cx.notify();
                        });
                    }
                });
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }

    fn place(
        &self,
        id: usize,
        path: PathBuf,
        label: String,
        glyph_name: &'static str,
        connected: bool,
        added: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let active = self.special.is_none()
            && if connected {
                self.folder
                    .as_ref()
                    .is_some_and(|folder| folder.root == path)
            } else {
                self.path == path
            };
        let target = path.clone();
        let drop_target = path.clone();
        let view = cx.weak_entity();
        let place = row()
            .id(("place", id))
            .relative()
            .h(px(29.))
            .w_full()
            .gap(px(9.))
            .px(px(12.))
            .rounded(px(6.))
            .filled_feedback(rgb(selection_marker(active)))
            .when(connected, |d| {
                d.child(styled_glyph(
                    true,
                    true,
                    self.folders
                        .iter()
                        .find(|f| f.root == target)
                        .and_then(|f| self.extras.styles.get(&f.id)),
                    18.,
                ))
            })
            .when(!connected, |d| d.child(icon(glyph_name, 17., BLUE)))
            .when(!connected && glyph_name == "documents", |d| {
                d.children(self.tour.mark(tour::Step::Make, cx))
            })
            .when(connected && active, |d| {
                d.children(self.tour.mark(tour::Step::Storage, cx))
            })
            .child(div().min_w_0().truncate().child(label));
        let place = sidebar_navigation(
            place,
            Location::Folder(path.clone()),
            move |this, w, cx| {
                if connected {
                    let parent = this
                        .sidebar_folders(cx)
                        .find(|item| item.folder.root == path && item.parent)
                        .map(|item| (item.folder.id.clone(), item.open));
                    if let Some((id, open)) = parent {
                        let at_top = this.special.is_none() && this.path == path;
                        this.expand_sidebar_folder(&id, !(at_top && open), cx);
                    }
                }
                this.go(path.clone(), w, cx);
            },
            cx,
        );
        let context = self
            .folders
            .iter()
            .find(|f| connected && f.root == target)
            .cloned();
        crate::transfers::destination(place, drop_target, cx).context_menu(move |menu, _, _| {
            if !connected {
                return standard_folder_menu(menu, &view, &target, added);
            }
            if let Some(folder) = &context {
                crate::folder_actions::sidebar_menu(menu, view.clone(), folder.clone())
            } else {
                menu
            }
        })
    }
    pub(super) fn sidebar(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let frame_time = self.extras.branches.motion.update(window);
        for folder in self
            .sidebar_tree
            .parent_indices()
            .filter_map(|index| self.folders.get(index))
        {
            self.sidebar_focus
                .entry(folder.id.clone())
                .or_insert_with(|| cx.focus_handle());
        }
        let mut body = column()
            .id("sidebar-places")
            .flex_1()
            .overflow_y_scroll()
            .px(px(10.))
            .pb(px(10.))
            .child(
                row()
                    .id("recent-place")
                    .mt(px(16.))
                    .h(px(29.))
                    .w_full()
                    .gap(px(9.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .filled_feedback(rgb(selection_marker(
                        self.special == Some(SpecialPlace::Recents),
                    )))
                    .child(icon("history", 17., BLUE))
                    .child("Recents")
                    .map(|row| {
                        sidebar_navigation(
                            row,
                            Location::Special(SpecialPlace::Recents),
                            |this, w, cx| this.go_recent(w, cx),
                            cx,
                        )
                    })
                    .context_menu({
                        let view = cx.weak_entity();
                        move |menu, _, _| {
                            menu.item(
                                gpui_component::menu::PopupMenuItem::new("Open in New Tab")
                                    .on_click({
                                        let view = view.clone();
                                        move |_, _, cx| {
                                            let _ = view.update(cx, |_, cx| {
                                                cx.emit(crate::tabs::TabEvent::OpenSpecial(
                                                    SpecialPlace::Recents,
                                                ))
                                            });
                                        }
                                    }),
                            )
                        }
                    }),
            )
            .child(
                row()
                    .id("trash-place")
                    .h(px(29.))
                    .w_full()
                    .gap(px(9.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .filled_feedback(rgb(selection_marker(self.is_trash())))
                    .child(icon("trash", 17., BLUE))
                    .child("Trash")
                    .map(|row| {
                        sidebar_navigation(
                            row,
                            Location::Special(SpecialPlace::Trash),
                            |this, w, cx| this.go_special(SpecialPlace::Trash, w, cx),
                            cx,
                        )
                    })
                    .context_menu(|menu, _, _| {
                        menu.menu("Open in New Tab", Box::new(crate::trash::OpenTrashTab))
                    }),
            )
            .child(
                section("Standard Folders")
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        heading_add("add-sidebar-folder", ADD_STANDARD_FOLDER).on_click(
                            cx.listener(|this, _, w, cx| this.pick_sidebar_folder(w, cx)),
                        ),
                    ),
            );
        for (index, (path, label, icon)) in self.standard.iter().enumerate() {
            if self.folders.iter().any(|f| f.root == *path) {
                continue;
            }
            body =
                body.child(self.place(index, path.clone(), label.clone(), icon, false, false, cx));
        }
        let added = Self::added_places(cx);
        let mut next_id = self.standard.len();
        for path in added {
            if self.folders.iter().any(|f| f.root == *path) {
                continue;
            }
            body = body.child(self.place(
                next_id,
                path.clone(),
                places::folder_name(path),
                "folder",
                false,
                true,
                cx,
            ));
            next_id += 1;
        }
        let mut folders = column().relative().flex_shrink_0().child(
            section("Connected Folders")
                .flex()
                .items_center()
                .justify_between()
                .child(
                    Button::new("add-connected-folder")
                        .compact()
                        .ghost()
                        .size(px(18.))
                        .tooltip("Add a Connected Folder")
                        .child(icon("plus", 12., MUTED))
                        .dropdown_menu({
                            let focus = self.focus.clone();
                            move |menu, _, _| {
                                menu.action_context(focus.clone())
                                    .menu("New Connected Folder…", Box::new(NewConnectedFolder))
                                    .menu("Connect Folder…", Box::new(ConnectExistingFolder))
                            }
                        }),
                ),
        );
        for item in self.sidebar_folders(cx) {
            let f = item.folder;
            let mut row = row().pl(px(3. + 12. * item.row.depth as f32));
            let gutter = if item.parent
                && let Some(focus) = self.sidebar_focus.get(&f.id)
            {
                let id = f.id.clone();
                let key_id = id.clone();
                let open = item.open;
                let focus = focus.clone();
                let label = if open {
                    "Hide Connected Folders inside"
                } else {
                    "Show Connected Folders inside"
                };
                div()
                    .id(("sidebar-folder-caret", item.row.folder))
                    .w(px(17.))
                    .h(px(29.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .control_feedback()
                    .tab_index(0)
                    .track_focus(&focus)
                    .focus(|s| s.border_1().border_color(rgb(BLUE)))
                    .child(if open { "▾" } else { "▸" })
                    .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                    .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                        let next = match event.keystroke.key.as_str() {
                            "left" => false,
                            "right" => true,
                            "enter" | "space" => !open,
                            _ => return,
                        };
                        this.expand_sidebar_folder(&key_id, next, cx);
                        cx.stop_propagation();
                    }))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        focus.focus(w);
                        this.expand_sidebar_folder(&id, !open, cx)
                    }))
                    .into_any_element()
            } else {
                div().w(px(17.)).flex_shrink_0().into_any_element()
            };
            row = row.child(gutter).child(self.place(
                item.row.folder + next_id,
                f.root.clone(),
                f.name.clone(),
                "folder",
                true,
                false,
                cx,
            ));
            folders = folders.child(row);
        }
        body = body
            .child(folders.children(self.tour.mark(tour::Step::Folders, cx)))
            .child(section("Drives"));
        for (i, drive) in self.drives.rows.iter().cloned().enumerate() {
            let target = drive.clone();
            let available = target.mount_point.is_some() || target.mountable;
            let mut entry = row()
                .id(("drive-place", i))
                .w_full()
                .h(px(29.))
                .gap(px(8.))
                .px(px(12.))
                .rounded(px(6.))
                .when(available, |d| {
                    let d = d.control_feedback();
                    if let Some(path) = &target.mount_point {
                        let path = path.clone();
                        sidebar_navigation(
                            d,
                            Location::Folder(path.clone()),
                            move |this, w, cx| this.go(path.clone(), w, cx),
                            cx,
                        )
                    } else {
                        d.on_click(cx.listener(move |this, _, w, cx| {
                            this.drive_action(target.clone(), false, w, cx)
                        }))
                    }
                })
                .child(icon("drive", 17., BLUE))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(drive.name.clone()),
                );
            if drive.ejectable && drive.mount_point.is_some() {
                entry = entry.child(
                    div()
                        .id(("eject-drive", i))
                        .rounded(px(4.))
                        .px(px(3.))
                        .control_feedback()
                        .child("⏏")
                        .tooltip(|w, cx| Tooltip::new("Eject").build(w, cx))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.drive_action(drive.clone(), true, w, cx)
                        })),
                );
            }
            body = body.child(entry);
        }
        let chats = self.sidebar_chats(frame_time, cx);
        column()
            .flex_shrink_0()
            .w(px(self.side_width(window)))
            .h_full()
            .bg(crate::appearance::sidebar_color())
            .map(|pane| with_separator(pane, Placement::Right))
            .child(
                body.children(
                    chats.map(|chats| chats.children(self.tour.mark(tour::Step::Chats, cx))),
                ),
            )
            .child(
                row()
                    .id("settings-sidebar")
                    .relative()
                    .children(self.tour.mark(tour::Step::Settings, cx))
                    .m(px(11.))
                    .px(px(8.))
                    .h(px(29.))
                    .gap(px(8.))
                    .rounded_md()
                    .control_feedback()
                    .child(icon("settings", 17., BLUE))
                    .child("Settings")
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::settings::open(
                            this.state.clone(),
                            this.folder.clone(),
                            crate::settings::Page::Appearance,
                            cx,
                        )
                    })),
            )
    }
}

fn sidebar_navigation(
    row: Stateful<Div>,
    target: Location,
    open: impl Fn(&mut FileManager, &mut Window, &mut Context<FileManager>) + 'static,
    cx: &Context<FileManager>,
) -> Stateful<Div> {
    let middle = target.clone();
    row.on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
        let modifiers = event.modifiers();
        let new_tab = if cfg!(target_os = "macos") {
            modifiers.platform
        } else {
            modifiers.control
        };
        if new_tab {
            cx.emit(tabs::TabEvent::OpenSidebar(target.clone(), false));
        } else {
            open(this, w, cx);
        }
    }))
    .on_mouse_up(
        MouseButton::Middle,
        cx.listener(move |_, _, _, cx| {
            cx.emit(tabs::TabEvent::OpenSidebar(middle.clone(), true));
            cx.stop_propagation();
        }),
    )
}

fn standard_folder_menu(
    menu: PopupMenu,
    view: &WeakEntity<FileManager>,
    path: &Path,
    added: bool,
) -> PopupMenu {
    let menu = crate::commands::folder_navigation_menu(menu, view, path).item(folder_item(
        "Open Terminal Here",
        view,
        path,
        |this, path, w, cx| this.terminal_here(path, w, cx),
    ));
    #[cfg(target_os = "macos")]
    let menu = {
        let path = path.to_owned();
        menu.item(
            PopupMenuItem::new("Show in Finder").on_click(move |_, _, cx| cx.reveal_path(&path)),
        )
    };
    let menu = menu.item(folder_item(
        "Connect This Folder",
        view,
        path,
        |this, path, w, cx| {
            this.connect_at(path, w, cx);
        },
    ));
    if added {
        menu.separator().item(folder_item(
            "Remove from Sidebar",
            view,
            path,
            |this, path, w, cx| {
                this.remove_sidebar_folder(&path, w, cx);
            },
        ))
    } else {
        menu
    }
}

fn folder_item(
    label: &'static str,
    view: &WeakEntity<FileManager>,
    path: &Path,
    run: impl Fn(&mut FileManager, PathBuf, &mut Window, &mut Context<FileManager>) + 'static,
) -> PopupMenuItem {
    let (view, path) = (view.clone(), path.to_owned());
    PopupMenuItem::new(label).on_click(move |_, w, cx| {
        let _ = view.update(cx, |this, cx| run(this, path.clone(), w, cx));
    })
}

fn heading_add(id: &'static str, label: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(18.))
        .rounded(px(4.))
        .control_feedback()
        .child(icon("plus", 12., MUTED))
        .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn added_folder_survives_reloading_the_profile_without_duplicate_rows() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let profile = fixture.path().join("profile");
        let chosen = fixture.path().join("Project Files");
        std::fs::create_dir(&chosen)?;
        std::fs::write(chosen.join("keep.txt"), "ordinary folder")?;

        AddedFolders::load(&profile)?.add(&profile, chosen.clone())?;
        let reloaded = AddedFolders::load(&profile)?;
        assert_eq!(reloaded.0, [chosen.clone()]);
        assert!(reloaded.add(&profile, chosen.clone())?.is_none());
        assert!(
            AddedFolders::load(&fixture.path().join("other-profile"))?
                .0
                .is_empty()
        );
        assert_eq!(
            std::fs::read_to_string(chosen.join("keep.txt"))?,
            "ordinary folder"
        );
        Ok(())
    }

    #[test]
    fn removing_a_sidebar_folder_keeps_other_saved_places() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let profile = fixture.path().join("profile");
        let chosen = fixture.path().join("Folder to Remove");
        let other = fixture.path().join("Keep in Sidebar");

        AddedFolders::load(&profile)?.add(&profile, chosen.clone())?;
        AddedFolders::load(&profile)?.add(&profile, other.clone())?;
        AddedFolders::remove(&profile, &chosen)?;

        assert_eq!(AddedFolders::load(&profile)?.0, [other]);
        Ok(())
    }
}
