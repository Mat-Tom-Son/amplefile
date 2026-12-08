use crate::menus::{ContextMenuExt, MenuItems};
use crate::semantics::Description;
use accesskit::Role;
#[path = "inspector.rs"]
mod inspector;
#[path = "trash_contents.rs"]
mod trash_contents;
use super::chat::PanelTab;
use super::places::{bytes, date, kind_label};
use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::{Button, ControlFeedback, icon_button, text_button};
use amplefile_core::EntryKind;
use gpui::{
    ClickEvent, Div, ElementId, FontWeight, SharedString, Stateful, div, svg, uniform_list,
};
use gpui_component::{Disableable as _, Placement};
use gpui_component::{input::Input, tooltip::Tooltip};

pub(super) const SIDE: Color = Color::Sidebar;
const MAIN: Color = Color::Window;
const INSPECT: Color = Color::Panel;
const LINE: Color = Color::Border;
const TEXT: Color = Color::Text;
pub(super) const MUTED: Color = Color::TextMuted;
pub(super) const CONTROL: Color = Color::Button;
pub(super) const ACTIVE: Color = Color::ButtonHover;
pub(super) const BLUE: Color = Color::AccentText;

pub(super) fn row() -> Div {
    div().flex().items_center()
}
pub(super) fn column() -> Div {
    div().flex().flex_col()
}

// A one-pixel separator only needs a one-pixel draw. GPUI's bordered div
// submits pane-sized quads and clips them in the Linux fragment shader.
pub(super) fn with_separator(pane: Div, edge: Placement) -> Div {
    let pane = pane.relative();
    let line = div().absolute().bg(rgb(LINE));
    let (pane, line) = match edge {
        Placement::Left => (pane.pl(px(1.)), line.left_0().top_0().bottom_0().w(px(1.))),
        Placement::Right => (pane.pr(px(1.)), line.right_0().top_0().bottom_0().w(px(1.))),
        Placement::Top => (pane.pt(px(1.)), line.top_0().left_0().right_0().h(px(1.))),
        Placement::Bottom => (
            pane.pb(px(1.)),
            line.bottom_0().left_0().right_0().h(px(1.)),
        ),
    };
    pane.child(line)
}
pub(super) fn icon(name: &'static str, pixels: f32, color: Color) -> impl IntoElement {
    svg()
        .path(name)
        .size(px(pixels))
        .flex_shrink_0()
        .text_color(rgb(color))
}
pub(super) fn button(
    id: impl Into<ElementId>,
    label: &'static str,
    glyph: &'static str,
    active: bool,
) -> Stateful<Div> {
    icon_button(id, label, glyph, active, true)
}
fn tint(color: u32, target: u32, amount: u32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |result, s| {
        let component =
            (((color >> s) & 255) * (100 - amount) + ((target >> s) & 255) * amount) / 100;
        result | (component << s)
    })
}
pub(super) fn entry_glyph(path: &Path, folder: bool, size: f32) -> Div {
    if folder {
        glyph(true, false, size)
    } else {
        div()
            .size(px(size))
            .flex_shrink_0()
            .child(crate::file_icons::file(path, size))
    }
}

pub(super) fn glyph(folder: bool, connected: bool, n: f32) -> Div {
    styled_glyph(folder, connected, None, n)
}
pub(super) fn styled_glyph(
    folder: bool,
    connected: bool,
    style: Option<&crate::folder_panel::FolderStyle>,
    n: f32,
) -> Div {
    let shell = div().relative().w(px(n)).h(px(n * 0.82)).flex_shrink_0();
    if !folder {
        return shell.flex().justify_center().child(
            div()
                .w(px(n * 0.60))
                .h(px(n * 0.8))
                .rounded(px(n * 0.06))
                .bg(rgb(Color::DocumentPaper))
                .flex()
                .flex_col()
                .justify_end()
                .gap(px(n * 0.08))
                .p(px(n * 0.08))
                .child(div().h(px(n * 0.045)).bg(rgb(Color::DocumentRule)))
                .child(div().h(px(n * 0.09)).bg(rgb(Color::DocumentInk))),
        );
    }
    let (back, edge, front) = if let Some(s) = style {
        (
            s.color,
            tint(s.color, crate::appearance::theme::ON_ACCENT, 68),
            tint(s.color, crate::appearance::theme::ON_ACCENT, 23),
        )
    } else if connected {
        crate::appearance::theme::CONNECTED_FOLDER_ART
    } else {
        crate::appearance::theme::FOLDER_ART
    };
    shell
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(n * 0.38))
                .h(px(n * 0.26))
                .rounded(px(n * 0.05))
                .bg(gpui::rgb(back)),
        )
        .child(
            div()
                .absolute()
                .top(px(n * 0.08))
                .left_0()
                .w_full()
                .h(px(n * 0.62))
                .rounded(px(n * 0.065))
                .bg(gpui::rgb(back)),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(n * 0.62))
                .rounded(px(n * 0.065))
                .bg(gpui::rgb(front))
                .border_t(px((n * 0.026).max(1.)))
                .border_color(gpui::rgb(edge))
                .when_some(style.and_then(|s| s.icon), |d, glyph| {
                    d.flex().items_center().justify_center().child(
                        crate::connected_folder_icons::glyph(
                            glyph,
                            true,
                            n * 0.31,
                            gpui::rgb(style.map_or(
                                crate::appearance::theme::FOLDER_SYMBOL_INK,
                                |s| {
                                    tint(s.color, crate::appearance::theme::FOLDER_SYMBOL_SHADE, 24)
                                },
                            )),
                        ),
                    )
                }),
        )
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
pub(super) fn caption(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(crate::appearance::text_size() - 1.))
        .text_color(rgb(MUTED))
        .child(text.into())
}
fn worker_change_dot(index: usize, selected: bool) -> Stateful<Div> {
    div()
        .id(("worker-change", index))
        .size(px(7.))
        .flex_shrink_0()
        .rounded_full()
        .bg(if selected {
            gpui::rgb(crate::appearance::selection_text())
        } else {
            rgb(BLUE)
        })
        .tooltip(|w, cx| Tooltip::new("Changed by the Worker").build(w, cx))
}
pub(super) fn selection_marker(active: bool) -> Color {
    if active { ACTIVE } else { SIDE }
}

