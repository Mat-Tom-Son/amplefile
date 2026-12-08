//! The file window’s places, Drives, and Chats.
use super::*;
use crate::menus::{PopupMenu, PopupMenuItem};
mod activity;
mod folder_tree;
use crate::appearance::rgb;
use crate::controls::ControlFeedback;
use crate::menus::{ContextMenuExt, MenuButton};
use crate::semantics::{Click, Description, Press};
use crate::views::{
    BLUE, MUTED, column, icon, row, selection_marker, styled_glyph, with_separator,
};
use accesskit::Role;
use activity::Activity;
pub(super) use folder_tree::FolderTree;
use folder_tree::VisibleFolder;
use gpui::{ClickEvent, Div, FontWeight, MouseButton, Stateful, WeakEntity, div};
use gpui_component::{Placement, tooltip::Tooltip};
use std::io;
use std::rc::Rc;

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

    fn remove_sidebar_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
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
                cx.defer(move |cx| {
                    crate::window_book::sidebar_folder_removed(&removed, &registrations, cx);
                    let _ = owner.update(cx, |view, cx| {
                        view.operation_notice = Some(OperationNotice::Notice(notice));
                        cx.notify();
                    });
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
        connected: Option<(&VisibleFolder<'_>, Option<Activity>)>,
        added: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let active = self.special.is_none()
            && if connected.is_some() {
                self.folder
                    .as_ref()
                    .is_some_and(|folder| folder.root == path)
            } else {
                self.path == path
            };
        let activity = connected.and_then(|(_, activity)| activity);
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
            .when_some(connected, |d, (item, _)| {
                d.child(styled_glyph(
                    true,
                    true,
                    self.extras.styles.get(&item.folder.id),
                    18.,
                ))
            })
            .when(connected.is_none(), |d| {
                d.child(icon(glyph_name, 17., BLUE))
            })
            .when(connected.is_none() && glyph_name == "documents", |d| {
                d.children(self.tour.mark(tour::Step::Make, cx))
            })
            .when(connected.is_some() && active, |d| {
                d.children(self.tour.mark(tour::Step::Storage, cx))
            })
            .child(div().min_w_0().truncate().child(label.clone()))
            .children(activity.map(|activity| activity.dot(id)));
        let parent = connected
            .filter(|(item, _)| item.parent)
            .map(|(item, _)| (item.folder.id.clone(), item.open));
        let place = place.when_some(parent.clone(), |place, (id, open)| {
            place.on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, w, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "left" => false,
                    "right" => true,
                    _ => return,
                };
                if next != open {
                    this.expand_sidebar_folder(&id, next, cx);
                }
                w.prevent_default();
                cx.stop_propagation();
            }))
        });
        let place = sidebar_navigation(
            Description::new(("sidebar-place", id), Role::Button, label).properties(|node| {
                node.set_selected(active);
                if let Some(activity) = activity {
                    node.set_description(activity.label());
                }
            }),
            crate::transfers::destination(place, drop_target, cx),
            Location::Folder(path.clone()),
            move |this, w, cx| {
                if let Some((id, open)) = &parent {
                    let at_top = this.special.is_none() && this.path == path;
                    this.expand_sidebar_folder(id, !(at_top && *open), cx);
                }
                this.go(path.clone(), w, cx);
            },
            cx,
        );
        let connected = connected.is_some();
        place.context_menu(("sidebar-place-menu", id), move |menu, _, cx| {
            if !connected {
                return standard_folder_menu(menu, &view, &target, added);
            }
            let Some(view_entity) = view.upgrade() else {
                return menu;
            };
            let current = view_entity.read(cx);
            let Some(folder) = current
                .sidebar_tree
                .index(&target)
                .and_then(|index| current.folders.get(index))
            else {
                return menu;
            };
            crate::folder_actions::sidebar_menu(menu, view.clone(), folder.clone())
        })
    }
    pub(super) fn sidebar(&mut self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let frame_time = self.extras.branches.motion.update(window);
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
                            Description::new("recents", Role::Button, "Recents").properties(
                                |node| {
                                    node.set_selected(self.special == Some(SpecialPlace::Recents));
                                },
                            ),
                            row,
                            Location::Special(SpecialPlace::Recents),
                            |this, w, cx| this.go_recent(w, cx),
                            cx,
                        )
                    })
                    .context_menu("recents-context-menu", {
                        let view = cx.weak_entity();
                        move |menu, _, _| {
                            menu.entry(
                                crate::menus::PopupMenuItem::new("Open in New Tab").on_click({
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
                            Description::new("system-trash", Role::Button, "Trash")
                                .properties(|node| node.set_selected(self.is_trash())),
                            row,
                            Location::Special(SpecialPlace::Trash),
                            |this, w, cx| this.go_special(SpecialPlace::Trash, w, cx),
                            cx,
                        )
                    })
                    .context_menu("trash-context-menu", |menu, _, _| {
                        menu.command("Open in New Tab", Box::new(crate::trash::OpenTrashTab))
                    }),
            );
        let mut standard = column().child(
            section("Standard Folders")
                .flex()
                .items_center()
                .justify_between()
                .child(
                    Description::new("add-standard-folder", Role::Button, ADD_STANDARD_FOLDER)
                        .press(
                            heading_add("add-sidebar-folder", ADD_STANDARD_FOLDER),
                            cx.listener(|this, _, w, cx| this.pick_sidebar_folder(w, cx)),
                        ),
                ),
        );
        for (index, (path, label, icon)) in self.standard.iter().enumerate() {
            if self.sidebar_tree.contains(path) {
                continue;
            }
            standard = standard.child(self.place(
                index,
                path.clone(),
                label.clone(),
                icon,
                None,
                false,
                cx,
            ));
        }
        let added = Self::added_places(cx);
        let mut next_id = self.standard.len();
        for path in added {
            if self.sidebar_tree.contains(path) {
                continue;
            }
            standard = standard.child(self.place(
                next_id,
                path.clone(),
                places::folder_name(path),
                "folder",
                None,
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
                .child(MenuButton::popup(
                    "add-connected-folder",
                    "Add a Connected Folder",
                    "+",
                    self.focus.clone(),
                    |menu, _, _| {
                        menu.command("New Connected Folder…", Box::new(NewConnectedFolder))
                            .command("Connect Folder…", Box::new(ConnectExistingFolder))
                    },
                )),
        );
        let activity = activity::folders(self);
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
                let click: Click = Rc::new(cx.listener({
                    let focus = focus.clone();
                    move |this, _, w, cx| {
                        focus.focus(w);
                        this.expand_sidebar_folder(&id, !open, cx)
                    }
                }));
                let caret = div()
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
                    .on_click({
                        let click = click.clone();
                        move |event, w, cx| click(event, w, cx)
                    });
                Description::new(
                    ("folder-disclosure", item.row.folder),
                    Role::Button,
                    format!("{label} {}", f.name),
                )
                .properties(|node| node.set_expanded(open))
                .focused_with(focus)
                .click(click)
                .wrap(caret)
                .into_any_element()
            } else {
                div().w(px(17.)).flex_shrink_0().into_any_element()
            };
            row = row.child(gutter).child(self.place(
                item.row.folder + next_id,
                f.root.clone(),
                f.name.clone(),
                "folder",
                Some((&item, item.activity(&self.folders, &activity))),
                false,
                cx,
            ));
            folders = folders.child(row);
        }
        body = body
            .child(
                Description::new("sidebar-standard", Role::Group, "Standard Folders")
                    .wrap(standard),
            )
            .child(
                Description::new("sidebar-connected", Role::Group, "Connected Folders")
                    .wrap(folders.children(self.tour.mark(tour::Step::Folders, cx))),
            );
        let mut drives = column().child(section("Drives"));
        for drive in self.drives.rows.iter().cloned() {
            let mounted = drive.mount_point.is_some();
            let pending = self.drives.pending.contains(&drive.id);
            let key = gpui::SharedString::from(format!("drive:{}", drive.id));
            let name = if !mounted && drive.mountable {
                format!("Mount {}", drive.name)
            } else {
                drive.name.clone()
            };
            let desc = Description::new(key.clone(), Role::Button, name);
            let entry = row()
                .id(key)
                .flex_1()
                .min_w_0()
                .h(px(29.))
                .gap(px(8.))
                .pl(px(12.))
                .pr(px(4.))
                .rounded(px(6.))
                .child(icon("drive", 17., BLUE))
                .child(div().min_w_0().truncate().child(drive.name.clone()));
            let eject = (drive.ejectable && mounted).then(|| {
                let id = gpui::SharedString::from(format!("drive-eject:{}", drive.id));
                let button = div()
                    .id(id.clone())
                    .mr(px(8.))
                    .rounded(px(4.))
                    .px(px(3.))
                    .control_feedback()
                    .child("⏏")
                    .tooltip(|w, cx| Tooltip::new("Eject").build(w, cx));
                let eject = Description::new(id, Role::Button, format!("Eject {}", drive.name));
                let target = drive.clone();
                if pending {
                    eject
                        .properties(|node| node.set_disabled())
                        .wrap(button)
                        .into_any_element()
                } else {
                    eject
                        .press(
                            button,
                            cx.listener(move |this, _, w, cx| {
                                this.drive_action(target.clone(), true, w, cx)
                            }),
                        )
                        .into_any_element()
                }
            });
            let entry = if pending || (!mounted && !drive.mountable) {
                desc.properties(|node| node.set_disabled())
                    .wrap(entry)
                    .into_any_element()
            } else if let Some(path) = drive.mount_point.clone() {
                sidebar_navigation(
                    desc,
                    entry.control_feedback(),
                    Location::Folder(path.clone()),
                    move |this, w, cx| this.go(path.clone(), w, cx),
                    cx,
                )
                .into_any_element()
            } else {
                desc.press(
                    entry.control_feedback(),
                    cx.listener(move |this, _, w, cx| {
                        this.drive_action(drive.clone(), false, w, cx)
                    }),
                )
                .into_any_element()
            };
            drives = drives.child(row().w_full().child(entry).children(eject));
        }
        body = body.child(Description::new("sidebar-drives", Role::Group, "Drives").wrap(drives));
        let chats = self.sidebar_chats(frame_time, cx);
        let sidebar = column()
            .flex_shrink_0()
            .w(px(self.side_width(window)))
            .h_full()
            .bg(crate::appearance::sidebar_color())
            .map(|pane| with_separator(pane, Placement::Right))
            .child(body.children(chats.map(|chats| {
                Description::new("sidebar-chats-section", Role::Group, "Chats")
                    .wrap(chats.children(self.tour.mark(tour::Step::Chats, cx)))
            })))
            .child(
                Description::new("sidebar-settings", Role::Button, "Settings").press(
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
                        .child("Settings"),
                    cx.listener(|this, _, _, cx| {
                        crate::settings::open(
                            this.state.clone(),
                            this.folder.clone(),
                            crate::settings::Page::Appearance,
                            cx,
                        )
                    }),
                ),
            );
        Description::new("file-sidebar", Role::Navigation, "Sidebar").wrap(sidebar)
    }
}

