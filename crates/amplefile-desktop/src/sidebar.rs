//! The file window’s places, Drives, and Chats.
use super::*;
use crate::folder_panel::{FolderStyle, SidebarChat};
use crate::menus::{PopupMenu, PopupMenuItem};
mod activity;
mod drive_list;
mod folder_tree;
pub(crate) mod layout;
mod updates;
use crate::appearance::{rgb, theme::Color};
use crate::controls::ControlFeedback;
use crate::menus::{ContextMenuExt, MenuButton};
use crate::semantics::{Click, Description, Press};
use crate::views::{BLUE, column, styled_glyph, with_separator};
use accesskit::Role;
use activity::Activity;
pub(crate) use activity::FolderActivity;
use amplefile_desktop::ui::{
    IconButton, IconButtonSize, NavRow, NavRowKind, SectionHeader, icons, section_heading_label,
    tokens,
};
pub(super) use folder_tree::FolderTree;
use folder_tree::VisibleFolder;
use gpui::{ClickEvent, Div, MouseButton, Stateful, WeakEntity, div};
use gpui_component::Placement;
use std::io;
use std::rc::Rc;
pub(crate) use updates::UpdateCards;

pub(super) const ADD_STANDARD_FOLDER: &str = "Add a Folder to the Sidebar";