impl FileManager {
    pub fn columns(&self, window: &Window) -> usize {
        if self.mode == ViewMode::List {
            return 1;
        }
        let available = f32::from(window.viewport_size().width)
            - self.side_width(window)
            - if self.panel {
                self.panel_width(window)
            } else {
                0.
            };
        ((available - 16.) / 108.).floor().max(1.) as usize
    }
    fn place(
        &self,
        id: usize,
        path: PathBuf,
        label: String,
        glyph_name: &'static str,
        connected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let active = self.special.is_none() && self.path == path;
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
            .child(div().min_w_0().truncate().child(label.clone()));
        let place = crate::transfers::destination(place, drop_target, cx);
        let place = Description::new(("sidebar-place-control", id), Role::Button, label)
            .properties(|node| node.set_selected(active))
            .press(
                place,
                cx.listener(move |this, _, w, cx| this.go(path.clone(), w, cx)),
            );
        let context = self
            .folders
            .iter()
            .find(|f| connected && f.root == target)
            .cloned();
        place.context_menu(move |menu, _, _| {
            crate::folder_actions::menu(
                super::commands::place_menu(menu, view.clone(), target.clone(), true),
                view.clone(),
                context.clone(),
            )
        })
    }
    fn sidebar(&mut self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let frame_time = self.extras.branches.motion.update(window);
        let recents = self.special == Some(SpecialPlace::Recents);
        let trash = self.is_trash();
        let recent_row = Description::new("recent-place-control", Role::Button, "Recents")
            .properties(|node| node.set_selected(recents))
            .press(
                row()
                    .id("recent-place")
                    .mt(px(16.))
                    .h(px(29.))
                    .w_full()
                    .gap(px(9.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .filled_feedback(rgb(selection_marker(recents)))
                    .child(icon("history", 17., BLUE))
                    .child("Recents"),
                cx.listener(|this, _, w, cx| this.go_recent(w, cx)),
            )
            .context_menu({
                let view = cx.weak_entity();
                move |menu, _, _| {
                    menu.entry(
                        gpui_component::menu::PopupMenuItem::new("Open in New Tab").on_click({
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
            });
        let trash_row = Description::new("trash-place-control", Role::Button, "Trash")
            .properties(|node| node.set_selected(trash))
            .press(
                row()
                    .id("trash-place")
                    .h(px(29.))
                    .w_full()
                    .gap(px(9.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .filled_feedback(rgb(selection_marker(trash)))
                    .child(icon("trash", 17., BLUE))
                    .child("Trash"),
                cx.listener(|this, _, w, cx| this.go_special(SpecialPlace::Trash, w, cx)),
            )
            .context_menu(|menu, _, _| {
                menu.command("Open in New Tab", Box::new(crate::trash::OpenTrashTab))
            });
        let mut standard = column().child(section("Standard Folders"));
        for (index, (path, label, icon)) in self.standard.iter().enumerate() {
            if self.folders.iter().any(|f| f.root == *path) {
                continue;
            }
            standard =
                standard.child(self.place(index, path.clone(), label.clone(), icon, false, cx));
        }
        let mut body = column()
            .id("sidebar-places")
            .flex_1()
            .overflow_y_scroll()
            .px(px(10.))
            .pb(px(10.))
            .child(recent_row)
            .child(trash_row)
            .child(
                Description::new("standard-folders", Role::Group, "Standard Folders")
                    .wrap(standard),
            );
        let mut folders = column()
            .relative()
            .flex_shrink_0()
            .child(section("Connected Folders"));
        for (i, f) in self.folders.iter().enumerate() {
            let nested = self
                .folders
                .iter()
                .any(|p| p.root != f.root && f.root.starts_with(&p.root));
            folders = folders.child(div().w_full().flex().when(nested, |d| d.pl(px(12.))).child(
                self.place(
                    i + self.standard.len(),
                    f.root.clone(),
                    f.name.clone(),
                    "folder",
                    true,
                    cx,
                ),
            ));
        }
        let mut drives = column().child(section("Drives"));
        for (i, drive) in self.drives.rows.iter().cloned().enumerate() {
            let target = drive.clone();
            let mounted = drive.mount_point.is_some();
            let pending = self.drives.pending.contains(&drive.id);
            let name = if !mounted && target.mountable {
                format!("Mount {}", drive.name)
            } else {
                drive.name.clone()
            };
            let mut entry = row()
                .id(("drive-place", i))
                .w_full()
                .h(px(29.))
                .gap(px(8.))
                .px(px(12.))
                .rounded(px(6.))
                .child(icon("drive", 17., BLUE))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(drive.name.clone()),
                );
            if drive.ejectable && mounted {
                let name = format!("Eject {}", drive.name);
                entry = entry.child(
                    Description::new(("eject-drive-control", i), Role::Button, name)
                        .properties(|node| {
                            if pending {
                                node.set_disabled()
                            }
                        })
                        .press(
                            div()
                                .id(("eject-drive", i))
                                .rounded(px(4.))
                                .px(px(3.))
                                .control_feedback()
                                .child("⏏")
                                .tooltip(|w, cx| Tooltip::new("Eject").build(w, cx)),
                            cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.drive_action(drive.clone(), true, w, cx)
                            }),
                        ),
                );
            }
            let desc = Description::new(("drive-control", i), Role::Button, name);
            drives = if !pending && (mounted || target.mountable) {
                drives.child(desc.press(
                    entry.control_feedback(),
                    cx.listener(move |this, _, w, cx| {
                        if let Some(p) = &target.mount_point {
                            this.go(p.clone(), w, cx)
                        } else {
                            this.drive_action(target.clone(), false, w, cx)
                        }
                    }),
                ))
            } else {
                drives.child(desc.properties(|node| node.set_disabled()).wrap(entry))
            };
        }
        body = body
            .child(
                Description::new("connected-folders", Role::Group, "Connected Folders")
                    .wrap(folders.children(self.tour.mark(tour::Step::Folders, cx))),
            )
            .child(Description::new("drives", Role::Group, "Drives").wrap(drives));
        let chats = self.sidebar_chats(frame_time, cx);
        let pane = column()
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
        Description::new("file-sidebar", Role::Navigation, "Sidebar").wrap(pane)
    }
    fn toolbar_navigation(&self, cx: &Context<Self>) -> impl IntoElement {
        row().rounded_full().bg(rgb(CONTROL)).children(
            [
                (
                    "Back",
                    "back",
                    !self.direction.is_empty(),
                    Self::history_back as fn(&mut Self, &mut Window, &mut Context<Self>),
                ),
                (
                    "Forward",
                    "forward",
                    !self.forward.is_empty(),
                    Self::history_forward,
                ),
            ]
            .into_iter()
            .map(|(label, glyph, enabled, navigate)| {
                let control = icon_button(glyph, label, glyph, false, enabled);
                let description = Description::new(label, Role::Button, label);
                if enabled {
                    description
                        .press(
                            control,
                            cx.listener(move |this, _, w, cx| navigate(this, w, cx)),
                        )
                        .into_any_element()
                } else {
                    description
                        .properties(|node| node.set_disabled())
                        .wrap(control)
                        .into_any_element()
                }
            }),
        )
    }

    fn toolbar_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let label = if self.panel {
            "Hide Panel"
        } else {
            "Show Panel"
        };
        Description::new("toolbar-panel", Role::Button, label)
            .properties(|node| node.set_toggled(self.panel.into()))
            .press(
                button("panel", "Show or Hide Panel", "panel", self.panel),
                cx.listener(|this, _, _, cx| {
                    this.panel = !this.panel;
                    this.mark_current_reply_seen();
                    cx.notify()
                }),
            )
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        if self.special.is_some() {
            return row()
                .w_full()
                .h(px(55.))
                .gap(px(8.))
                .px(px(10.))
                .map(|pane| with_separator(pane, Placement::Bottom))
                .child(self.toolbar_navigation(cx))
                .child(icon(
                    if self.is_trash() { "trash" } else { "history" },
                    20.,
                    BLUE,
                ))
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.place_name()),
                )
                .when(self.is_trash(), |d| {
                    d.child(
                        Description::new("toolbar-search", Role::Button, "Search").press(
                            button("trash-search", "Search", "search", self.search.open),
                            cx.listener(|v, _, w, cx| v.toggle_search(w, cx)),
                        ),
                    )
                })
                .when(!self.is_trash(), |d| {
                    d.child(
                        Description::new("toolbar-refresh", Role::Button, "Refresh").press(
                            button("recent-refresh", "Refresh", "refresh", false),
                            cx.listener(|this, _, w, cx| this.load(w, cx)),
                        ),
                    )
                })
                .child(self.toolbar_panel(cx));
        }
        let organize = self.folder.clone();
        let target = self.path.clone();
        let view = cx.weak_entity();
        let focus = self.focus.clone();
        row()
            .w_full()
            .h(px(55.))
            .flex_shrink_0()
            .gap(px(8.))
            .px(px(10.))
            .map(|pane| with_separator(pane, Placement::Bottom))
            .child(self.toolbar_navigation(cx))
            .child(styled_glyph(
                true,
                self.folder.as_ref().is_some_and(|f| f.root == self.path),
                self.folder
                    .as_ref()
                    .filter(|f| f.root == self.path)
                    .and_then(|f| self.extras.styles.get(&f.id)),
                20.,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(15.))
                    .child(self.place_name()),
            )
            .child(
                Description::new("folder-view", Role::Group, "View").wrap(
                    row().rounded_full().bg(rgb(CONTROL)).children(
                        [
                            ("Icons", "grid", ViewMode::Icons),
                            ("List", "list", ViewMode::List),
                        ]
                        .into_iter()
                        .map(|(label, glyph, mode)| {
                            let selected = self.mode == mode;
                            Description::new(label, Role::Button, label)
                                .properties(|node| node.set_toggled(selected.into()))
                                .press(
                                    button(label, label, glyph, selected),
                                    cx.listener(move |this, _, _, cx| {
                                        this.mode = mode;
                                        this.save_view(cx);
                                        this.scroll = Default::default();
                                        cx.notify();
                                    }),
                                )
                        }),
                    ),
                ),
            )
            .child(crate::menus::MenuButton::action(
                focus.clone(),
                move |menu, _, _| {
                    crate::folder_actions::menu(
                        super::commands::place_menu(
                            menu.action_context(focus.clone()),
                            view.clone(),
                            target.clone(),
                            true,
                        ),
                        view.clone(),
                        organize.clone(),
                    )
                    .separator()
                    .command("New Folder…", Box::new(super::file_actions::NewFolder))
                    .command("Paste", Box::new(super::file_actions::PasteFiles))
                    .separator()
                    .command("Refresh", Box::new(Refresh))
                    .command("Show Hidden Files", Box::new(ShowHidden))
                },
            ))
            .child(
                Description::new("toolbar-refresh", Role::Button, "Refresh").press(
                    button("refresh", "Refresh", "refresh", false),
                    cx.listener(|this, _, w, cx| this.load(w, cx)),
                ),
            )
            .child(
                Description::new("toolbar-search", Role::Button, "Search").press(
                    button("find", "Search", "search", self.search.open),
                    cx.listener(|this, _, w, cx| this.toggle_search(w, cx)),
                ),
            )
            .child(self.toolbar_panel(cx))
    }
    fn table_columns(&self, w: &Window) -> [f32; 3] {
        let center = f32::from(w.viewport_size().width)
            - self.side_width(w)
            - if self.panel { self.panel_width(w) } else { 0. };
        let available = (center - 32.).max(1.);
        [
            available * 0.29,
            (available * 0.085).clamp(42., 94.),
            available * 0.235,
        ]
    }
    fn header(&self, window: &Window, cx: &Context<Self>) -> Div {
        let mut header = row()
            .h(px(27.))
            .px(px(8.))
            .mx(px(8.))
            .map(|pane| with_separator(pane, Placement::Bottom));
        let compact = self.compact(window);
        let [when, bytes, kind] = self.table_columns(window);
        for (i, (title, sort, width)) in [
            ("Name", Sort::Name, 0.),
            ("Date Modified", Sort::Modified, when),
            ("Size", Sort::Size, bytes),
            ("Kind", Sort::Kind, kind),
        ]
        .into_iter()
        .enumerate()
        {
            if compact && (sort == Sort::Modified || sort == Sort::Kind) {
                continue;
            }
            let label = if sort == self.sort {
                format!("{} {}", title, if self.descending { "⌄" } else { "⌃" })
            } else {
                title.to_owned()
            };
            let desc =
                Description::new(("file-sort", i), Role::ColumnHeader, title).properties(|node| {
                    if sort == self.sort {
                        node.set_sort_direction(if self.descending {
                            accesskit::SortDirection::Descending
                        } else {
                            accesskit::SortDirection::Ascending
                        });
                        node.set_description(if self.descending {
                            "Descending"
                        } else {
                            "Ascending"
                        });
                    }
                });
            header = header.child(
                desc.press(
                    div()
                        .id(("heading", i))
                        .control_feedback()
                        .when(width == 0., |d| d.flex_1().min_w_0())
                        .when(width > 0., |d| d.w(px(width)).flex_shrink_0())
                        .when(sort == Sort::Size, |d| d.pr(px(14.)).text_right())
                        .text_color(rgb(if sort == self.sort { TEXT } else { MUTED }))
                        .truncate()
                        .child(label),
                    cx.listener(move |this, _, w, cx| this.sort_by(sort, w, cx)),
                ),
            );
        }
        header
    }
    fn compact(&self, w: &Window) -> bool {
        f32::from(w.viewport_size().width)
            - self.side_width(w)
            - if self.panel { self.panel_width(w) } else { 0. }
            < 535.
    }
    fn list_entry_glyph(&mut self, entry: &FileEntry, size: f32) -> Div {
        match self.entry_icons.get(entry) {
            crate::file_icons::EntryIcon::Folder(id) => styled_glyph(
                true,
                id.is_some(),
                id.as_ref().and_then(|id| self.extras.styles.get(id)),
                size,
            ),
            crate::file_icons::EntryIcon::File(icon) => {
                div().size(px(size)).flex_shrink_0().child(icon.draw(size))
            }
        }
    }
    fn entry(&mut self, i: usize, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let file = self.entries[i].clone();
        let changed = self.worker_changed(&file.path);
        let selected = self.selected.contains(&file.path);
        let focused = self.focus.is_focused(window)
            && !crate::dialog::active(window, cx)
            && window.is_window_active();
        let grid = self.mode == ViewMode::Icons;
        let [date_width, size_width, kind_width] = self.table_columns(window);
        let folder = file.kind == EntryKind::Folder;
        let mut out = div()
            .id(("entry", i))
            .when(selected && self.tour.is_expected_folder(&file.path), |d| {
                d.relative().children(self.tour.mark(tour::Step::Open, cx))
            })
            .when(selected && focused, |d| {
                d.text_color(gpui::rgb(crate::appearance::selection_text()))
            })
            .flex()
            .min_w_0()
            .items_center()
            .rounded(px(5.))
            .overflow_hidden()
            .map(|d| {
                if selected {
                    d.filled_feedback(gpui::rgb(crate::appearance::selection_color(focused)))
                } else if !grid && i % 2 == 1 {
                    d.filled_feedback(rgb(Color::Stripe))
                } else {
                    d.control_feedback()
                }
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                let mods = event.modifiers();
                this.select(i, mods.shift, mods.control || mods.platform, w, cx);
                if let Some(path) = this.entries.get(i).map(|entry| entry.path.clone()) {
                    // Some X11 devices count clicks across top-level windows.
                    // A double-click opens only the row pressed in this view.
                    let previous = this.last_entry_click.replace(path.clone());
                    if event.click_count() == 2 && previous.as_ref() == Some(&path) {
                        this.last_entry_click = None;
                        this.open_entry(i, w, cx)
                    }
                }
            }));
        if let Some(marker) = self.accessibility.row_bounds(&file.path, cx) {
            out = out.relative().child(marker);
        }
        if grid {
            out = out
                .w(px(104.))
                .h(px(96.))
                .flex_col()
                .justify_center()
                .gap(px(7.))
                .child(self.thumbnail(&file, cx).map_or_else(
                    || self.list_entry_glyph(&file, 46.).into_any_element(),
                    |pic| {
                        gpui::img(pic)
                            .w(px(74.))
                            .h(px(48.))
                            .object_fit(gpui::ObjectFit::Contain)
                            .into_any_element()
                    },
                ))
                .child(if changed {
                    row()
                        .w(px(96.))
                        .min_w_0()
                        .justify_center()
                        .gap(px(3.))
                        .child(worker_change_dot(i, selected && focused))
                        .child(div().min_w_0().truncate().child(file.name.clone()))
                } else {
                    div().max_w(px(96.)).truncate().child(file.name.clone())
                });
        } else {
            out = out
                .h(px(crate::appearance::row_height()))
                .w_full()
                .px(px(8.))
                .child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap(px(7.))
                        .pr(px(8.))
                        .child(self.list_entry_glyph(&file, 19.))
                        .child(
                            div()
                                .min_w_0()
                                .when(!changed, |d| d.flex_1())
                                .truncate()
                                .child(file.name.clone()),
                        )
                        .when(changed, |r| {
                            r.child(worker_change_dot(i, selected && focused))
                        })
                        .when(self.special.is_some(), |d| {
                            d.child(
                                caption(
                                    file.path
                                        .parent()
                                        .map_or(String::new(), |p| p.display().to_string()),
                                )
                                .min_w_0()
                                .truncate(),
                            )
                        }),
                );
            if !self.compact(window) {
                out = out.child(
                    caption(file.modified.map(date).unwrap_or_default())
                        .when(selected && focused, |d| {
                            d.text_color(gpui::rgb(crate::appearance::selection_text()))
                        })
                        .w(px(date_width))
                        .flex_shrink_0()
                        .truncate(),
                );
            }
            out = out.child(
                caption(file.size_bytes.map(bytes).unwrap_or_else(|| "–".into()))
                    .when(selected && focused, |d| {
                        d.text_color(gpui::rgb(crate::appearance::selection_text()))
                    })
                    .w(px(size_width))
                    .flex_shrink_0()
                    .pr(px(14.))
                    .text_right()
                    .truncate(),
            );
            if !self.compact(window) {
                out = out.child(
                    caption(kind_label(&file))
                        .when(selected && focused, |d| {
                            d.text_color(gpui::rgb(crate::appearance::selection_text()))
                        })
                        .w(px(kind_width))
                        .flex_shrink_0()
                        .truncate(),
                );
            }
        }
        if !self.folders.iter().any(|f| f.root == file.path) {
            let drag = crate::transfers::Dragged::from_row(file.path.clone(), cx.weak_entity());
            out = out.on_drag(drag, |drag, _, _, cx| drag.begin(cx));
        }
        if folder {
            out = crate::transfers::destination(out, file.path.clone(), cx);
        }
        let target = file.path.clone();
        let view = cx.weak_entity();
        out.on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .context_menu(move |menu, _, cx| {
                super::commands::entry_menu(menu, view.clone(), target.clone(), file.kind, cx)
            })
            .into_any_element()
    }
    fn files(&self, window: &Window, cx: &Context<Self>) -> Div {
        let columns = self.columns(window);
        let mut area = column().flex_1().min_w_0().h_full().child(self.toolbar(cx));
        if self.is_trash() {
            return self.trash_files(area, window, cx);
        }
        if self.search.open {
            return area
                .child(self.search_results(cx))
                .child(self.path_bar(window, cx));
        }
        if self.mode == ViewMode::List {
            area = area.child(self.header(window, cx))
        }
        let mut list = column()
            .key_context("Files")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
                let key = &event.keystroke;
                if (key.key == "menu" || (key.key == "f10" && key.modifiers.shift))
                    && this.open_selected_menu(w, cx)
                {
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }))
            .flex_1()
            .min_h_0()
            .px(px(8.));
        if self.special.is_none() {
            list = crate::transfers::destination(list, self.path.clone(), cx).on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, w, cx| {
                    this.open_background_menu(event.position, w, cx);
                }),
            );
        }
        if self.entries.is_empty() {
            let message = if self.loading {
                "Loading…"
            } else if self.folder_unavailable {
                "Folder unavailable"
            } else {
                "This folder is empty."
            };
            list = list.child(
                column()
                    .m_auto()
                    .items_center()
                    .gap_2()
                    .child(caption(message))
                    .when(
                        !self.loading && !self.folder_unavailable && self.special.is_none(),
                        |empty| {
                            empty.child(text_button("empty-new-folder", "New Folder…").on_click(
                                cx.listener(|this, _, w, cx| this.new_folder_here(w, cx)),
                            ))
                        },
                    ),
            );
        } else {
            list = list.child(
                uniform_list(
                    "files",
                    self.entries.len().div_ceil(columns),
                    cx.processor(move |this, range: std::ops::Range<usize>, w, cx| {
                        if range.contains(&0) {
                            this.first_row_frame(w);
                        }
                        range
                            .map(|line| {
                                let start = line * columns;
                                let end = (start + columns).min(this.entries.len());
                                let row = row()
                                    .w_full()
                                    .children((start..end).map(|i| this.entry(i, w, cx)));
                                // X11 sends a conventional wheel detent as three lines.
                                // Pointing devices with continuous deltas keep GPUI's handling.
                                row.when(cx.compositor_name() == "X11", |row| {
                                    row.on_scroll_wheel(cx.listener(
                                        |this, event: &gpui::ScrollWheelEvent, _, cx| {
                                            let gpui::ScrollDelta::Lines(lines) = event.delta
                                            else {
                                                return;
                                            };
                                            if lines.x != 0. || lines.y.abs() != 3. {
                                                return;
                                            }
                                            let scroll = this.scroll.0.borrow();
                                            let Some(sizes) = scroll.last_item_size else {
                                                return;
                                            };
                                            let max_y = (sizes.contents.height - sizes.item.height)
                                                .max(px(0.));
                                            let old = scroll.base_handle.offset();
                                            let next =
                                                (old.y + px(40.) * lines.y).clamp(-max_y, px(0.));
                                            scroll.base_handle.set_offset(gpui::point(old.x, next));
                                            cx.stop_propagation();
                                            if old.y != next {
                                                cx.notify();
                                            }
                                        },
                                    ))
                                })
                            })
                            .collect()
                    }),
                )
                .track_scroll(self.scroll.clone())
                .flex_1(),
            );
        }
        area = area.child(
            list.relative()
                .child(crate::controls::scrollbar(&self.scroll)),
        );
        if let Some(error) = self.error.as_ref().or(self.operation_notice.as_ref()) {
            area = area.child(
                caption(error.clone())
                    .m(px(9.))
                    .text_color(rgb(Color::DangerText)),
            )
        }
        area.child(self.path_bar(window, cx))
    }
    fn search_results(&self, cx: &Context<Self>) -> Div {
        let mut controls = row().w_full().gap(px(5.)).px(px(8.)).py(px(5.)).child(
            div()
                .flex_1()
                .min_w_0()
                .relative()
                .child(crate::semantics::input(
                    "file-search",
                    format!("Search {}", self.place_name()),
                    &self.search.input,
                    cx,
                    Input::new(&self.search.input).w_full(),
                )),
        );
        if self.search.running {
            controls = controls.child(
                Description::new("stop-search-control", Role::Button, "Stop").press(
                    text_button("search-stop", "Stop"),
                    cx.listener(|this, _, _, cx| {
                        this.search.stopped = true;
                        cx.notify();
                    }),
                ),
            );
        } else if self.search.stopped && self.search.cursor.is_some() {
            controls = controls.child(
                Description::new("resume-search-control", Role::Button, "Keep Searching").press(
                    text_button("search-continue", "Keep Searching"),
                    cx.listener(|this, _, _, cx| this.search_files(true, cx)),
                ),
            );
        }
        controls = controls.child(
            Description::new("close-search-control", Role::Button, "Close Search").press(
                button("close-search", "Close Search", "close", false),
                cx.listener(|this, _, w, cx| this.toggle_search(w, cx)),
            ),
        );
        let mut body = column()
            .key_context("SearchFiles")
            .on_action(cx.listener(|s, _: &search::NextMatch, _, cx| {
                s.choose_search_result(cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|s, _: &search::OpenMatch, w, cx| {
                if let Some(target) = s.search.chosen.clone() {
                    s.open_search_result(target, w, cx);
                    cx.stop_propagation();
                }
            }))
            .flex_1()
            .min_h_0()
            .child(controls);
        if self.search.error.is_some() || !self.search.input.read(cx).value().trim().is_empty() {
            let text = self.search.error.clone().unwrap_or_else(|| {
                format!(
                    "{} matches{}",
                    self.search.ranked.len() + self.search.hits.len(),
                    if self.search.running {
                        " · Searching…"
                    } else if self.search.stopped {
                        " · Stopped"
                    } else if self.search.partial {
                        " · Partial results"
                    } else {
                        ""
                    }
                )
            });
            let error = self.search.error.is_some();
            body = body.child(
                Description::new(
                    "search-status",
                    if error { Role::Alert } else { Role::Status },
                    text.clone(),
                )
                .properties(|node| {
                    node.set_live(if error {
                        accesskit::Live::Assertive
                    } else {
                        accesskit::Live::Polite
                    })
                })
                .wrap(caption(text).mx(px(12.)).my(px(5.))),
            );
        }
        body.child(
            Description::new("search-results", Role::ListBox, "Search results").wrap(
                uniform_list(
                    "match-list",
                    self.search.ranked.len() + self.search.hits.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                use crate::search::HitTarget;
                                let hit = this.search.ranked.get(i).unwrap_or_else(|| {
                                    &this.search.hits[i - this.search.ranked.len()]
                                });
                                let target = hit.target.clone();
                                let dir = matches!(target, HitTarget::Folder(_));
                                let chat = matches!(target, HitTarget::Chat(_));
                                let menu_target = match &target {
                                    HitTarget::Folder(path) | HitTarget::File(path) => {
                                        Some(path.clone())
                                    }
                                    HitTarget::Chat(_) => None,
                                };
                                let view = cx.weak_entity();
                                let is_chosen = this.search.chosen.as_ref() == Some(&target);
                                let desc = Description::new(
                                    ("match-control", crate::accessibility::id(&target).0),
                                    Role::ListBoxOption,
                                    hit.title.clone(),
                                )
                                .properties(|node| {
                                    node.set_description(hit.detail.clone());
                                    node.set_selected(is_chosen);
                                });
                                let row = row()
                                    .id(("hit", i))
                                    .h(px(44.))
                                    .gap(px(9.))
                                    .px(px(12.))
                                    .when(i % 2 == 1, |d| d.bg(rgb(CONTROL)))
                                    .when(this.search.chosen.as_ref() == Some(&target), |d| {
                                        d.bg(gpui::rgb(crate::appearance::selection_color(true)))
                                            .text_color(gpui::rgb(
                                                crate::appearance::selection_text(),
                                            ))
                                    })
                                    .control_feedback()
                                    .when(!chat, |d| d.child(glyph(dir, false, 18.)))
                                    .when(chat, |d| d.child(icon("chat", 18., BLUE)))
                                    .child(
                                        column()
                                            .min_w_0()
                                            .child(div().truncate().child(hit.title.clone()))
                                            .child(caption(hit.detail.clone()).truncate()),
                                    );
                                let row = desc.press(
                                    row,
                                    cx.listener(move |this, _, w, cx| {
                                        this.open_search_result(target.clone(), w, cx);
                                    }),
                                );
                                match menu_target {
                                    Some(path) => row
                                        .context_menu(move |m, _, _| {
                                            super::commands::place_menu(
                                                m,
                                                view.clone(),
                                                path.clone(),
                                                dir,
                                            )
                                        })
                                        .into_any_element(),
                                    None => row.into_any_element(),
                                }
                            })
                            .collect()
                    }),
                )
                .track_scroll(self.search.scroll.clone())
                .flex_1(),
            ),
        )
    }
    fn first_row_frame(&mut self, window: &Window) {
        let Some(marker) = self.ready_marker.take() else {
            return;
        };
        let evidence = serde_json::json!({"folder":self.path,"count":self.entries.len(),"first":self.entries[0].name});
        window.on_next_frame(move |_, _| {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&marker)
            {
                Ok(file) => {
                    let _ = serde_json::to_writer(file, &evidence);
                }
                Err(e) => eprintln!(
                    "Could not create benchmark readiness file {}: {e}",
                    marker.display()
                ),
            }
        });
    }
}

