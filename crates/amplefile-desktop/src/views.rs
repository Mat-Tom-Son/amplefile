use super::chat::PanelTab;
use super::places::{bytes, date, folder_name, kind_label};
use super::*;
use crate::appearance::rgb;
use amplefile_core::EntryKind;
use gpui::{
    ClickEvent, Div, ElementId, FontWeight, SharedString, Stateful, div, svg, uniform_list,
};
use gpui_component::button::Button;
use gpui_component::menu::{ContextMenuExt, DropdownMenu};
use gpui_component::{input::Input, text::TextView, tooltip::Tooltip};

const SIDE: u32 = 0x27272a;
const MAIN: u32 = 0x202024;
const INSPECT: u32 = 0x19191d;
const LINE: u32 = 0x37373c;
const TEXT: u32 = 0xf1f1f3;
const MUTED: u32 = 0xaaaab4;
const CONTROL: u32 = 0x2e2e33;
const ACTIVE: u32 = 0x46464c;
const BLUE: u32 = 0x55adff;

fn row() -> Div {
    div().flex().items_center()
}
fn column() -> Div {
    div().flex().flex_col()
}
fn icon(name: &'static str, pixels: f32, color: u32) -> impl IntoElement {
    svg()
        .path(name)
        .size(px(pixels))
        .flex_shrink_0()
        .text_color(rgb(color))
}
fn button(
    id: impl Into<ElementId>,
    label: &'static str,
    glyph: &'static str,
    active: bool,
) -> Stateful<Div> {
    row()
        .id(id)
        .justify_center()
        .size(px(30.))
        .rounded_full()
        .cursor_pointer()
        .bg(rgb(if active { ACTIVE } else { CONTROL }))
        .hover(|s| s.bg(rgb(ACTIVE)))
        .child(icon(glyph, 16., TEXT))
        .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
}
fn text_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    row()
        .id(id)
        .justify_center()
        .bg(rgb(CONTROL))
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(7.))
        .px(px(12.))
        .h(px(32.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(ACTIVE)))
        .child(label.into())
}
fn tint(color: u32, target: u32, amount: u32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |result, s| {
        let component =
            (((color >> s) & 255) * (100 - amount) + ((target >> s) & 255) * amount) / 100;
        result | (component << s)
    })
}
fn glyph(folder: bool, connected: bool, n: f32) -> Div {
    styled_glyph(folder, connected, None, n)
}
fn styled_glyph(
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
                .bg(rgb(0xf2f3fa))
                .flex()
                .flex_col()
                .justify_end()
                .gap(px(n * 0.08))
                .p(px(n * 0.08))
                .child(div().h(px(n * 0.045)).bg(rgb(0xc2c5d3)))
                .child(div().h(px(n * 0.09)).bg(rgb(0x787b91))),
        );
    }
    let (back, edge, front) = if let Some(s) = style {
        (
            s.color,
            tint(s.color, 0xffffff, 68),
            tint(s.color, 0xffffff, 23),
        )
    } else if connected {
        (0xef6586, 0xffc5d0, 0xf685a0)
    } else {
        (0x368acf, 0xacddff, 0x67b6ef)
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
                .bg(rgb(back)),
        )
        .child(
            div()
                .absolute()
                .top(px(n * 0.08))
                .left_0()
                .w_full()
                .h(px(n * 0.62))
                .rounded(px(n * 0.065))
                .bg(rgb(back)),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(n * 0.62))
                .rounded(px(n * 0.065))
                .bg(rgb(front))
                .border_t(px((n * 0.026).max(1.)))
                .border_color(rgb(edge))
                .when_some(style.and_then(|s| s.icon), |d, glyph| {
                    d.flex().items_center().justify_center().child(icon(
                        glyph,
                        n * 0.31,
                        style.map_or(0xb64161, |s| tint(s.color, 0x100016, 24)),
                    ))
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
fn selection_marker(active: bool) -> u32 {
    if active { ACTIVE } else { SIDE }
}

impl FileManager {
    fn side_width(&self, window: &Window) -> f32 {
        (232. + (f32::from(window.viewport_size().width) - 1280.) * 0.25).clamp(173., 350.)
    }
    fn panel_width(&self, window: &Window) -> f32 {
        (315. + (f32::from(window.viewport_size().width) - 1280.) * 0.25).clamp(251., 460.)
    }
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
        let active = !self.recents && self.path == path;
        let target = path.clone();
        let drop_target = path.clone();
        let view = cx.weak_entity();
        let place = row()
            .id(("place", id))
            .h(px(29.))
            .w_full()
            .gap(px(9.))
            .px(px(12.))
            .rounded(px(6.))
            .cursor_pointer()
            .bg(rgb(selection_marker(active)))
            .hover(|s| s.bg(rgb(ACTIVE)))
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
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |this, _, w, cx| this.go(path.clone(), w, cx)));
        let context = self
            .folders
            .iter()
            .find(|f| connected && f.root == target)
            .cloned();
        crate::transfers::destination(place, drop_target, cx).context_menu(move |menu, _, _| {
            crate::folder_setup::menu(
                super::commands::place_menu(menu, view.clone(), target.clone(), true),
                view.clone(),
                context.clone(),
            )
        })
    }
    fn sidebar(&self, window: &Window, cx: &Context<Self>) -> Div {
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
                    .cursor_pointer()
                    .rounded(px(6.))
                    .when(self.recents, |d| d.bg(rgb(ACTIVE)))
                    .hover(|d| d.bg(rgb(ACTIVE)))
                    .child(icon("history", 17., BLUE))
                    .child("Recents")
                    .on_click(cx.listener(|this, _, w, cx| this.go_recent(w, cx)))
                    .context_menu({
                        let view = cx.weak_entity();
                        move |menu, _, _| {
                            menu.item(
                                gpui_component::menu::PopupMenuItem::new("Open in New Tab")
                                    .on_click({
                                        let view = view.clone();
                                        move |_, _, cx| {
                                            let _ = view.update(cx, |_, cx| {
                                                cx.emit(crate::tabs::TabEvent::OpenRecent)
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
                    .cursor_pointer()
                    .rounded(px(6.))
                    .hover(|d| d.bg(rgb(ACTIVE)))
                    .child(icon("trash", 17., BLUE))
                    .child("Trash")
                    .on_click(
                        cx.listener(|this, _, _, cx| super::trash::open(this.state.clone(), cx)),
                    ),
            )
            .child(section("Standard Folders"));
        for (index, (path, label, icon)) in self.standard.iter().enumerate() {
            if self.folders.iter().any(|f| f.root == *path) {
                continue;
            }
            body = body.child(self.place(index, path.clone(), label.clone(), icon, false, cx));
        }
        body = body.child(section("Connected Folders"));
        for (i, f) in self.folders.iter().enumerate() {
            let nested = self
                .folders
                .iter()
                .any(|p| p.root != f.root && f.root.starts_with(&p.root));
            body = body.child(div().w_full().flex().when(nested, |d| d.pl(px(12.))).child(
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
        body = body.child(section("Drives"));
        for (i, drive) in self.drives.rows.iter().cloned().enumerate() {
            let mut entry = row()
                .id(("drive-place", i))
                .w_full()
                .h(px(29.))
                .gap(px(8.))
                .px(px(12.))
                .rounded(px(6.))
                .hover(|d| d.bg(rgb(ACTIVE)))
                .child(icon("drive", 17., BLUE));
            let target = drive.clone();
            entry = entry.child(
                div()
                    .id(("open-drive", i))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .child(drive.name.clone())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(p) = &target.mount_point {
                            this.go(p.clone(), w, cx)
                        } else if target.mountable {
                            this.drive_action(target.clone(), false, w, cx)
                        }
                    })),
            );
            if drive.ejectable && drive.mount_point.is_some() {
                entry = entry.child(
                    div()
                        .id(("eject-drive", i))
                        .cursor_pointer()
                        .child("⏏")
                        .tooltip(|w, cx| Tooltip::new("Eject").build(w, cx))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.drive_action(drive.clone(), true, w, cx)
                        })),
                );
            }
            body = body.child(entry);
        }
        body =
            body.child(
                row()
                    .justify_between()
                    .mx(px(9.))
                    .mt(px(20.))
                    .mb(px(5.))
                    .child(caption("Chats"))
                    .when(self.folder.is_some(), |d| {
                        d.child(button("new-chat", "New Chat", "plus", false).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.open_chat(format!("conversation-{}", Uuid::new_v4()), w, cx)
                            }),
                        ))
                    }),
            );
        for (i, record) in self.extras.chats.iter().enumerate() {
            let id = record.chat.id.clone();
            let folder = record.folder.clone();
            let show_turn =
                self.folder.as_ref().is_some_and(|f| f.id == folder.id) && self.chat.id == id;
            let working = show_turn && self.chat.running().is_some();
            let question = working
                && self
                    .chat
                    .turns
                    .iter()
                    .any(|r| r.interaction.is_some() && !r.status.is_terminal());
            let status = if question {
                "Question · "
            } else if working {
                "Working · "
            } else {
                ""
            };
            body = body.child(
                row()
                    .id(("global-chat", i))
                    .h(px(42.))
                    .gap(px(8.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(ACTIVE)))
                    .child(styled_glyph(
                        true,
                        true,
                        self.extras.styles.get(&folder.id),
                        18.,
                    ))
                    .child(
                        column()
                            .min_w_0()
                            .child(div().truncate().child(record.chat.title.clone()))
                            .child(caption(format!("{status}{}", folder.name)).truncate()),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.visit_chat(folder.clone(), id.clone(), w, cx)
                    })),
            );
        }
        column()
            .flex_shrink_0()
            .w(px(self.side_width(window)))
            .h_full()
            .bg(crate::appearance::sidebar_color())
            .border_r_1()
            .border_color(rgb(LINE))
            .child(body)
            .child(
                row()
                    .id("open-agent")
                    .mx(px(11.))
                    .px(px(8.))
                    .h(px(29.))
                    .gap(px(8.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(ACTIVE)))
                    .child(icon("chat", 17., BLUE))
                    .child("AmpleFile Agent")
                    .on_click(
                        cx.listener(|this, _, _, cx| super::agent::open(this.state.clone(), cx)),
                    ),
            )
            .child(
                row()
                    .id("settings-sidebar")
                    .m(px(11.))
                    .px(px(8.))
                    .h(px(29.))
                    .gap(px(8.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(ACTIVE)))
                    .child(icon("settings", 17., BLUE))
                    .child("Settings")
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::settings::open(
                            this.state.clone(),
                            this.folder.clone(),
                            crate::settings::Page::Models,
                            cx,
                        )
                    })),
            )
    }
    fn toolbar(&self, cx: &Context<Self>) -> Div {
        if self.recents {
            return row()
                .w_full()
                .h(px(55.))
                .gap(px(8.))
                .px(px(10.))
                .border_b_1()
                .border_color(rgb(LINE))
                .child(
                    button("recent-back", "Back", "back", false)
                        .on_click(cx.listener(|this, _, w, cx| this.history_back(w, cx))),
                )
                .child(
                    button("recent-forward", "Forward", "forward", false)
                        .on_click(cx.listener(|this, _, w, cx| this.history_forward(w, cx))),
                )
                .child(icon("history", 20., BLUE))
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Recents"),
                )
                .child(
                    button("recent-refresh", "Refresh", "refresh", false)
                        .on_click(cx.listener(|this, _, w, cx| this.load(w, cx))),
                )
                .child(
                    button("recent-panel", "Show or Hide Panel", "panel", self.panel).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.panel = !this.panel;
                            cx.notify()
                        }),
                    ),
                );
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
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                row()
                    .rounded_full()
                    .bg(rgb(CONTROL))
                    .child(
                        button("back", "Back", "back", false)
                            .when(self.direction.is_empty(), |d| d.opacity(0.40))
                            .on_click(cx.listener(|this, _, w, cx| this.history_back(w, cx))),
                    )
                    .child(
                        button("forward", "Forward", "forward", false)
                            .when(self.forward.is_empty(), |d| d.opacity(0.40))
                            .on_click(cx.listener(|this, _, w, cx| this.history_forward(w, cx))),
                    ),
            )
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
                row()
                    .rounded_full()
                    .bg(rgb(CONTROL))
                    .child(
                        button("icons", "Icon View", "grid", self.mode == ViewMode::Icons)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mode = ViewMode::Icons;
                                this.save_view(cx);
                                this.scroll = Default::default();
                                cx.notify()
                            })),
                    )
                    .child(
                        button("list", "List View", "list", self.mode == ViewMode::List).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.mode = ViewMode::List;
                                this.save_view(cx);
                                this.scroll = Default::default();
                                cx.notify()
                            }),
                        ),
                    ),
            )
            .child(
                Button::new("actions")
                    .compact()
                    .label("⋯")
                    .tooltip("Actions")
                    .dropdown_menu(move |menu, _, _| {
                        crate::folder_setup::menu(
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
                        .menu("New Folder…", Box::new(super::file_actions::NewFolder))
                        .menu("New File…", Box::new(super::file_actions::NewFile))
                        .menu("Paste", Box::new(super::file_actions::PasteFiles))
                        .separator()
                        .menu("Refresh", Box::new(Refresh))
                        .menu("Show Hidden Files", Box::new(ShowHidden))
                    }),
            )
            .child(
                button("refresh", "Refresh", "refresh", false)
                    .on_click(cx.listener(|this, _, w, cx| this.load(w, cx))),
            )
            .child(
                button("find", "Search", "search", self.search.open)
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_search(w, cx))),
            )
            .child(
                button("panel", "Show or Hide Panel", "panel", self.panel).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.panel = !this.panel;
                        cx.notify()
                    },
                )),
            )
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
            .border_b_1()
            .border_color(rgb(LINE));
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
            header = header.child(
                div()
                    .id(("heading", i))
                    .cursor_pointer()
                    .when(width == 0., |d| d.flex_1().min_w_0())
                    .when(width > 0., |d| d.w(px(width)).flex_shrink_0())
                    .when(sort == Sort::Size, |d| d.pr(px(14.)).text_right())
                    .text_color(rgb(if sort == self.sort { TEXT } else { MUTED }))
                    .truncate()
                    .child(label)
                    .on_click(cx.listener(move |this, _, w, cx| this.sort_by(sort, w, cx))),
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
    fn entry(&mut self, i: usize, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let file = self.entries[i].clone();
        let selected = self.selected.contains(&file.path);
        let grid = self.mode == ViewMode::Icons;
        let [date_width, size_width, kind_width] = self.table_columns(window);
        let folder = file.kind == EntryKind::Folder;
        let mut out = div()
            .id(("entry", i))
            .when(selected, |d| {
                d.text_color(gpui::rgb(crate::appearance::selection_text()))
            })
            .flex()
            .min_w_0()
            .items_center()
            .rounded(px(5.))
            .overflow_hidden()
            .bg(rgb(if selected {
                0x365b82
            } else if !grid && i % 2 == 1 {
                0x27272b
            } else {
                MAIN
            }))
            .cursor_pointer()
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
                    || glyph(folder, false, 46.).into_any_element(),
                    |pic| {
                        gpui::img(pic)
                            .w(px(74.))
                            .h(px(48.))
                            .object_fit(gpui::ObjectFit::Contain)
                            .into_any_element()
                    },
                ))
                .child(div().max_w(px(96.)).truncate().child(file.name.clone()));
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
                        .child(glyph(folder, false, 19.))
                        .child(div().flex_1().min_w_0().truncate().child(file.name.clone()))
                        .when(self.recents, |d| {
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
                        .when(selected, |d| {
                            d.text_color(gpui::rgb(crate::appearance::selection_text()))
                        })
                        .w(px(date_width))
                        .flex_shrink_0()
                        .truncate(),
                );
            }
            out = out.child(
                caption(file.size_bytes.map(bytes).unwrap_or_else(|| "–".into()))
                    .when(selected, |d| {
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
                        .when(selected, |d| {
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
        out.context_menu(move |menu, _, _| {
            super::commands::entry_menu(menu, view.clone(), target.clone(), folder)
        })
        .into_any_element()
    }
    fn files(&self, window: &Window, cx: &Context<Self>) -> Div {
        let columns = self.columns(window);
        let mut area = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(MAIN))
            .child(self.toolbar(cx));
        if let Some(action) = &self.edits.action {
            area =
                area.child(
                    row()
                        .key_context("EntryName")
                        .gap(px(7.))
                        .p(px(8.))
                        .child(action.label())
                        .child(div().flex_1().child(Input::new(&self.edits.input)))
                        .child(
                            text_button(
                                "confirm-name",
                                if self.edits.busy {
                                    "Working…"
                                } else if matches!(action, file_actions::NameAction::GoTo) {
                                    "Go"
                                } else {
                                    "Save"
                                },
                            )
                            .on_click(cx.listener(|this, _, w, cx| this.submit_name(w, cx))),
                        )
                        .child(button("cancel-name", "Cancel", "close", false).on_click(
                            cx.listener(|this, _, w, cx| {
                                if !this.edits.busy {
                                    this.edits.action = None;
                                    this.focus.focus(w);
                                    cx.notify()
                                }
                            }),
                        )),
                );
        }
        if self.search.open {
            return area.child(self.search_results(cx));
        }
        if self.mode == ViewMode::List {
            area = area.child(self.header(window, cx))
        }
        let mut list = column()
            .key_context("Files")
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .px(px(8.));
        if !self.recents {
            list = crate::transfers::destination(list, self.path.clone(), cx);
        }
        if self.entries.is_empty() {
            list = list.child(
                caption(if self.loading {
                    "Loading…"
                } else if self.error.is_some() {
                    "Folder unavailable"
                } else {
                    "This folder is empty"
                })
                .m_auto(),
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
        area = area.child(list);
        if let Some(error) = self.error.as_ref().or(self.operation_notice.as_ref()) {
            area = area.child(caption(error.clone()).m(px(9.)).text_color(rgb(0xffa39f)))
        }
        let mut pathbar = row()
            .h(px(30.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(LINE))
            .px(px(10.))
            .gap(px(5.))
            .overflow_hidden()
            .child(icon("folder", 15., MUTED));
        let total = self.entries.len();
        let selected = self.selected.len();
        let mut status = if selected > 0 {
            format!("{selected} of {total} selected")
        } else {
            format!("{total} {}", if total == 1 { "item" } else { "items" })
        };
        if !self.recents
            && let Some(space) = &self.drive_space
        {
            status.push_str(", ");
            status.push_str(space);
        }
        let count = caption(status).ml_auto().flex_shrink_0().text_size(px(11.));
        if self.recents {
            let label = self
                .cursor
                .and_then(|i| self.entries.get(i))
                .map_or_else(|| "Recents".into(), |f| f.path.display().to_string());
            return area.child(
                pathbar
                    .child(div().min_w_0().truncate().child(label))
                    .child(count),
            );
        }
        let pieces: Vec<_> = self.path.ancestors().take(4).collect();
        for (i, p) in pieces.into_iter().rev().enumerate() {
            let path = p.to_owned();
            if i > 0 {
                pathbar = pathbar.child(icon("chevron", 10., MUTED));
            }
            pathbar = pathbar.child(
                div()
                    .id(("crumb", i))
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .cursor_pointer()
                    .truncate()
                    .child(folder_name(p))
                    .on_click(cx.listener(move |this, _, w, cx| this.go(path.clone(), w, cx))),
            );
        }
        area.child(pathbar.when(!self.loading && self.error.is_none(), |p| p.child(count)))
    }
    fn search_results(&self, cx: &Context<Self>) -> Div {
        let mut controls = row().w_full().gap(px(5.)).px(px(8.)).py(px(5.)).child(
            div()
                .flex_1()
                .min_w_0()
                .relative()
                .child(Input::new(&self.search.input).w_full())
                .children(self.accessibility.search_input_bounds(cx)),
        );
        if self.search.running {
            controls = controls.child(text_button("search-stop", "Stop").on_click(cx.listener(
                |this, _, _, cx| {
                    this.search.stopped = true;
                    cx.notify()
                },
            )));
        } else if self.search.stopped && self.search.cursor.is_some() {
            controls = controls.child(
                text_button("search-continue", "Keep Searching")
                    .on_click(cx.listener(|this, _, _, cx| this.search_files(true, cx))),
            );
        }
        controls = controls.child(
            button("close-search", "Close Search", "close", false)
                .on_click(cx.listener(|this, _, w, cx| this.toggle_search(w, cx))),
        );
        let mut body = column()
            .key_context("SearchFiles")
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
            body = body.child(caption(text).mx(px(12.)).my(px(5.)));
        }
        body.child(
            uniform_list(
                "match-list",
                self.search.ranked.len() + self.search.hits.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            use crate::search::HitTarget;
                            let hit =
                                this.search.ranked.get(i).unwrap_or_else(|| {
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
                            let row = row()
                                .id(("hit", i))
                                .h(px(44.))
                                .gap(px(9.))
                                .px(px(12.))
                                .when(i % 2 == 1, |d| d.bg(rgb(CONTROL)))
                                .cursor_pointer()
                                .when(!chat, |d| d.child(glyph(dir, false, 18.)))
                                .when(chat, |d| d.child(icon("chat", 18., BLUE)))
                                .child(
                                    column()
                                        .min_w_0()
                                        .child(div().truncate().child(hit.title.clone()))
                                        .child(caption(hit.detail.clone()).truncate()),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| match &target {
                                    HitTarget::Folder(path) => this.go(path.clone(), w, cx),
                                    HitTarget::File(path) => cx.open_with_system(path),
                                    HitTarget::Chat(id) => this.open_chat(id.clone(), w, cx),
                                }));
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
            .flex_1(),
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
    fn info(&self, cx: &Context<Self>) -> Div {
        let selected = self
            .cursor
            .and_then(|i| self.entries.get(i))
            .filter(|f| self.selected.contains(&f.path));
        let multi = self.selected.len() > 1;
        let is_folder = selected.is_none_or(|f| f.kind == EntryKind::Folder);
        let connected =
            selected.is_none() && self.folder.as_ref().is_some_and(|f| f.root == self.path);
        let name = if multi {
            format!("{} items selected", self.selected.len())
        } else {
            selected.map_or_else(|| self.place_name(), |f| f.name.clone())
        };
        let detail = if multi {
            let size = self
                .entries
                .iter()
                .filter(|e| self.selected.contains(&e.path))
                .filter_map(|e| e.size_bytes)
                .sum();
            format!("{} in files", bytes(size))
        } else {
            selected.map_or_else(|| format!("{} items", self.entries.len()), kind_label)
        };
        let mut content = column()
            .items_center()
            .px(px(16.))
            .pt(px(30.))
            .gap(px(7.))
            .child(styled_glyph(
                is_folder,
                connected,
                self.folder
                    .as_ref()
                    .filter(|_| connected)
                    .and_then(|f| self.extras.styles.get(&f.id)),
                94.,
            ))
            .child(
                div()
                    .mt(px(18.))
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center()
                    .child(name),
            );
        let mut summary = row().gap(px(6.)).justify_center().child(caption(detail));
        if is_folder && !multi && !self.recents {
            let path = selected.map_or_else(|| self.path.clone(), |f| f.path.clone());
            let label = self
                .measured
                .as_ref()
                .filter(|(p, _)| p == &path)
                .map_or("Calculate Size", |(_, s)| s.as_str())
                .to_owned();
            summary = summary.child(caption("·")).child(
                div()
                    .id("measure-folder")
                    .cursor_pointer()
                    .text_color(rgb(BLUE))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.measure(path.clone(), cx))),
            );
        }
        content = content.child(summary);
        if connected && !multi {
            let mut controls = row().w_full().gap(px(6.)).justify_center();
            if let Some(s) = &self.smart.status {
                let enabled = s.enabled;
                controls = controls.child(
                    text_button(
                        "smart-search",
                        if self.smart.busy {
                            "Updating…"
                        } else if enabled {
                            "Smart Search On"
                        } else {
                            "Smart Search Off"
                        },
                    )
                    .flex_1()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_smart_search(Some(!enabled), cx)
                    })),
                );
                if enabled {
                    content = content.child(
                        row()
                            .gap(px(5.))
                            .child(caption(format!("{} files indexed", s.files.unwrap_or(0))))
                            .child(
                                button("refresh-index", "Refresh Smart Search", "refresh", false)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.update_smart_search(None, cx)
                                    })),
                            ),
                    );
                }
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
            if !self.extras.templates.is_empty() {
                let mut automations = column().w_full().mt(px(10.)).gap(px(5.)).child(
                    row()
                        .id("automation-disclosure")
                        .justify_between()
                        .cursor_pointer()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Automations")
                        .child(icon("chevron", 12., MUTED))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.extras.show_all_templates = !this.extras.show_all_templates;
                            cx.notify()
                        })),
                );
                for (i, t) in self.extras.templates.iter().enumerate() {
                    let Some(id) = t["templateId"].as_str().map(str::to_owned) else {
                        continue;
                    };
                    let enabled = t["enabled"].as_bool().unwrap_or(false);
                    let relevant = id == "weekly-tidy"
                        || (id == "organize-new-files"
                            && ["downloads", "inbox"]
                                .contains(&folder_name(&self.path).to_ascii_lowercase().as_str()))
                        || (id == "screenshots"
                            && self
                                .entries
                                .iter()
                                .any(|f| f.name.to_ascii_lowercase().starts_with("screenshot")));
                    if !enabled && !self.extras.show_all_templates && !relevant {
                        continue;
                    }
                    let title = t["title"].as_str().unwrap_or(&id).to_string();
                    automations = automations.child(
                        row()
                            .id(("template", i))
                            .w_full()
                            .h(px(32.))
                            .px(px(10.))
                            .rounded(px(7.))
                            .bg(rgb(CONTROL))
                            .cursor_pointer()
                            .justify_between()
                            .child(title)
                            .child(
                                row()
                                    .w(px(34.))
                                    .h(px(19.))
                                    .px(px(2.))
                                    .rounded_full()
                                    .when(enabled, |d| d.justify_end())
                                    .bg(rgb(if enabled { 0x3486d8 } else { ACTIVE }))
                                    .child(div().size(px(15.)).rounded_full().bg(rgb(TEXT))),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_template(id.clone(), !enabled, cx)
                            })),
                    );
                }
                content = content.child(automations);
            }
        }
        if let Some(entry) = selected.filter(|_| !multi) {
            let mut rows = column().w_full().mt(px(22.)).gap(px(9.));
            for (label, value) in [
                ("Size", entry.size_bytes.map(bytes)),
                ("Modified", entry.modified.map(date)),
            ] {
                if let Some(value) = value {
                    rows = rows.child(row().justify_between().child(caption(label)).child(value));
                }
            }
            for (label, value) in &self.item_info.rows {
                rows = rows.child(
                    row()
                        .justify_between()
                        .gap(px(8.))
                        .child(caption(*label))
                        .child(div().min_w_0().truncate().child(value.clone())),
                );
            }
            content = content.child(rows)
        }
        content
    }
    fn measure(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self
            .measured
            .as_ref()
            .is_some_and(|(p, s)| p == &path && s == "Calculating…")
        {
            return;
        }
        self.measured = Some((path.clone(), "Calculating…".into()));
        let measured = path.clone();
        let work = cx
            .background_executor()
            .spawn(async move { amplefile_core::measure_folder_size(&measured) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if !this.measured.as_ref().is_some_and(|(p, _)| p == &path) {
                    return;
                }
                match result {
                    Ok(size) => {
                        this.measured = Some((
                            path,
                            format!(
                                "{}{}",
                                if size.complete { "" } else { "At least " },
                                bytes(size.bytes)
                            ),
                        ))
                    }
                    Err(e) => {
                        this.measured = None;
                        this.error = Some(e.to_string())
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn model_picker(&self, cx: &Context<Self>) -> Div {
        let picker = &self.chat.models;
        let mut view = column()
            .bg(rgb(CONTROL))
            .rounded(px(9.))
            .p(px(7.))
            .gap(px(5.))
            .child(
                row().justify_between().child("AI Models").child(
                    button("reload-models", "Refresh Models", "refresh", false)
                        .on_click(cx.listener(|this, _, w, cx| this.show_models(true, w, cx))),
                ),
            )
            .child(Input::new(&picker.filter));
        let mut scopes = row().gap(px(4.));
        for (i, (label, worker)) in [
            ("This Chat", false),
            (
                if self.agent {
                    "AmpleFile Agent"
                } else {
                    "This Worker"
                },
                true,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            scopes = scopes.child(
                text_button(("model-scope", i), label)
                    .flex_1()
                    .when(picker.worker_scope == worker, |d| d.bg(rgb(ACTIVE)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chat.models.worker_scope = worker;
                        cx.notify()
                    })),
            );
        }
        view = view.child(scopes);
        if picker.loading {
            return view.child(caption("Loading Models…"));
        }
        let mut options = column()
            .id("model-options")
            .max_h(px(235.))
            .overflow_y_scroll();
        let query = picker.filter.read(cx).value().to_lowercase();
        for (hi, app) in picker.catalog.iter().enumerate() {
            let mut group = column();
            let mut found = false;
            for (i, m) in app.models.iter().enumerate() {
                if !query.is_empty()
                    && !format!("{} {} {}", app.status.harness.label(), m.name, m.id)
                        .to_lowercase()
                        .contains(&query)
                {
                    continue;
                }
                found = true;
                let choice = amplefile_engine::ModelChoice {
                    id: app.status.harness,
                    model: m.id.clone(),
                    thinking: None,
                };
                let selected = picker
                    .selected
                    .as_ref()
                    .is_some_and(|c| c.id == choice.id && c.model == choice.model);
                let action = choice.clone();
                group =
                    group.child(
                        row()
                            .id((SharedString::from(format!("model-{hi}")), i))
                            .h(px(27.))
                            .px(px(6.))
                            .cursor_pointer()
                            .hover(|d| d.bg(rgb(ACTIVE)))
                            .child(div().flex_1().min_w_0().truncate().child(m.name.clone()))
                            .when(selected, |d| d.child(icon("check", 14., BLUE)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose_model(action.clone(), cx)
                            })),
                    );
                if selected && let Some(reasoning) = &m.reasoning {
                    for (n, level) in reasoning.levels.iter().enumerate() {
                        let mut action = choice.clone();
                        action.thinking = Some(level.clone());
                        group = group.child(
                            row()
                                .id((SharedString::from(format!("effort-{hi}-{i}")), n))
                                .pl(px(14.))
                                .h(px(24.))
                                .gap(px(6.))
                                .cursor_pointer()
                                .child(caption(level.clone()))
                                .when(
                                    picker.selected.as_ref().and_then(|c| c.thinking.as_ref())
                                        == Some(level),
                                    |d| d.child(icon("check", 13., BLUE)),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.choose_model(action.clone(), cx)
                                })),
                        );
                    }
                }
            }
            if found || (query.is_empty() && app.models.is_empty()) {
                options = options
                    .child(
                        caption(app.status.harness.label())
                            .mt(px(6.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(group);
                if app.models.is_empty() {
                    options = options.child(
                        caption(app.status.detail.clone().unwrap_or_else(|| {
                            match app.status.readiness {
                                amplefile_engine::HarnessReadiness::NotInstalled => "Not Installed",
                                amplefile_engine::HarnessReadiness::Unavailable => "Unavailable",
                                amplefile_engine::HarnessReadiness::Connected
                                | amplefile_engine::HarnessReadiness::ProtocolReady => {
                                    "No Models Available"
                                }
                                amplefile_engine::HarnessReadiness::SignInNeeded => {
                                    "Sign In Needed"
                                }
                            }
                            .into()
                        }))
                        .pl(px(6.)),
                    );
                }
            }
        }
        view = view.child(options);
        if let Some(e) = &picker.error {
            view = view.child(caption(e.clone()));
        }
        view
    }
    fn transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        use crate::transcript::{FirstMessage, LastMessage, PageDownMessages, PageUpMessages};
        self.chat.transcript.update_appearance(&self.chat.turns);
        let focus = self.chat.transcript.focus.clone();
        let mut log = column()
            .id("transcript")
            .flex_1()
            .min_h_0()
            .key_context("ChatTranscript")
            .track_focus(&focus)
            .on_action(cx.listener(|this, _: &FirstMessage, _, cx| {
                this.chat.transcript.first();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &LastMessage, _, cx| {
                this.chat.transcript.end();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageUpMessages, w, cx| {
                this.chat.transcript.page(-w.viewport_size().height * 0.65);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageDownMessages, w, cx| {
                this.chat.transcript.page(w.viewport_size().height * 0.65);
                cx.notify();
            }));
        if self.chat.transcript.virtualized() {
            let list = gpui::list(
                self.chat.transcript.list.clone(),
                cx.processor(|this, i, w, cx| this.transcript_line(i, w, cx)),
            )
            .flex_1()
            .min_h_0();
            log.child(list)
        } else {
            log = log
                .track_scroll(&self.chat.transcript.compact_scroll)
                .overflow_y_scroll()
                .py(px(4.));
            for i in 0..self.chat.transcript.len() {
                log = log.child(self.transcript_line(i, window, cx));
            }
            log
        }
    }
    fn transcript_line(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use crate::transcript::Line;
        let wrap = column()
            .w_full()
            .max_w(px(crate::appearance::chat_width()))
            .mx_auto()
            .px(px(12.))
            .py(px(5.));
        let Some(line) = self.chat.transcript.line(index) else {
            return wrap.into_any_element();
        };
        let mut pictures = Vec::<amplefile_engine::ChatToolImage>::new();
        let text = match line {
            Line::Portable(i) => {
                let m = &self.chat.messages[i];
                pictures.extend(
                    crate::chat_pictures::portable(m)
                        .filter_map(|item| serde_json::from_value(item.clone()).ok()),
                );
                (m.id.clone(), m.role == "user", m.content.clone())
            }
            Line::Prompt(i) => {
                let t = &self.chat.turns[i];
                (t.user_message_id(), true, t.request.prompt.clone())
            }
            Line::Reply(i) => {
                let t = &self.chat.turns[i];
                (t.assistant_message_id(), false, t.reply.clone())
            }
            Line::Error(i) => {
                let t = &self.chat.turns[i];
                (
                    format!("{}-error", t.request.id),
                    false,
                    t.error.clone().unwrap_or_default(),
                )
            }
            Line::Working(i) => {
                let t = &self.chat.turns[i];
                (
                    format!("{}-working", t.request.id),
                    false,
                    format!("{} is working…", t.request.harness.label()),
                )
            }
            Line::Tool(i, j) => {
                let tool = &self.chat.turns[i].tools[j];
                if let Some(picture) = tool.image.clone() {
                    return wrap
                        .child(self.chat_picture(&tool.id, picture, cx))
                        .into_any_element();
                }
                return wrap
                    .child(caption(format!("{} · {}", tool.name, tool.status)))
                    .into_any_element();
            }
            Line::Question => {
                return wrap
                    .children(self.interaction_form(window, cx))
                    .into_any_element();
            }
        };
        use crate::appearance as style;
        use gpui_component::{ActiveTheme, text::TextViewStyle};
        let accent = self
            .folder
            .as_ref()
            .and_then(|f| self.extras.styles.get(&f.id))
            .map_or_else(style::accent_roles, |folder| {
                style::folder_roles(folder.color)
            });
        let markdown_style = TextViewStyle {
            paragraph_gap: gpui::rems(style::paragraph_gap() / f32::from(window.rem_size())),
            heading_base_font_size: px(style::reading_size()),
            highlight_theme: cx.theme().highlight_theme.clone(),
            code_block: gpui::StyleRefinement::default().font_family(style::code_family()),
            is_dark: !style::is_light(),
            ..Default::default()
        };
        let (id, user, content) = text;
        let focus = self.chat.transcript.focus.clone();
        wrap.child(
            column()
                .p(px(9.))
                .gap(px(5.))
                .rounded(px(6.))
                .when(user, |d| {
                    if style::quiet_messages() {
                        d.bg(rgb(CONTROL))
                    } else {
                        d.bg(gpui::rgb(accent.soft))
                            .text_color(gpui::rgb(accent.text))
                    }
                })
                .child(
                    caption(if user {
                        "You"
                    } else if self.agent {
                        "AmpleFile Agent"
                    } else {
                        "Worker"
                    })
                    .on_mouse_down(gpui::MouseButton::Left, move |_, w, _| focus.focus(w)),
                )
                .child(
                    TextView::markdown(gpui::SharedString::from(id.clone()), content, window, cx)
                        .style(markdown_style)
                        .font_family(style::reading_family())
                        .text_size(px(style::reading_size()))
                        .line_height(px(style::reading_leading()))
                        .selectable(true),
                ),
        )
        .children(
            pictures
                .into_iter()
                .map(|image| self.chat_picture(&id, image, cx)),
        )
        .into_any_element()
    }
    fn agent_overview(&self, cx: &Context<Self>) -> Stateful<Div> {
        let mut block = column()
            .id("agent-overview")
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(12.))
            .gap(px(9.));
        let mut header = row()
            .justify_between()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Overview"))
            .child(
                button("overview-refresh", "Refresh Overview", "refresh", false)
                    .on_click(cx.listener(|this, _, _, cx| this.read_overview(cx))),
            );
        if let Some(cursor) = self
            .overview
            .data
            .as_ref()
            .and_then(|d| {
                d["cursor"]
                    .as_str()
                    .filter(|c| !c.is_empty() && d["seen"]["popover"].as_str() != Some(*c))
            })
            .map(str::to_owned)
        {
            header = header.child(text_button("mark-seen", "Mark Seen").on_click(
                cx.listener(move |this, _, _, cx| this.mark_overview_seen(cursor.clone(), cx)),
            ));
        }
        block = block.child(header);
        if let Some(e) = &self.overview.error {
            return block.child(caption(e.clone()));
        }
        let Some(data) = &self.overview.data else {
            return block.child(caption("Loading…"));
        };
        let mut empty = true;
        for (key, label) in [
            ("needsYou", "Needs You"),
            ("running", "Running"),
            ("changes", "Recent Changes"),
        ] {
            let rows = data[key].as_array().map(Vec::as_slice).unwrap_or_default();
            if !rows.is_empty() {
                empty = false;
                block = block.child(
                    div()
                        .mt(px(6.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                );
            }
            for entry in rows {
                if let Some(text) = entry["headline"].as_str() {
                    block = block.child(
                        column()
                            .rounded_md()
                            .p(px(8.))
                            .bg(rgb(CONTROL))
                            .child(text.to_owned())
                            .child(caption(entry["at"].as_str().unwrap_or("").to_owned())),
                    );
                }
            }
        }
        if empty {
            block = block.child(caption("No recent activity"));
        }
        block
    }
    fn agent_header(&self, cx: &Context<Self>) -> Div {
        let chats = self.chat.chats.clone();
        let view = cx.weak_entity();
        row()
            .w_full()
            .h(px(44.))
            .border_b_1()
            .border_color(rgb(LINE))
            .px(px(10.))
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("AmpleFile Agent"),
            )
            .child(
                text_button(
                    "toggle-overview",
                    if self.overview.open {
                        "Chat"
                    } else {
                        "Overview"
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| this.show_overview(cx))),
            )
            .child(
                Button::new("agent-conversations")
                    .compact()
                    .label("Chats")
                    .dropdown_menu(move |mut menu, _, _| {
                        for chat in &chats {
                            let id = chat.id.clone();
                            let view = view.clone();
                            menu = menu.item(
                                gpui_component::menu::PopupMenuItem::new(chat.title.clone())
                                    .on_click(move |_, w, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.open_chat(id.clone(), w, cx)
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .child(
                button("agent-new-chat", "New Chat", "plus", false).on_click(cx.listener(
                    |this, _, w, cx| {
                        this.open_chat(format!("conversation-{}", Uuid::new_v4()), w, cx)
                    },
                )),
            )
    }
    fn inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let tab = self.chat.tab;
        let connected = self.folder.is_some() || self.agent;
        let mut tabs = row()
            .w(px(self.panel_width(window) - 28.))
            .h(px(29.))
            .bg(rgb(CONTROL))
            .rounded(px(7.))
            .p(px(2.));
        for (i, (label, kind)) in [
            ("Info", PanelTab::Info),
            ("History", PanelTab::History),
            ("Chat", PanelTab::Chat),
        ]
        .into_iter()
        .enumerate()
        {
            if kind == PanelTab::Chat && (!connected || tab != PanelTab::Chat) {
                continue;
            }
            tabs = tabs.child(
                row()
                    .id(("tab", i))
                    .flex_1()
                    .h_full()
                    .justify_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when(tab == kind, |d| d.bg(rgb(ACTIVE)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if kind == PanelTab::History {
                            this.show_history(cx)
                        } else {
                            this.chat.tab = kind;
                            cx.notify()
                        }
                    })),
            );
        }
        let mut view = column()
            .w(px(self.panel_width(window)))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(INSPECT))
            .border_l_1()
            .border_color(rgb(LINE))
            .when(!self.agent, |d| {
                d.child(div().w_full().p(px(14.)).child(tabs))
            })
            .when(self.agent, |d| d.w_full().child(self.agent_header(cx)));
        if self.agent && self.overview.open {
            return view.child(self.agent_overview(cx));
        }
        match tab {
            PanelTab::Info => {
                if self.extras.setup_offer && self.folder.is_some() && !self.agent {
                    view=view.child(column().mx(px(12.)).mt(px(12.)).p(px(12.)).gap(px(8.)).rounded(px(8.)).bg(rgb(CONTROL))
                        .child("Set Up This Folder")
                        .child(caption("Your Worker can look this folder over, organize it, and give it a look that fits."))
                        .child(row().gap(px(8.)).child(text_button("setup-worker","Set Up for Me").on_click(cx.listener(|v,_,w,cx|v.answer_setup(true,w,cx))))
                        .child(text_button("dismiss-worker-setup","No Thanks").on_click(cx.listener(|v,_,w,cx|v.answer_setup(false,w,cx))))));
                }
                view = view.child(self.info(cx)).child(div().flex_1());
            }
            PanelTab::Chat => {
                view = view.child(self.transcript(window, cx));
                if let Some(cards) = self.question_cards(cx) {
                    view = view.child(cards);
                }
            }
            PanelTab::History => {
                let mut list = column()
                    .id("history")
                    .overflow_y_scroll()
                    .flex_1()
                    .p(px(12.))
                    .gap(px(8.));
                let changes = &self.chat.worker_changes;
                if changes["beforeCheckpointId"].is_string() {
                    let count = |key: &str| changes[key].as_array().map_or(0, Vec::len);
                    let total =
                        count("added") + count("changed") + count("removed") + count("moved");
                    if total > 0 {
                        list = list
                            .child(caption("Last Worker Turn"))
                            .child(format!(
                                "{} added · {} changed · {} removed · {} moved",
                                count("added"),
                                count("changed"),
                                count("removed"),
                                count("moved")
                            ))
                            .child(
                                text_button("undo-worker-turn", "Undo Worker Changes").on_click(
                                    cx.listener(|this, _, w, cx| this.undo_worker_interval(w, cx)),
                                ),
                            );
                    }
                }
                if self.chat.history.is_empty() {
                    list = list.child(caption(if connected {
                        "No checkpoints"
                    } else {
                        "Connect this folder to use History."
                    }));
                }
                if let Some(restore) = self.chat.history_undo.clone() {
                    list = list.child(
                        text_button("undo-history-restore", "Undo Restore").on_click(cx.listener(
                            move |this, _, w, cx| this.restore_history(restore.clone(), w, cx),
                        )),
                    );
                }
                for (i, item) in self
                    .chat
                    .history
                    .iter()
                    .take(self.chat.history_limit)
                    .enumerate()
                {
                    let mut row = div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded_md()
                        .bg(rgb(CONTROL))
                        .p(px(9.))
                        .child(
                            column()
                                .flex_1()
                                .min_w_0()
                                .child(item.title.clone())
                                .child(caption(item.detail.clone())),
                        );
                    if let Some(restore) = item.restore.clone() {
                        row = row.child(text_button(("restore-history", i), item.label).on_click(
                            cx.listener(move |this, _, w, cx| {
                                this.restore_history(restore.clone(), w, cx)
                            }),
                        ));
                    } else {
                        row = row.child(caption(item.label));
                    }
                    list = list.child(row);
                }
                if self.chat.history.len() > self.chat.history_limit {
                    list = list.child(text_button("more-history", "Show More").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.chat.history_limit += 20;
                            cx.notify();
                        }),
                    ));
                }
                view = view.child(list);
                if connected {
                    view =
                        view.child(div().px(px(12.)).child(
                            text_button("save-checkpoint", "Save Checkpoint").on_click(
                                cx.listener(|this, _, w, cx| this.save_checkpoint(w, cx)),
                            ),
                        ));
                }
            }
        }
        if let Some(err) = &self.chat.error {
            view = view.child(caption(err.clone()).mx(px(12.)).text_color(rgb(0xffa39f)))
        }
        if connected {
            let mut footer = column().w_full().p(px(10.)).gap(px(6.));
            if !self.agent
                && self.chat.tab == PanelTab::Info
                && !self.chat.models.open
                && self.chat.running().is_none()
            {
                for (i, label) in self.suggestions().into_iter().enumerate() {
                    let prompt = label.clone();
                    footer = footer.child(
                        row()
                            .id(("suggestion", i))
                            .w_full()
                            .h(px(31.))
                            .gap(px(7.))
                            .px(px(10.))
                            .rounded(px(6.))
                            .bg(rgb(ACTIVE))
                            .cursor_pointer()
                            .hover(|d| d.bg(rgb(0x515158)))
                            .child(icon("chat", 13., BLUE))
                            .child(div().truncate().child(label))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.send_suggestion(prompt.clone(), w, cx)
                            })),
                    );
                }
            }
            if self.chat.models.open {
                footer = footer.child(self.model_picker(cx));
            }
            {
                let running = self.chat.running().is_some();
                footer = footer
                    .children(self.reference_chips(cx))
                    .child(
                        row()
                            .w_full()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, w, cx| {
                                    this.chat.input.update(cx, |s, cx| s.focus(w, cx))
                                }),
                            )
                            .bg(rgb(CONTROL))
                            .rounded(px(17.))
                            .border_1()
                            .border_color(rgb(ACTIVE))
                            .p(px(3.))
                            .child(self.attachment_menu(cx))
                            .child(
                                div()
                                    .relative()
                                    .w(px((if self.agent {
                                        f32::from(window.viewport_size().width)
                                    } else {
                                        self.panel_width(window)
                                    } - 115.)
                                        .max(80.)))
                                    .child(Input::new(&self.chat.input).w_full().appearance(false))
                                    .children(self.accessibility.composer_bounds(cx)),
                            )
                            .child(
                                button(
                                    "send-stop",
                                    if running { "Stop" } else { "Send Message" },
                                    if running { "stop" } else { "forward" },
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |this, _, w, cx| {
                                        if running {
                                            this.stop(cx)
                                        } else {
                                            this.send(w, cx)
                                        }
                                    },
                                )),
                            ),
                    )
                    .child(
                        row()
                            .id("harness-picker")
                            .px(px(8.))
                            .gap(px(6.))
                            .cursor_pointer()
                            .child(
                                caption(
                                    self.chat
                                        .models
                                        .selected
                                        .as_ref()
                                        .map(|c| format!("{} · {}", c.id.label(), c.model))
                                        .unwrap_or_else(|| "AI Model".into()),
                                )
                                .truncate(),
                            )
                            .child(caption("⌄"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_models(false, window, cx)
                            })),
                    );
            }
            view = view.child(footer)
        } else if !self.loading && !self.recents {
            view = view.child(
                column().p(px(14.)).child(
                    text_button("connect", "Connect This Folder")
                        .on_click(cx.listener(|this, _, w, cx| this.connect(w, cx))),
                ),
            );
        }
        view
    }
}
impl Render for FileManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.chat.tab == PanelTab::Chat {
            self.prepare_question_inputs(window, cx);
        }
        self.accessibility.update(self, window, cx);
        if self.agent {
            return column()
                .track_focus(&self.focus)
                .on_action(|_: &crate::tabs::CloseTab, w, _| w.remove_window())
                .size_full()
                .bg(rgb(INSPECT))
                .text_color(rgb(TEXT))
                .font_family(crate::appearance::interface_family())
                .text_size(px(crate::appearance::text_size() + 1.))
                .child(self.inspector(window, cx));
        }
        let panel = self.panel.then(|| self.inspector(window, cx));
        let preview = self.preview_overlay(cx);
        self.bind_file_actions(self.bind_places(row(), cx), cx)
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
            .on_action(cx.listener(|this, _: &Refresh, w, cx| {
                this.read_sidebar_chats(true, cx);
                this.load(w, cx)
            }))
            .on_action(cx.listener(|this, _: &Back, w, cx| this.history_back(w, cx)))
            .on_action(cx.listener(|this, _: &Forward, w, cx| this.history_forward(w, cx)))
            .on_action(cx.listener(|this, _: &Up, w, cx| {
                if this.recents {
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
                this.select(this.entries.len().saturating_sub(1), false, false, w, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenSelection, w, cx| {
                if let Some(i) = this.cursor {
                    this.open_entry(i, w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.selected = this.entries.iter().map(|e| e.path.clone()).collect();
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &ShowHidden, w, cx| {
                this.hidden = !this.hidden;
                this.load(w, cx)
            }))
            .on_action(cx.listener(|this, _: &TogglePanel, _, cx| {
                this.panel = !this.panel;
                cx.notify()
            }))
            .on_action(
                cx.listener(|v, _: &GoToFolder, w, cx| {
                    v.name(file_actions::NameAction::GoTo, w, cx)
                }),
            )
            .on_action(cx.listener(|v, _: &NewConnectedFolder, w, cx| {
                v.name(file_actions::NameAction::NewConnectedFolder, w, cx)
            }))
            .on_action(cx.listener(|v, _: &NewWorkerChat, w, cx| {
                if v.folder.is_some() {
                    v.open_chat(format!("conversation-{}", Uuid::new_v4()), w, cx);
                    v.chat.input.update(cx, |input, cx| input.focus(w, cx));
                }
            }))
            .on_action(cx.listener(|v, _: &StopWorker, _, cx| v.stop(cx)))
            .on_action(cx.listener(|v, _: &GetInfo, _, cx| {
                v.panel = true;
                v.chat.tab = PanelTab::Info;
                v.refresh_item_info(cx);
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &ConnectFolder, w, cx| this.connect(w, cx)))
            .on_action(cx.listener(|this, _: &FocusChat, w, cx| {
                if this.folder.is_some() {
                    this.open_chat(this.chat.id.clone(), w, cx)
                }
            }))
            .child(self.sidebar(window, cx))
            .child(self.files(window, cx))
            .children(panel)
            .children(preview)
    }
}