fn disclosure_key(key: &str, modified: bool, open: bool, caret: bool) -> Option<bool> {
    if modified {
        return None;
    }
    match key {
        "left" if open => Some(false),
        "right" if !open => Some(true),
        "enter" | "space" if caret => Some(!open),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn disclosure_keys_only_consume_a_change() {
    for (key, modified, open, caret, expected) in [
        ("left", false, false, false, None),
        ("left", false, true, false, Some(false)),
        ("right", false, false, false, Some(true)),
        ("right", false, true, false, None),
        ("left", true, true, false, None),
        ("right", true, false, false, None),
        ("enter", false, true, false, None),
        ("enter", false, true, true, Some(false)),
        ("space", false, false, true, Some(true)),
        ("down", false, true, true, None),
    ] {
        assert_eq!(
            disclosure_key(key, modified, open, caret),
            expected,
            "{key}"
        );
    }
}

#[derive(Default)]
pub(super) struct AddedFolders(Vec<PathBuf>);

#[derive(serde::Serialize, serde::Deserialize)]
struct ReleasedSidebar {
    version: u32,
    folders: Vec<serde_json::Value>,
}

impl ReleasedSidebar {
    fn paths(self) -> Vec<PathBuf> {
        if self.version != 1 {
            return Vec::new();
        }
        self.folders
            .into_iter()
            .filter_map(|folder| {
                let id = folder["id"].as_str()?.strip_prefix("added-")?;
                if id.len() != 16
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                {
                    return None;
                }
                folder["name"].as_str()?;
                let root = PathBuf::from(folder["root"].as_str()?);
                root.is_absolute().then_some(root)
            })
            .collect()
    }
}

impl gpui::Global for AddedFolders {}

impl AddedFolders {
    fn file(state: &Path) -> PathBuf {
        state.join(if amplefile_core::identity::RELEASED_LINUX {
            "sidebar-folders.json"
        } else {
            "native-window/sidebar-folders.json"
        })
    }

    fn load(state: &Path) -> io::Result<Self> {
        let file = Self::file(state);
        if amplefile_core::identity::RELEASED_LINUX {
            return Ok(Self(
                preferences::read::<ReleasedSidebar>(&file)?
                    .map(ReleasedSidebar::paths)
                    .unwrap_or_default(),
            ));
        }
        Ok(Self(preferences::read(&file)?.unwrap_or_default()))
    }

    pub(super) fn released_place(state: &Path, id: &str) -> Option<PathBuf> {
        preferences::read::<ReleasedSidebar>(&state.join("sidebar-folders.json"))
            .ok()
            .flatten()?
            .folders
            .into_iter()
            .find(|folder| folder["id"] == id)
            .and_then(|folder| folder["root"].as_str().map(PathBuf::from))
            .filter(|path| path.is_absolute())
    }

    fn save(&self, state: &Path) -> io::Result<()> {
        let file = Self::file(state);
        if !amplefile_core::identity::RELEASED_LINUX {
            return preferences::write(&file, &self.0);
        }
        use sha2::{Digest, Sha256};
        let folders = self.0.iter().map(|root| {
            let path = root.to_str().ok_or_else(|| io::Error::other(
                "AmpleFile cannot save a sidebar folder whose path is not UTF-8."
            ))?;
            let id = format!("{:x}", Sha256::digest(path.trim_end_matches('/').as_bytes()));
            let name = root.file_name().and_then(|part| part.to_str()).unwrap_or(path);
            Ok(serde_json::json!({"id": format!("added-{}", &id[..16]), "root": path, "name": name}))
        }).collect::<io::Result<Vec<_>>>()?;
        preferences::write(
            &file,
            &ReleasedSidebar {
                version: 1,
                folders,
            },
        )
    }

    pub(crate) fn load_paths(state: &Path) -> Vec<PathBuf> {
        Self::load(state).map(|added| added.0).unwrap_or_default()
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
        next.save(state)?;
        Ok(Some(next))
    }

    fn remove(state: &Path, path: &Path) -> io::Result<Self> {
        let mut next = Self::load(state)?;
        next.0.retain(|saved| saved != path);
        next.save(state)?;
        Ok(next)
    }
}

fn place_icon(name: &'static str) -> impl IntoElement {
    let glyph = match name {
        "desktop" => "place-desktop",
        "documents" => "place-documents",
        "downloads" => "place-downloads",
        "pictures" => "place-pictures",
        "home" => "place-home",
        "folder" => "place-folder",
        "history" => "place-recents",
        "trash" => "place-trash",
        "settings" => "place-settings",
        _ => name,
    };
    icons::glyph(glyph, tokens::ICON).text_color(rgb(BLUE))
}

#[derive(Clone, Copy)]
enum PlaceKind<'a> {
    Standard {
        icon: &'static str,
        added: bool,
    },
    Connected {
        item: &'a VisibleFolder<'a>,
        activity: Option<Activity>,
    },
}

impl FileManager {
    pub(super) fn observe_sidebar(&mut self, cx: &mut Context<Self>) {
        AddedFolders::observe(&self.state, cx);
        folder_tree::ExpandedFolders::observe(&self.state, cx);
        layout::SidebarLayout::observe(&self.state, cx);
        updates::Updates::observe(&self.state, cx);
        #[cfg(target_os = "linux")]
        crate::installed_updates::InstalledUpdate::observe(cx);
    }

    pub(super) fn sidebar_layout(&self, cx: &App) -> layout::SidebarLayoutData {
        cx.try_global::<layout::SidebarLayout>()
            .map(|layout| layout.0.clone())
            .unwrap_or_default()
    }

    pub(super) fn toggle_sidebar_section(
        &mut self,
        section: layout::SidebarSection,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = layout::SidebarLayout::update(&self.state, cx, |data| {
            data.toggle_folded(section);
            true
        }) {
            self.chrome.error = Some(error.to_string());
        }
        cx.notify();
    }

    pub(super) fn move_sidebar_section(
        &mut self,
        dragged: layout::SidebarSection,
        target: layout::SidebarSection,
        edge: layout::DropEdge,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = layout::SidebarLayout::update(&self.state, cx, |data| {
            data.move_section(dragged, target, edge)
        }) {
            self.chrome.error = Some(error.to_string());
        }
        cx.notify();
    }

    pub(super) fn visible_standard_folders(
        &self,
        cx: &App,
    ) -> Vec<(PathBuf, String, &'static str, bool)> {
        let mut items = Vec::new();
        for (path, label, icon) in &self.sidebar.standard {
            if !self.sidebar.tree.contains(path) {
                items.push((path.clone(), label.clone(), *icon, false));
            }
        }
        for path in Self::added_places(cx) {
            if !self.sidebar.tree.contains(path) {
                items.push((path.clone(), places::folder_name(path), "folder", true));
            }
        }
        let order = cx
            .try_global::<layout::SidebarLayout>()
            .map(|layout| layout.0.standard_order.as_slice())
            .unwrap_or_default();
        if !order.is_empty() {
            let rank: HashMap<&Path, usize> = order
                .iter()
                .enumerate()
                .map(|(index, path)| (path.as_path(), index))
                .collect();
            items.sort_by_key(|(path, _, _, _)| {
                rank.get(path.as_path()).copied().unwrap_or(usize::MAX)
            });
        }
        items
    }

    pub(super) fn reorder_sidebar_item(
        &mut self,
        dragged: layout::SidebarItemKey,
        target: layout::SidebarItemKey,
        edge: layout::DropEdge,
        cx: &mut Context<Self>,
    ) {
        if dragged == target || !dragged.same_group(&target) {
            return;
        }
        let result = match (dragged, target) {
            (layout::SidebarItemKey::Standard(from), layout::SidebarItemKey::Standard(over)) => {
                let visible: Vec<PathBuf> = self
                    .visible_standard_folders(cx)
                    .into_iter()
                    .map(|(path, _, _, _)| path)
                    .collect();
                layout::SidebarLayout::update(&self.state, cx, |data| {
                    data.reorder_standard(&visible, &from, &over, edge)
                })
            }
            (
                layout::SidebarItemKey::Connected { id: from, .. },
                layout::SidebarItemKey::Connected { id: over, .. },
            ) => {
                let siblings = self.sidebar.tree.sibling_ids(&self.sidebar.folders, &over);
                layout::SidebarLayout::update(&self.state, cx, |data| {
                    data.reorder_connected(&siblings, &from, &over, edge)
                })
            }
            (layout::SidebarItemKey::Drive(from), layout::SidebarItemKey::Drive(over)) => {
                let visible = self.ordered_drive_ids(cx);
                layout::SidebarLayout::update(&self.state, cx, |data| {
                    data.reorder_drives(&visible, &from, &over, edge)
                })
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            self.chrome.error = Some(error.to_string());
        }
        cx.notify();
    }

    pub(super) fn sidebar_section_header(
        &self,
        ui: amplefile_desktop::ui::Ui,
        section: layout::SidebarSection,
        folded: bool,
        action: Option<impl IntoElement>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let title = section.title();
        let owner = cx.entity_id();
        let fold_id = gpui::SharedString::from(format!("fold-sidebar-{}", section.id()));
        let heading_id = gpui::SharedString::from(format!("sidebar-{}-heading", section.id()));
        let fold_label = if folded {
            format!("Show {title}")
        } else {
            format!("Hide {title}")
        };
        let drag_source = cx.weak_entity();
        SectionHeader::disclosure_named(
            ui,
            title,
            Description::new(fold_id.clone(), Role::Button, fold_label)
                .reveal_in(&self.sidebar.focus_scroll())
                .properties(|node| node.set_expanded(!folded))
                .press(
                    section_heading_label(
                        ui,
                        title,
                        crate::motion::disclosure_chevron(if folded { 0. } else { 1. })
                            .size(tokens::SPACE_12)
                            .text_color(ui.palette.subtle),
                        None::<Div>,
                    )
                    .id(fold_id)
                    .tooltip(move |_, cx| crate::controls::tooltip(title, cx))
                    .file_manager_feedback(None),
                    cx.listener(move |this, _, _, cx| this.toggle_sidebar_section(section, cx)),
                )
                .inset_focus(),
            action,
        )
        .id(heading_id)
        .on_drag(
            layout::DraggedSidebarSection {
                section,
                owner,
                title: title.into(),
            },
            move |dragged, _, _, cx| {
                let _ = drag_source.update(cx, |this, _| {
                    this.sidebar.section_drop = None;
                    this.sidebar.item_drop = None;
                });
                cx.new(|_| dragged.clone())
            },
        )
    }

    pub(super) fn sidebar_item_drop_zone(
        &self,
        ui: amplefile_desktop::ui::Ui,
        key: layout::SidebarItemKey,
        title: String,
        dragging: bool,
        child: impl IntoElement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let owner = cx.entity_id();
        let drag_id = gpui::SharedString::from(key.element_id());
        let drag_key = key.clone();
        let move_key = key.clone();
        let drop_key = key.clone();
        let drag_source = cx.weak_entity();
        let marker = self
            .sidebar
            .item_drop
            .as_ref()
            .filter(|(target, _)| target == &key)
            .map(|(_, edge)| *edge);
        column()
            .id(drag_id)
            .relative()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .on_drag(
                layout::DraggedSidebarItem {
                    key: drag_key,
                    owner,
                    title: title.into(),
                },
                move |dragged, _, _, cx| {
                    let _ = drag_source.update(cx, |this, _| {
                        this.sidebar.item_drop = None;
                        this.sidebar.section_drop = None;
                    });
                    cx.new(|_| dragged.clone())
                },
            )
            .when(dragging, |slot| {
                slot.on_drag_move::<layout::DraggedSidebarItem>(cx.listener(
                    move |this, event: &gpui::DragMoveEvent<layout::DraggedSidebarItem>, _, cx| {
                        let drag = event.drag(cx);
                        let at = event.event.position;
                        let next = if drag.owner == owner
                            && drag.key.same_group(&move_key)
                            && drag.key != move_key
                            && event.bounds.contains(&at)
                        {
                            Some((
                                move_key.clone(),
                                if at.y < event.bounds.center().y {
                                    layout::DropEdge::Before
                                } else {
                                    layout::DropEdge::After
                                },
                            ))
                        } else if this
                            .sidebar
                            .item_drop
                            .as_ref()
                            .is_some_and(|(target, _)| target == &move_key)
                        {
                            None
                        } else {
                            return;
                        };
                        if this.sidebar.item_drop != next {
                            this.sidebar.item_drop = next;
                            cx.notify();
                        }
                    },
                ))
            })
            .on_drop(
                cx.listener(move |this, drag: &layout::DraggedSidebarItem, _, cx| {
                    if drag.owner == owner && drag.key.same_group(&drop_key) {
                        let edge = this
                            .sidebar
                            .item_drop
                            .take()
                            .filter(|(target, _)| target == &drop_key)
                            .map_or(layout::DropEdge::Before, |(_, edge)| edge);
                        this.reorder_sidebar_item(drag.key.clone(), drop_key.clone(), edge, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .child(child)
            .when_some(marker, |slot, edge| {
                slot.child(layout::drop_indicator(ui.palette.accent, edge))
            })
    }

    fn sidebar_section_drop_zone(
        &self,
        ui: amplefile_desktop::ui::Ui,
        section: layout::SidebarSection,
        dragging: bool,
        child: impl IntoElement,
        cx: &Context<Self>,
    ) -> Div {
        let owner = cx.entity_id();
        let marker = self
            .sidebar
            .section_drop
            .filter(|(target, _)| *target == section)
            .map(|(_, edge)| edge);
        column()
            .relative()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .when(dragging, |slot| {
                slot.on_drag_move::<layout::DraggedSidebarSection>(cx.listener(
                    move |this,
                          event: &gpui::DragMoveEvent<layout::DraggedSidebarSection>,
                          _,
                          cx| {
                        let drag = event.drag(cx);
                        let at = event.event.position;
                        let next = if drag.owner == owner
                            && drag.section != section
                            && event.bounds.contains(&at)
                        {
                            Some((
                                section,
                                if at.y < event.bounds.center().y {
                                    layout::DropEdge::Before
                                } else {
                                    layout::DropEdge::After
                                },
                            ))
                        } else if this
                            .sidebar
                            .section_drop
                            .is_some_and(|(target, _)| target == section)
                        {
                            None
                        } else {
                            return;
                        };
                        if this.sidebar.section_drop != next {
                            this.sidebar.section_drop = next;
                            cx.notify();
                        }
                    },
                ))
            })
            .on_drop(
                cx.listener(move |this, drag: &layout::DraggedSidebarSection, _, cx| {
                    if drag.owner == owner {
                        let edge = this
                            .sidebar
                            .section_drop
                            .take()
                            .filter(|(target, _)| *target == section)
                            .map_or(layout::DropEdge::Before, |(_, edge)| edge);
                        this.move_sidebar_section(drag.section, section, edge, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .child(child)
            .when_some(marker, |slot, edge| {
                slot.child(layout::drop_indicator(ui.palette.accent, edge))
            })
    }

    pub(super) fn added_places(cx: &App) -> impl Iterator<Item = &PathBuf> {
        cx.try_global::<AddedFolders>()
            .into_iter()
            .flat_map(|folders| folders.0.iter())
            .filter(|path| path.is_absolute())
    }

    pub(super) fn pick_sidebar_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt =
            crate::folder_prompt::choose(&self.state, ADD_STANDARD_FOLDER, "Add", window, cx);
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, window| {
            let result = match prompt.await {
                Ok(Some(path)) => {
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
                Err(error) => Err(error),
                _ => return,
            };
            let _ = this.update_in(window, |this, window, cx| {
                if let Err(error) = result.and_then(|path| {
                    if !this
                        .sidebar
                        .standard
                        .iter()
                        .any(|(root, _, _)| root == &path)
                        && let Some(places) =
                            cx.global::<AddedFolders>().add(&this.state, path.clone())?
                    {
                        cx.set_global(places);
                    }
                    this.go(path, window, cx);
                    Ok(())
                }) {
                    this.chrome.error = Some(error.to_string());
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
                let registrations = self.sidebar.folders.clone();
                let owner = cx.weak_entity();
                let notice = format!(
                    "{} was removed from the sidebar. The folder is still on your computer.",
                    places::folder_name(path),
                );
                cx.defer(move |cx| {
                    crate::window_book::sidebar_folder_removed(&removed, &registrations, cx);
                    let _ = owner.update(cx, |view, cx| {
                        view.chrome.operation_notice = Some(OperationNotice::Notice(notice));
                        cx.notify();
                    });
                });
            }
            Err(error) => self.chrome.error = Some(error.to_string()),
        }
        cx.notify();
    }

    fn place(
        &self,
        id: usize,
        path: PathBuf,
        label: String,
        kind: PlaceKind<'_>,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let ui = crate::appearance::ui();
        let (active, glyph, depth, activity, parent) = match kind {
            PlaceKind::Standard { icon: glyph, .. } => (
                self.nav.path == path,
                place_icon(glyph).into_any_element(),
                0,
                None,
                None,
            ),
            PlaceKind::Connected { item, activity } => (
                self.nav
                    .folder
                    .as_ref()
                    .is_some_and(|folder| folder.root == path),
                styled_glyph(
                    true,
                    true,
                    self.sidebar.styles.get(&item.folder.id),
                    f32::from(ui.metrics.sidebar_folder_icon()),
                )
                .into_any_element(),
                item.row.depth,
                activity,
                item.parent.then(|| (item.folder.id.clone(), item.open)),
            ),
        };
        let active = self.nav.special.is_none() && active;
        let target = path.clone();
        let drop_target = path.clone();
        let view = cx.weak_entity();
        let place = NavRow::render(
            ui,
            ("place", id),
            NavRowKind::Place { depth },
            active,
            glyph,
            ui.folder_label("place-name", label.clone(), tokens::Text::Body),
        )
        .relative()
        .when(
            matches!(
                kind,
                PlaceKind::Standard {
                    icon: "documents",
                    ..
                }
            ),
            |d| d.children(self.chrome.tour.mark(tour::Step::Make, cx)),
        )
        .when(matches!(kind, PlaceKind::Connected { .. }) && active, |d| {
            d.children(self.chrome.tour.mark(tour::Step::Storage, cx))
        })
        .children(self.sidebar.activity.dot(&path, id, activity, window));
        let place = place.when_some(parent.clone(), |place, (id, open)| {
            place.on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, w, cx| {
                if let Some(next) = disclosure_key(
                    &event.keystroke.key,
                    event.keystroke.modifiers.modified(),
                    open,
                    false,
                ) && this.expand_sidebar_folder(&id, next, cx)
                {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }))
        });
        let place = sidebar_navigation(
            Description::new(("sidebar-place", id), Role::Button, label)
                .reveal_in(&self.sidebar.focus_scroll())
                .properties(|node| {
                    node.set_selected(active);
                    if let Some(activity) = activity {
                        node.set_description(activity.label());
                    }
                }),
            crate::transfers::destination(
                crate::transfers::drop_feedback(place, tokens::DROP_TARGET_OUTLINE, true),
                drop_target,
                cx,
            ),
            Location::Folder(path.clone()),
            move |this, w, cx| {
                if let Some((id, open)) = &parent {
                    let at_top = this.nav.special.is_none() && this.nav.path == path;
                    this.expand_sidebar_folder(id, !(at_top && *open), cx);
                }
                this.go(path.clone(), w, cx);
            },
            cx,
        );
        let standard = match kind {
            PlaceKind::Standard { added, .. } => Some(added),
            PlaceKind::Connected { .. } => None,
        };
        place.context_menu(("sidebar-place-menu", id), move |menu, _, cx| {
            if let Some(added) = standard {
                return standard_folder_menu(menu, &view, &target, added);
            }
            let Some(view_entity) = view.upgrade() else {
                return menu;
            };
            let current = view_entity.read(cx);
            let Some(folder) = current
                .sidebar
                .tree
                .index(&target)
                .and_then(|index| current.sidebar.folders.get(index))
            else {
                return menu;
            };
            crate::folder_actions::sidebar_menu(menu, view.clone(), folder.clone())
        })
    }
    pub(super) fn sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let frame_time = self.chat.branches.motion.update(window);
        let sidebar_time = self.sync_sidebar_motion(window, cx);
        let capture_rows = !crate::appearance::reduce_motion();
        let dragging = cx.has_active_drag();
        if !dragging {
            self.sidebar.section_drop = None;
            self.sidebar.item_drop = None;
        }
        let layout = self.sidebar_layout(cx);
        let sidebar_width = gpui::Pixels::from(self.side_width(window));
        let content_width = sidebar_width - tokens::BORDER - tokens::SIDEBAR_INSET * 2.;
        let ui = crate::appearance::ui();
        let mut body = column()
            .id("sidebar-places")
            .flex_1()
            .overflow_y_scroll()
            .px(tokens::SIDEBAR_INSET)
            .pb(tokens::SPACE_10)
            .child(
                NavRow::render(
                    ui,
                    "recent-place",
                    NavRowKind::Place { depth: 0 },
                    self.nav.special == Some(SpecialPlace::Recents),
                    place_icon("history"),
                    ui.ellipsis("Recents", tokens::Text::Body),
                )
                .mt(tokens::SIDEBAR_TOP)
                .map(|row| {
                    sidebar_navigation(
                        Description::new("recents", Role::Button, "Recents")
                            .reveal_in(&self.sidebar.focus_scroll())
                            .properties(|node| {
                                node.set_selected(self.nav.special == Some(SpecialPlace::Recents));
                            }),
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
                NavRow::render(
                    ui,
                    "trash-place",
                    NavRowKind::Place { depth: 0 },
                    self.nav.is_trash(),
                    place_icon("trash"),
                    ui.ellipsis("Trash", tokens::Text::Body),
                )
                .map(|row| {
                    sidebar_navigation(
                        Description::new("system-trash", Role::Button, "Trash")
                            .reveal_in(&self.sidebar.focus_scroll())
                            .properties(|node| node.set_selected(self.nav.is_trash())),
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
        let standard_folded = layout.is_folded(layout::SidebarSection::Standard);
        let mut standard = column().w(content_width).flex_shrink_0().child(
            self.sidebar_section_header(
                ui,
                layout::SidebarSection::Standard,
                standard_folded,
                Some(
                    Description::new("add-standard-folder", Role::Button, ADD_STANDARD_FOLDER)
                        .reveal_in(&self.sidebar.focus_scroll())
                        .press(
                            IconButton::new(ui, "add-sidebar-folder", ADD_STANDARD_FOLDER, "plus")
                                .size(IconButtonSize::Heading)
                                .build(),
                            cx.listener(|this, _, w, cx| this.pick_sidebar_folder(w, cx)),
                        )
                        .inset_focus(),
                ),
                cx,
            ),
        );
        let visible_standard = self.visible_standard_folders(cx);
        let next_id = visible_standard.len();
        if !standard_folded {
            for (index, (path, label, icon, added)) in visible_standard.into_iter().enumerate() {
                let row = self.place(
                    index,
                    path.clone(),
                    label.clone(),
                    PlaceKind::Standard { icon, added },
                    window,
                    cx,
                );
                standard = standard.child(self.sidebar_item_drop_zone(
                    ui,
                    layout::SidebarItemKey::Standard(path),
                    label,
                    dragging,
                    row,
                    cx,
                ));
            }
        }
        let connected_folded = layout.is_folded(layout::SidebarSection::Connected);
        let mut folders = column().relative().w(content_width).flex_shrink_0().child(
            self.sidebar_section_header(
                ui,
                layout::SidebarSection::Connected,
                connected_folded,
                Some(
                    MenuButton::popup(
                        "add-connected-folder",
                        "Add a Connected Folder",
                        "",
                        self.focus.clone(),
                        |menu, _, _| {
                            menu.command("New Connected Folder…", Box::new(NewConnectedFolder))
                                .command("Connect Folder…", Box::new(ConnectExistingFolder))
                        },
                    )
                    .icon("plus", IconButtonSize::Heading),
                ),
                cx,
            ),
        );
        if !connected_folded {
            let running = self.running_folder_for_dot();
            let activity = |folder: &str| {
                if running == Some(folder) {
                    Some(Activity::Working)
                } else {
                    self.sidebar.activity.get(folder)
                }
            };
            for item in self.sidebar_folders(cx) {
                let f = item.folder;
                folders = folders.children(self.sidebar.motion.exits(Some(&f.id), sidebar_time));
                let arrival = self.sidebar.motion.arrival(&f.id, sidebar_time);
                let gutter = if item.parent
                    && let Some(focus) = self.sidebar.folder_focus.get(&f.id)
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
                    let click: Click = Rc::new(cx.listener(move |this, _, _, cx| {
                        this.expand_sidebar_folder(&id, !open, cx);
                    }));
                    let caret = div()
                        .id(("sidebar-folder-caret", item.row.folder))
                        .w(tokens::NAV_CARET_WIDTH)
                        .h(ui.metrics.nav_row())
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(rgb(if f.root == self.nav.path {
                            Color::TextMuted
                        } else {
                            Color::TextSubtle
                        }))
                        .hover(|caret| caret.text_color(rgb(Color::Text)))
                        .transition_feedback(120, None)
                        .tab_index(0)
                        .track_focus(&focus)
                        .rounded(tokens::RADIUS_SMALL)
                        .capture_any_mouse_down(|event, w, _| {
                            if event.button == MouseButton::Left {
                                w.prevent_default();
                            }
                        })
                        .focus(|s| s.inset_outline(tokens::BORDER * 2., rgb(BLUE)))
                        .child(crate::motion::control_glyph(
                            "caret-right",
                            tokens::CARET_ICON,
                            std::f32::consts::FRAC_PI_2
                                * self.sidebar.motion.caret(&f.id, open, sidebar_time),
                        ))
                        .tooltip(move |_, cx| crate::controls::tooltip(label, cx))
                        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, w, cx| {
                            if let Some(next) = disclosure_key(
                                &event.keystroke.key,
                                event.keystroke.modifiers.modified(),
                                open,
                                true,
                            ) && this.expand_sidebar_folder(&key_id, next, cx)
                            {
                                w.prevent_default();
                                cx.stop_propagation();
                            }
                        }))
                        .on_click({
                            let click = click.clone();
                            move |event, w, cx| click(event, w, cx)
                        });
                    Some(
                        Description::new(
                            ("folder-disclosure", item.row.folder),
                            Role::Button,
                            format!("{label} {}", f.name),
                        )
                        .reveal_in(&self.sidebar.focus_scroll())
                        .properties(|node| node.set_expanded(open))
                        .focused_with(focus)
                        .click(click)
                        .wrap(caret)
                        .into_any_element(),
                    )
                } else {
                    None
                };
                let place = self.place(
                    item.row.folder + next_id,
                    f.root.clone(),
                    f.name.clone(),
                    PlaceKind::Connected {
                        item: &item,
                        activity: item.activity(&self.sidebar.folders, &activity),
                    },
                    window,
                    cx,
                );
                let row = column()
                    .relative()
                    .w_full()
                    .flex_shrink_0()
                    .when_some(arrival, |row, (_, y)| {
                        row.paint_transform(gpui::PaintTransform::new(
                            1.,
                            gpui::point(gpui::Pixels::ZERO, gpui::Pixels::from(y)),
                            gpui::point(0., 0.),
                        ))
                    })
                    .child(place)
                    .children(gutter.map(|caret| NavRow::caret(caret, item.row.depth)));
                let parent_id = self
                    .sidebar
                    .tree
                    .parent_id(&self.sidebar.folders, &f.id)
                    .map(str::to_owned);
                let row = self.sidebar_item_drop_zone(
                    ui,
                    layout::SidebarItemKey::Connected {
                        id: f.id.clone(),
                        parent: parent_id,
                    },
                    f.name.clone(),
                    dragging,
                    row,
                    cx,
                );
                let slot = column()
                    .flex_none()
                    .w(content_width)
                    .min_w_0()
                    .when_some(arrival, |slot, (height, _)| {
                        slot.h(ui.metrics.nav_row() * height)
                            .overflow_hidden()
                            .opacity(height)
                    })
                    .when_some(
                        capture_rows
                            .then(|| self.sidebar.motion.capture(&f.id))
                            .flatten(),
                        |slot, paint| slot.capture_paint(paint),
                    )
                    .child(row);
                folders = folders.child(slot);
            }
            folders = folders.children(self.sidebar.motion.exits(None, sidebar_time));
        }
        let standard_section = Some(
            self.sidebar_section_drop_zone(
                ui,
                layout::SidebarSection::Standard,
                dragging,
                Description::new("sidebar-standard", Role::Group, "Standard Folders")
                    .wrap(standard),
                cx,
            )
            .into_any_element(),
        );
        let connected_section = Some(
            self.sidebar_section_drop_zone(
                ui,
                layout::SidebarSection::Connected,
                dragging,
                Description::new("sidebar-connected", Role::Group, "Connected Folders")
                    .wrap(folders.children(self.chrome.tour.mark(tour::Step::Folders, cx))),
                cx,
            )
            .into_any_element(),
        );
        let drives_section = Some(
            self.sidebar_section_drop_zone(
                ui,
                layout::SidebarSection::Drives,
                dragging,
                self.sidebar_drives(
                    content_width,
                    layout.is_folded(layout::SidebarSection::Drives),
                    dragging,
                    cx,
                ),
                cx,
            )
            .into_any_element(),
        );
        let chats_section = if let Some(chats) =
            self.sidebar_chats(frame_time, content_width, window, cx)
        {
            let section = chats
                .children(self.chrome.tour.mark(tour::Step::Chats, cx))
                .when_some(self.sidebar.chat_exit.mounted(), |section, paint| {
                    section.capture_paint(paint)
                });
            Some(
                self.sidebar_section_drop_zone(
                    ui,
                    layout::SidebarSection::Chats,
                    dragging,
                    Description::new("sidebar-chats-section", Role::Group, "Chats").wrap(section),
                    cx,
                )
                .into_any_element(),
            )
        } else {
            self.sidebar
                .chat_exit
                .departing(window)
                .map(IntoElement::into_any_element)
        };
        let mut standard_section = standard_section;
        let mut connected_section = connected_section;
        let mut drives_section = drives_section;
        let mut chats_section = chats_section;
        for section in layout.sections {
            let slot = match section {
                layout::SidebarSection::Drives => drives_section.take(),
                layout::SidebarSection::Standard => standard_section.take(),
                layout::SidebarSection::Connected => connected_section.take(),
                layout::SidebarSection::Chats => chats_section.take(),
            };
            body = body.children(slot);
        }
        let sidebar = column()
            .flex_shrink_0()
            .w(sidebar_width)
            .h_full()
            .bg(crate::appearance::sidebar_color())
            .map(|pane| with_separator(pane, Placement::Right))
            .child(crate::controls::scroll_pane(
                "sidebar-places-scrollbar",
                body.min_h_0(),
                &self.sidebar.places_scroll,
                self.focus.clone(),
                rgb(Color::Sidebar),
            ))
            .child(
                column()
                    .flex_shrink_0()
                    .px(tokens::SIDEBAR_INSET)
                    .pt(tokens::SPACE_6)
                    .pb(tokens::SPACE_12)
                    .child(
                        column()
                            .id("sidebar-updates")
                            // Show the disclosure and three complete rows even
                            // with large text in the shortest supported window.
                            .max_h(
                                (window.viewport_size().height * 0.36)
                                    .max(ui.metrics.nav_row() * 4.),
                            )
                            .overflow_y_scroll()
                            .child(updates::footer(
                                f32::from(sidebar_width),
                                &mut self.sidebar.updates,
                                window,
                                cx,
                            )),
                    )
                    .child(
                        Description::new("sidebar-settings", Role::Button, "Settings")
                            .press(
                                NavRow::render(
                                    ui,
                                    "settings-sidebar",
                                    NavRowKind::Footer,
                                    false,
                                    place_icon("settings"),
                                    ui.ellipsis("Settings", tokens::Text::Body),
                                )
                                .relative()
                                .children(self.chrome.tour.mark(tour::Step::Settings, cx)),
                                cx.listener(|this, _, _, cx| {
                                    crate::settings::open(
                                        this.state.clone(),
                                        this.nav.folder.clone(),
                                        crate::settings::Page::Appearance,
                                        cx,
                                    )
                                }),
                            )
                            .inset_focus(),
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
    description
        .press(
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
        .inset_focus()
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

/// The folder tree and per-window sidebar interaction state.
pub(super) struct SidebarState {
    pub(super) places_scroll: gpui::ScrollHandle,
    pub(crate) chats_list: crate::sidebar_chats::ChatList,
    pub(crate) styles: std::collections::HashMap<String, FolderStyle>,
    pub(crate) chat_roots: Vec<(String, PathBuf)>,
    pub(crate) chat_watches: std::collections::HashMap<PathBuf, gpui::Task<()>>,
    pub(crate) chat_scan: u64,
    pub(crate) chats_read: Option<std::time::Instant>,
    pub(crate) chats: Vec<SidebarChat>,
    pub(crate) standard: Vec<(PathBuf, String, &'static str)>,
    pub(crate) tree: sidebar::FolderTree,
    pub(crate) activity: sidebar::FolderActivity,
    pub(crate) motion: motion::FolderSidebarMotion,
    pub(crate) updates: sidebar::UpdateCards,
    pub(crate) chat_exit: motion::CollapsingPaint,
    pub(crate) folder_focus: HashMap<String, FocusHandle>,
    pub(crate) location: Option<PathBuf>,
    pub(crate) folders: Vec<ConnectedFolder>,
    pub(crate) pending_drives: BTreeSet<String>,
    pub(super) section_drop: Option<(layout::SidebarSection, layout::DropEdge)>,
    pub(super) item_drop: Option<(layout::SidebarItemKey, layout::DropEdge)>,
}

impl SidebarState {
    pub(super) fn focus_scroll(&self) -> crate::semantics::FocusScroll {
        crate::semantics::FocusScroll::Pane(self.places_scroll.clone())
    }

    pub(super) fn new(state: &Path) -> Self {
        Self {
            places_scroll: gpui::ScrollHandle::new(),
            chats_list: crate::sidebar_chats::ChatList::load(state),
            styles: Default::default(),
            chat_roots: Default::default(),
            chat_watches: Default::default(),
            chat_scan: Default::default(),
            chats_read: Default::default(),
            chats: Default::default(),
            standard: standard_folders(),
            tree: Default::default(),
            activity: Default::default(),
            motion: Default::default(),
            updates: Default::default(),
            chat_exit: Default::default(),
            folder_focus: HashMap::new(),
            location: None,
            folders: Vec::new(),
            pending_drives: Default::default(),
            section_drop: None,
            item_drop: None,
        }
    }
}

impl FileManager {
    pub(crate) fn replace_folders(
        &mut self,
        folders: Vec<ConnectedFolder>,
        cx: &mut Context<Self>,
    ) -> bool {
        let changed = self.sidebar.replace_folders(folders, cx);
        if changed {
            self.browser.icons.set_membership(&self.sidebar.folders);
        }
        changed
    }
}

impl SidebarState {
    pub(super) fn rebuild_tree(&mut self, cx: &mut App) {
        let order = cx
            .try_global::<layout::SidebarLayout>()
            .map(|layout| layout.0.connected_order.as_slice())
            .unwrap_or_default();
        self.tree = FolderTree::new_ordered(&self.folders, order);
        self.folder_focus = self
            .tree
            .parent_indices()
            .map(|index| {
                let id = &self.folders[index].id;
                let focus = self
                    .folder_focus
                    .remove(id)
                    .unwrap_or_else(|| cx.focus_handle());
                (id.clone(), focus)
            })
            .collect();
    }

    fn replace_folders(&mut self, folders: Vec<ConnectedFolder>, cx: &mut App) -> bool {
        let same_tree = self.folders.len() == folders.len()
            && self.folders.iter().zip(&folders).all(|(before, after)| {
                before.id == after.id && before.root == after.root && before.name == after.name
            });
        self.folders = folders;
        if !same_tree {
            self.rebuild_tree(cx);
        }
        !same_tree
    }
}

pub(crate) fn standard_folders() -> Vec<(PathBuf, String, &'static str)> {
    let Some(home) = env::var_os("HOME").map(PathBuf::from) else {
        return vec![];
    };
    let mut places = Vec::new();
    #[cfg(target_os = "linux")]
    let mut configured = amplefile_platform::linux_user_directories(&home);
    for (label, icon) in [
        ("Desktop", "desktop"),
        ("Documents", "documents"),
        ("Downloads", "downloads"),
        ("Pictures", "pictures"),
    ] {
        #[cfg(target_os = "linux")]
        let path = configured.remove(icon).unwrap_or_else(|| home.join(label));
        #[cfg(not(target_os = "linux"))]
        let path = home.join(label);
        if path != home && std::fs::symlink_metadata(&path).is_ok_and(|entry| entry.is_dir()) {
            let name = places::folder_name(&path);
            places.push((path, name, icon));
        }
    }
    places.push((home.clone(), places::folder_name(&home), "home"));
    places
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
        assert_eq!(reloaded.0, std::slice::from_ref(&chosen));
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