impl FileManager {
    fn info(&mut self, width: f32, disclosure: f32, cx: &mut Context<Self>) -> Div {
        if self.is_trash() {
            return self.trash_info(width, cx);
        }
        if self.special.is_some() {
            return self.recents_info();
        }
        if self.selected.len() > 1 {
            return self.selection_info();
        }
        if let Some(path) = self.selected.first()
            && let Some(entry) = self
                .entries
                .iter()
                .find(|entry| entry.path == *path)
                .cloned()
        {
            return self.entry_info(&entry, width, cx);
        }
        let connected = self
            .folder
            .as_ref()
            .is_some_and(|folder| folder.root == self.path);
        if !connected && self.can_connect_here() {
            return self.entry_info(
                &FileEntry {
                    name: self.place_name(),
                    path: self.path.clone(),
                    kind: EntryKind::Folder,
                    size_bytes: None,
                    modified: None,
                },
                width,
                cx,
            );
        }
        let style = self
            .folder
            .as_ref()
            .filter(|_| connected)
            .and_then(|f| self.extras.styles.get(&f.id));
        let mut content = column()
            .w_full()
            .items_center()
            .px(px(16.))
            .pt(px(32.))
            .child(styled_glyph(true, connected, style, 108.))
            .child(
                row()
                    .w_full()
                    .justify_center()
                    .mt(px(22.))
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.place_name()),
            )
            .child(
                row()
                    .gap(px(6.))
                    .mt(px(3.))
                    .mb(px(16.))
                    .justify_center()
                    .child(caption(places::item_count(self.entries.len())))
                    .child(caption("·"))
                    .child(self.size_value(&self.path, cx)),
            );
        if connected {
            let mut controls = row().w_full().gap(px(6.)).justify_center();
            if self
                .smart
                .status
                .as_ref()
                .is_some_and(|status| status.master_enabled)
            {
                controls = controls.child(self.smart_search_tile(cx));
            }
            if let Some(e) = &self.smart.error {
                content = content.child(caption(e.clone()));
            }
            controls = controls.child(
                text_button("customize-connected-folder", "Customize")
                    .flex_1()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = this.folder.clone() {
                            crate::customize::open(f, this.state.clone(), cx)
                        }
                    })),
            );
            content = content.child(controls);
            let templates = self.suggested_automations();
            if !templates.is_empty() {
                let automations = column().w_full().mt(px(10.)).child(
                    row()
                        .id("automation-disclosure")
                        .justify_between()
                        .control_feedback()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Automations")
                        .child(crate::motion::disclosure_chevron(disclosure))
                        .on_click(cx.listener(|v, _, _, cx| v.toggle_automation_list(cx))),
                );
                let total_height = templates.len() as f32 * 37.;
                let mut body = column().w_full().gap(px(5.)).pt(px(5.));
                for (i, t) in templates.into_iter().enumerate() {
                    if disclosure == 0. {
                        break;
                    }
                    let template = t.clone();
                    let enabled = t["enabled"].as_bool().unwrap_or(false);
                    let title = t["title"].as_str().unwrap_or("Automation").to_string();
                    body = body.child(
                        row()
                            .id(("template", i))
                            .w_full()
                            .h(px(32.))
                            .px(px(10.))
                            .rounded(px(7.))
                            .filled_feedback(rgb(CONTROL))
                            .justify_between()
                            .child(title)
                            .child(
                                row()
                                    .w(px(34.))
                                    .h(px(19.))
                                    .px(px(2.))
                                    .rounded_full()
                                    .when(enabled, |d| d.justify_end())
                                    .bg(rgb(if enabled { Color::SwitchOn } else { ACTIVE }))
                                    .child(div().size(px(15.)).rounded_full().bg(rgb(TEXT))),
                            )
                            .when(!self.extras.templates_collapsed, |r| {
                                r.on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_template(template.clone(), !enabled, cx)
                                }))
                            }),
                    );
                }
                content = content.child(
                    automations.child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .h(px(total_height * disclosure))
                            .child(body.opacity(disclosure)),
                    ),
                );
            }
        }
        content
    }

    pub(super) fn inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let hint = self.composer_hint();
        if self.chat.refs.placeholder != hint {
            self.chat.refs.placeholder = hint.clone();
            self.chat
                .input
                .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        }
        let frame = self.panel_motion.sample(
            Some(self.chat.tab),
            !self.extras.templates_collapsed,
            window,
        );
        let tab = self.chat.tab;
        let connected = self.folder.is_some() || self.agent;
        let tab_width = (self.panel_width(window) - 28.).clamp(4., 240.);
        let mut view = frame
            .arrival
            .apply(column())
            .overflow_x_hidden()
            .w(px(self.panel_width(window)))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(INSPECT))
            .when(!self.agent, |pane| with_separator(pane, Placement::Left))
            .when(
                !self.agent && self.folder.is_some() && tab != PanelTab::Chat,
                |d| {
                    d.child(
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .p(px(14.))
                            .child(self.inspector_tabs(tab_width, frame.thumb, cx)),
                    )
                },
            )
            .when(
                !self.agent && tab == PanelTab::Chat && self.chat.child.is_none(),
                |d| d.child(self.worker_chat_header(cx)),
            )
            .when(self.agent, |d| d.w_full());
        if let Some(child) = self
            .selected_child()
            .cloned()
            .filter(|_| tab == PanelTab::Chat)
        {
            let parent = self.parent_chat_title(&child);
            let depth = self
                .extras
                .branches
                .find(&child.folder, &child.parent)
                .is_some();
            view = view
                .when(!self.agent, |view| {
                    view.child(
                        row().h(px(38.)).px(px(8.)).gap(px(4.)).child(
                            Button::new("back-from-child")
                                .ghost()
                                .compact()
                                .child(icon("back", 14., MUTED))
                                .label(parent)
                                .on_click(cx.listener(|v, _, w, cx| v.chat_back(w, cx))),
                        ),
                    )
                })
                .child(
                    column()
                        .px(px(12.))
                        .gap(px(3.))
                        .when(!self.agent, |column| {
                            column.child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(child.title.clone()),
                            )
                        })
                        .child(caption(self.child_meta(&child))),
                )
                .children(self.child_links(cx));
            if let Some((task, key)) = &child.native {
                let current = self
                    .chat
                    .turns
                    .iter()
                    .find(|t| t.request.id == *task)
                    .and_then(|t| t.native_children.iter().find(|n| n.id == *key));
                let mut steps = column()
                    .id("native-child-steps")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(12.))
                    .gap(px(9.));
                if let Some(current) = current {
                    if !current.prompt.is_empty() {
                        steps = steps
                            .child(caption("Assignment"))
                            .child(current.prompt.clone());
                    }
                    for step in &current.steps {
                        steps = steps
                            .child(caption(step.title.clone()))
                            .child(step.text.clone());
                    }
                    if current.steps.is_empty() {
                        steps = steps.child(caption("No steps recorded yet."));
                    }
                } else {
                    steps = steps.child(caption(if self.chat.opening {
                        "Loading Chat…"
                    } else {
                        "No steps recorded yet."
                    }));
                }
                view = view
                    .child(steps)
                    .children(self.interaction_form(window, cx));
            } else {
                view = view
                    .child(self.transcript(window, cx))
                    .children(self.question_cards(cx));
            }
            return view.child(div().px(px(12.)).py(px(8.)).child(caption(if depth {
                "Follow up in the original Chat."
            } else {
                "Follow up in the parent Chat."
            })));
        }
        match tab {
            PanelTab::Info => {
                let mut info = column()
                    .id("folder-info")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll();
                if self.extras.setup_offer && self.folder.is_some() && !self.agent {
                    info = info.child(self.setup_offer_card(cx));
                }
                let width = self.panel_width(window);
                let content = self.info(width, frame.disclosure, cx);
                let connect = self.connect_card(cx);
                view = view.child(frame.page.apply(info.child(content).children(connect)));
            }
            PanelTab::Chat => {
                view = view
                    .children(self.child_links(cx))
                    .child(frame.page.apply(self.transcript(window, cx)));
                view = view.children(self.work_progress(cx));
                if let Some(cards) = self.question_cards(cx) {
                    view = view.child(cards);
                }
            }
            PanelTab::History => {
                view = view.child(frame.page.apply(self.history_contents(cx)));
            }
        }
        if let Some(error) = &self.chat.error {
            view = view.child(
                row()
                    .justify_between()
                    .items_start()
                    .gap(px(8.))
                    .mx(px(12.))
                    .child(
                        caption(error.clone())
                            .min_w_0()
                            .text_color(rgb(Color::DangerText)),
                    )
                    .child(
                        Button::new("dismiss-chat-notice")
                            .compact()
                            .ghost()
                            .label("Dismiss")
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.chat.error = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        if self.chat.unavailable {
            return view;
        }
        if let Some(banner) = self.lifecycle_banner(cx) {
            return view.child(banner);
        }
        if connected {
            let mut footer = column()
                .relative()
                .w_full()
                .p(px(10.))
                .gap(px(6.))
                .when(self.agent, |footer| {
                    footer.px(px(12.)).pb(px(3.)).gap(px(2.))
                });
            if !self.agent && self.chat.tab == PanelTab::Info && !self.chat.has_message {
                for (i, label) in self.suggested_requests().into_iter().enumerate() {
                    let prompt = label.clone();
                    footer = footer.child(crate::motion::suggestion(
                        row()
                            .id(("suggestion", i))
                            .w_full()
                            .h(px(31.))
                            .gap(px(7.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .filled_feedback(rgb(ACTIVE))
                            .child(icon("chat", 13., BLUE))
                            .child(div().truncate().child(label))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.send_suggestion(prompt.clone(), w, cx)
                            })),
                        i,
                    ));
                }
            }
            footer = self.composer(footer, window, cx);
            view = view.child(footer)
        }
        view
    }
}
impl Render for FileManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.focus_model_menu(window, cx);
        self.sync_folder_suggestions(cx);
        if self.chat.tab == PanelTab::Chat {
            self.prepare_question_inputs(window, cx);
        }
        self.sync_tour(window, cx);
        self.prepare_agent_history();
        self.accessibility.update(self, window, cx);
        if self.agent {
            return crate::accessibility::file_window(self.render_agent(window, cx))
                .into_any_element();
        }
        let tour = self.tour_overlay(window, cx);
        if !self.panel {
            self.panel_motion
                .sample(None, !self.extras.templates_collapsed, window);
        }
        let panel = self.panel.then(|| self.inspector(window, cx));
        let preview = self.preview_overlay(cx);
        self.bind_file_actions(self.bind_places(row(), cx), cx)
            .capture_key_down(cx.listener(|s, e: &gpui::KeyDownEvent, w, cx| s.tour_key(e, w, cx)))
            .relative()
            .on_action(cx.listener(|this, _: &crate::preview::PreviewFile, w, cx| {
                this.show_preview(0, w, cx)
            }))
            .size_full()
            .items_start()
            .bg(rgb(MAIN))
            .text_color(rgb(TEXT))
            .font_family(crate::appearance::interface_family())
            .text_size(px(crate::appearance::text_size()))
            .on_action(cx.listener(|s, _: &OpenFolder, w, cx| s.pick(false, w, cx)))
            .on_action(cx.listener(|s, _: &ConnectExistingFolder, w, cx| s.pick(true, w, cx)))
            .on_action(
                cx.listener(|this, _: &super::search::FindFiles, w, cx| this.toggle_search(w, cx)),
            )
            .on_action(cx.listener(|this, _: &super::search::CloseSearch, w, cx| {
                if this.search.open {
                    this.toggle_search(w, cx)
                }
            }))
            .on_action(cx.listener(|v, _: &crate::file_actions::OpenTrash, w, cx| {
                v.go_special(SpecialPlace::Trash, w, cx)
            }))
            .on_action(cx.listener(|_, _: &crate::trash::OpenTrashTab, _, cx| {
                cx.emit(tabs::TabEvent::OpenSpecial(SpecialPlace::Trash))
            }))
            .on_action(cx.listener(|this, _: &Refresh, w, cx| {
                this.read_sidebar_chats(true, cx);
                this.load(w, cx)
            }))
            .on_action(cx.listener(|this, _: &Back, w, cx| this.history_back(w, cx)))
            .on_action(cx.listener(|this, _: &Forward, w, cx| this.history_forward(w, cx)))
            .on_action(cx.listener(|this, _: &Up, w, cx| {
                if this.special.is_some() {
                    if let Some(path) = this
                        .cursor
                        .and_then(|i| this.entries.get(i))
                        .map(|e| e.path.clone())
                        && let Some(parent) = path.parent()
                    {
                        this.go(parent.to_path_buf(), w, cx);
                        this.selected.insert(path);
                    }
                    return;
                }
                if let Some(parent) = this.path.parent() {
                    this.go(parent.to_owned(), w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &NextRow, w, cx| this.step(1, false, w, cx)))
            .on_action(cx.listener(|this, _: &PreviousRow, w, cx| this.step(-1, false, w, cx)))
            .on_action(cx.listener(|this, _: &ExtendDown, w, cx| this.step(1, true, w, cx)))
            .on_action(cx.listener(|this, _: &ExtendUp, w, cx| this.step(-1, true, w, cx)))
            .on_action(cx.listener(|this, _: &FirstRow, w, cx| this.select(0, false, false, w, cx)))
            .on_action(cx.listener(|this, _: &LastRow, w, cx| {
                let len = if this.is_trash() {
                    this.trash.visible.len()
                } else {
                    this.entries.len()
                };
                this.select(len.saturating_sub(1), false, false, w, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenSelection, w, cx| {
                if let Some(i) = this.cursor {
                    this.open_entry(i, w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                if this.is_trash() {
                    this.trash.select_all();
                    cx.notify();
                    return;
                }
                this.selected = this.entries.iter().map(|e| e.path.clone()).collect();
                this.refresh_item_info(cx);
                if this.chat.tab == PanelTab::History {
                    this.show_history(cx);
                }
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &ShowHidden, w, cx| {
                this.hidden = !this.hidden;
                this.load(w, cx)
            }))
            .on_action(cx.listener(|this, _: &TogglePanel, _, cx| {
                this.panel = !this.panel;
                this.mark_current_reply_seen();
                cx.notify()
            }))
            .on_action(cx.listener(|v, _: &GoToFolder, w, cx| v.open_path_sheet(w, cx)))
            .on_action(cx.listener(|v, _: &NewConnectedFolder, w, cx| {
                v.name(file_actions::NameAction::NewConnectedFolder, w, cx)
            }))
            .on_action(cx.listener(|v, _: &NewWorkerChat, w, cx| v.new_worker_message(w, cx)))
            .on_action(cx.listener(|v, _: &StopWorker, w, cx| v.stop(w, cx)))
            .on_action(cx.listener(|v, _: &GetInfo, w, cx| {
                v.panel = true;
                v.show_folder_panel(false, w, cx);
                v.refresh_item_info(cx);
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &ConnectFolder, w, cx| this.connect(w, cx)))
            .on_action(cx.listener(|this, _: &FocusChat, w, cx| {
                if this.folder.is_some() {
                    this.panel = true;
                    this.chat.input.update(cx, |input, cx| input.focus(w, cx));
                    cx.notify();
                }
            }))
            .child(self.sidebar(window, cx))
            .child(self.files(window, cx))
            .children(panel)
            .child(self.divider(panes::Pane::Sidebar, window, cx))
            .when(self.panel, |d| {
                d.child(self.divider(panes::Pane::Inspector, window, cx))
            })
            .children(if self.special.is_none() && !self.search.open {
                self.background_menu.render()
            } else {
                None
            })
            .children(self.drag_surface(cx))
            .children(preview)
            .children(tour)
            .into_any_element()
    }
}