fn sidebar_navigation(
    description: Description,
    row: Stateful<Div>,
    target: Location,
    open: impl Fn(&mut FileManager, &mut Window, &mut Context<FileManager>) + 'static,
    cx: &Context<FileManager>,
) -> Press {
    let middle = target.clone();
    description.press(
        row.on_mouse_up(
            MouseButton::Middle,
            cx.listener(move |_, _, _, cx| {
                cx.emit(tabs::TabEvent::OpenLocation(middle.clone(), true));
                cx.stop_propagation();
            }),
        ),
        cx.listener(move |this, event: &ClickEvent, w, cx| {
            let modifiers = event.modifiers();
            let new_tab = if cfg!(target_os = "macos") {
                modifiers.platform
            } else {
                modifiers.control
            };
            if new_tab {
                cx.emit(tabs::TabEvent::OpenLocation(target.clone(), false));
            } else {
                open(this, w, cx);
            }
        }),
    )
}

fn standard_folder_menu(
    menu: PopupMenu,
    view: &WeakEntity<FileManager>,
    path: &Path,
    added: bool,
) -> PopupMenu {
    let menu = crate::commands::folder_navigation_menu(menu, view, path).entry(folder_item(
        "Open Terminal Here",
        view,
        path,
        |this, path, w, cx| this.terminal_here(path, w, cx),
    ));
    #[cfg(target_os = "macos")]
    let menu = {
        let path = path.to_owned();
        menu.entry(
            PopupMenuItem::new("Show in Finder").on_click(move |_, _, cx| cx.reveal_path(&path)),
        )
    };
    let menu = menu.entry(folder_item(
        "Connect This Folder",
        view,
        path,
        |this, path, w, cx| {
            this.connect_at(path, w, cx);
        },
    ));
    if added {
        menu.separator().entry(folder_item(
            "Remove from Sidebar",
            view,
            path,
            |this, path, _, cx| {
                this.remove_sidebar_folder(&path, cx);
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
