#[path = "inspector.rs"]
mod inspector;
#[path = "trash_contents.rs"]
mod trash_contents;
use crate::appearance::theme::Color;
use crate::controls::{ControlFeedback, icon_button, text_button};
use super::chat::PanelTab;
use super::places::{bytes, date, kind_label};
use super::*;
use crate::appearance::rgb;
use amplefile_core::EntryKind;
use gpui::{
    ClickEvent, Div, ElementId, FontWeight, SharedString, Stateful, div, svg, uniform_list,
};
use gpui_component::{Disableable as _, Placement};
use crate::controls::Button;
use gpui_component::menu::{ContextMenuExt, DropdownMenu};
use gpui_component::popover::Popover;
use gpui_component::{input::Input, tooltip::Tooltip};

const SIDE: Color = Color::Sidebar;
const MAIN: Color = Color::Window;
const INSPECT: Color = Color::Panel;
const LINE: Color = Color::Border;
const TEXT: Color = Color::Text;
const MUTED: Color = Color::TextMuted;
const CONTROL: Color = Color::Button;
const ACTIVE: Color = Color::ButtonHover;
const BLUE: Color = Color::AccentText;

fn row() -> Div {
    div().flex().items_center()
}
fn column() -> Div {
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
        Placement::Bottom => (pane.pb(px(1.)), line.bottom_0().left_0().right_0().h(px(1.))),
    };
    pane.child(line)
}
fn icon(name: &'static str, pixels: f32, color: Color) -> impl IntoElement {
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
                        svg()
                            .path(crate::file_icons::folder_symbol(glyph))
                            .size(px(n * 0.31))
                            .text_color(gpui::rgb(
                                style.map_or(crate::appearance::theme::FOLDER_SYMBOL_INK, |s| tint(s.color, crate::appearance::theme::FOLDER_SYMBOL_SHADE, 24))
                            )),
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
fn worker_change_dot(index:usize,selected:bool) -> Stateful<Div> {
    div().id(("worker-change",index)).size(px(7.)).flex_shrink_0().rounded_full()
        .bg(if selected {gpui::rgb(crate::appearance::selection_text())} else {rgb(BLUE)})
        .tooltip(|w,cx|Tooltip::new("Changed by the Worker").build(w,cx))
}
fn selection_marker(active: bool) -> Color {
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
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |this, _, w, cx| this.go(path.clone(), w, cx)));
        let context = self
            .folders
            .iter()
            .find(|f| connected && f.root == target)
            .cloned();
        crate::transfers::destination(place, drop_target, cx).context_menu(move |menu, _, _| {
            crate::folder_actions::menu(
                super::commands::place_menu(menu, view.clone(), target.clone(), true),
                view.clone(),
                context.clone(),
            )
        })
    }
    fn sidebar(&mut self, window: &Window, cx: &Context<Self>) -> Div {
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
                    .filled_feedback(rgb(selection_marker(self.special == Some(SpecialPlace::Recents))))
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
                                                cx.emit(crate::tabs::TabEvent::OpenSpecial(SpecialPlace::Recents))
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
                    .on_click(cx.listener(|v, _, w, cx| v.go_special(SpecialPlace::Trash, w, cx)))
                    .context_menu(|menu, _, _| {
                        menu.menu("Open in New Tab", Box::new(crate::trash::OpenTrashTab))
                    }),
            )
            .child(section("Standard Folders"));
        for (index, (path, label, icon)) in self.standard.iter().enumerate() {
            if self.folders.iter().any(|f| f.root == *path) {
                continue;
            }
            body = body.child(self.place(index, path.clone(), label.clone(), icon, false, cx));
        }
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
        body = body
            .child(folders.children(self.tour.mark(tour::Step::Folders, cx)))
            .child(section("Drives"));
        for (i, drive) in self.drives.rows.iter().cloned().enumerate() {
            let target = drive.clone();
            let available = target.mount_point.is_some() || target.mountable;
            let mut entry = row()
                .id(("drive-place", i))
                .w_full().h(px(29.)).gap(px(8.)).px(px(12.)).rounded(px(6.))
                .when(available, |d| d.control_feedback().on_click(cx.listener(move |this, _, w, cx| {
                    if let Some(p) = &target.mount_point {
                        this.go(p.clone(), w, cx)
                    } else {
                        this.drive_action(target.clone(), false, w, cx)
                    }
                })))
                .child(icon("drive", 17., BLUE))
                .child(div().flex_1().min_w_0().truncate().child(drive.name.clone()));
            if drive.ejectable && drive.mount_point.is_some() {
                entry = entry.child(
                    div()
                        .id(("eject-drive", i))
                        .rounded(px(4.)).px(px(3.)).control_feedback()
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
        let mut chats =
            column().relative().flex_shrink_0().child(
                row()
                    .justify_between()
                    .mx(px(9.))
                    .mt(px(20.))
                    .mb(px(5.))
                    .child(caption("Chats"))
                    .when(self.folder.is_some(), |d| {
                        d.child(button("new-chat", "New Chat", "plus", false).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.new_worker_message(w, cx)
                            }),
                        ))
                    }),
            );
        let branch_limit=if self.extras.branches.show_all {usize::MAX}else{6};
        for (i, record) in self.extras.chats.iter().take(branch_limit).enumerate() {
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
            let attention=self.extras.branches.attention(&folder.id,&id);
            let status = if question || attention==Some("Question · ") {
                "Question · "
            } else if working || attention.is_some() {
                "Working · "
            } else {
                ""
            };
            chats = chats.child(
                row()
                    .id(("global-chat", i))
                    .h(px(42.))
                    .gap(px(8.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .control_feedback()
                    .children(self.branch_toggle(&folder.id,&id,&record.chat.title,frame_time,cx))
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
                    }))
                    .context_menu({
                        let owner=cx.weak_entity();
                        let folder=record.folder.clone();let chat=record.chat.clone();
                        move|menu,w,cx|crate::chat_lifecycle::menu(menu,owner.clone(),folder.clone(),chat.clone(),w,cx)
                    }),
            );
            for branch in self.extras.branches.sidebar_rows(&record.folder.id, &record.chat.id, Some(frame_time)) {
                let child = branch.child;
                let folder = record.folder.clone();
                let id = child.chat.clone();
                let content = row().id(SharedString::from(format!("child-row-{}-{}",folder.id,id)))
                    .pl(px(12.+10.*branch.depth.min(3) as f32)).pr(px(5.)).gap(px(5.)).min_h(px(37.)).flex_shrink_0()
                    .rounded(px(5.))
                    .when(branch.interactive, |r| r.control_feedback())
                    .children(self.branch_toggle(&folder.id,&id,&child.title,frame_time,cx).map(|button| button.disabled(!branch.interactive)))
                    .child(icon("chat",14.,BLUE))
                    .child(column().min_w_0().child(div().truncate().child(child.title.clone())).child(caption(self.child_meta(child)).truncate()))
                    .when(branch.interactive, |r| r.on_click(cx.listener(move|v,_,w,cx|v.visit_chat(folder.clone(),id.clone(),w,cx))));
                chats=chats.child(if branch.fraction < 1. {
                    div().flex_shrink_0().overflow_hidden().h(px(37. * branch.fraction))
                        .child(content.relative().top(px(-7. * (1. - branch.fraction))).opacity(branch.fraction)).into_any_element()
                } else { content.into_any_element() });
            }
        }
        if self.extras.chats.len()>6 {
            chats=chats.child(Button::new("more-sidebar-chats").ghost().compact()
                .label(if self.extras.branches.show_all {"Show Less"}else{"Show All"})
                .on_click(cx.listener(|v,_,_,cx|{v.extras.branches.show_all=!v.extras.branches.show_all;cx.notify()})));
        }
        column()
            .flex_shrink_0()
            .w(px(self.side_width(window)))
            .h_full()
            .bg(crate::appearance::sidebar_color())
            .map(|pane| with_separator(pane, Placement::Right))
            .child(body.child(chats.children(self.tour.mark(tour::Step::Chats, cx))))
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
    fn toolbar(&self, cx: &Context<Self>) -> Div {
        if self.special.is_some() {
            return row()
                .w_full()
                .h(px(55.))
                .gap(px(8.))
                .px(px(10.))
                .map(|pane| with_separator(pane, Placement::Bottom))
                .child(
                    row()
                        .rounded_full()
                        .bg(rgb(CONTROL))
                        .child(
                            icon_button(
                                "recent-back",
                                "Back",
                                "back",
                                false,
                                !self.direction.is_empty(),
                            )
                            .when(!self.direction.is_empty(), |b| {
                                b.on_click(cx.listener(|this, _, w, cx| this.history_back(w, cx)))
                            }),
                        )
                        .child(
                            icon_button(
                                "recent-forward",
                                "Forward",
                                "forward",
                                false,
                                !self.forward.is_empty(),
                            )
                            .when(!self.forward.is_empty(), |b| {
                                b.on_click(
                                    cx.listener(|this, _, w, cx| this.history_forward(w, cx)),
                                )
                            }),
                        ),
                )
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
                        button("trash-search", "Search", "search", self.search.open)
                            .on_click(cx.listener(|v, _, w, cx| v.toggle_search(w, cx))),
                    )
                })
                .when(!self.is_trash(), |d| {
                    d.child(
                        button("recent-refresh", "Refresh", "refresh", false)
                            .on_click(cx.listener(|this, _, w, cx| this.load(w, cx))),
                    )
                })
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
            .map(|pane| with_separator(pane, Placement::Bottom))
            .child(
                row()
                    .rounded_full()
                    .bg(rgb(CONTROL))
                    .child(
                        icon_button("back", "Back", "back", false, !self.direction.is_empty())
                        .when(!self.direction.is_empty(), |b| b.on_click(cx.listener(|this, _, w, cx| this.history_back(w, cx)))),
                    )
                    .child(
                        icon_button("forward", "Forward", "forward", false, !self.forward.is_empty())
                        .when(!self.forward.is_empty(), |b| b.on_click(cx.listener(|this, _, w, cx| this.history_forward(w, cx)))),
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
                        .menu("New Folder…", Box::new(super::file_actions::NewFolder))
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
            header = header.child(
                div()
                    .id(("heading", i))
                    .control_feedback()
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
    fn list_entry_glyph(&mut self, entry: &FileEntry, size: f32) -> Div {
        match self.entry_icons.get(entry) {
            crate::file_icons::EntryIcon::Folder(id) => styled_glyph(
                true,
                id.is_some(),
                id.as_ref().and_then(|id| self.extras.styles.get(id)),
                size,
            ),
            crate::file_icons::EntryIcon::File(icon) => div()
                .size(px(size))
                .flex_shrink_0()
                .child(icon.draw(size)),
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
            .when(selected && self.tour.is_expected_folder(&file.path),|d|d.relative().children(self.tour.mark(tour::Step::Open,cx)))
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
        let mut area = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.toolbar(cx));
        if self.is_trash() {
            return self.trash_files(area, window, cx);
        }
        if self.search.open {
            return area.child(self.search_results(cx)).child(self.path_bar(window,cx));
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
            area = area.child(caption(error.clone()).m(px(9.)).text_color(rgb(Color::DangerText)))
        }
        area.child(self.path_bar(window,cx))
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
                                .when(this.search.chosen.as_ref() == Some(&target), |d| {
                                    d.bg(gpui::rgb(crate::appearance::selection_color(true)))
                                        .text_color(gpui::rgb(crate::appearance::selection_text()))
                                })
                                .control_feedback()
                                .when(!chat, |d| d.child(glyph(dir, false, 18.)))
                                .when(chat, |d| d.child(icon("chat", 18., BLUE)))
                                .child(
                                    column()
                                        .min_w_0()
                                        .child(div().truncate().child(hit.title.clone()))
                                        .child(caption(hit.detail.clone()).truncate()),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.open_search_result(target.clone(), w, cx);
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
            .track_scroll(self.search.scroll.clone())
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
            && let Some(entry) = self.entries.iter().find(|entry| entry.path == *path).cloned()
        {
            return self.entry_info(&entry, width, cx);
        }
        let connected = self.folder.as_ref().is_some_and(|folder| folder.root == self.path);
        if self.folder.is_some() && !connected {
            return self.entry_info(&FileEntry {
                name: self.place_name(), path: self.path.clone(), kind: EntryKind::Folder,
                size_bytes: None, modified: None,
            }, width, cx);
        }
        let style = self.folder.as_ref().filter(|_| connected).and_then(|f| self.extras.styles.get(&f.id));
        let mut content = column().w_full().items_center().px(px(16.)).pt(px(32.))
            .child(styled_glyph(true, connected, style, 108.))
            .child(row().w_full().justify_center().mt(px(22.)).text_size(px(16.)).font_weight(FontWeight::SEMIBOLD)
                .child(self.place_name()))
            .child(row().gap(px(6.)).mt(px(3.)).mb(px(16.)).justify_center()
                .child(caption(places::item_count(self.entries.len()))).child(caption("·"))
                .child(self.size_value(&self.path, cx)));
        if connected {
            let mut controls = row().w_full().gap(px(6.)).justify_center();
            if let Some(s) = self.smart.status.as_ref().filter(|s| s.master_enabled) {
                let tip = if self.smart.busy {
                    "Updating Smart Search"
                } else if s.enabled {
                    "Open Smart Search settings for this folder"
                } else {
                    "Turn on Smart Search for this folder"
                };
                controls = controls.child(text_button("smart-search", "Smart Search")
                    .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
                    .flex_1()
                    .on_click(cx.listener(|this, _, _, cx| this.open_smart_search(cx))));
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
                    if disclosure == 0. { break; }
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
                            .when(!self.extras.templates_collapsed, |r| r.on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_template(template.clone(), !enabled, cx)
                            }))),
                    );
                }
                content = content.child(automations.child(div().w_full().overflow_hidden()
                    .h(px(total_height * disclosure)).child(body.opacity(disclosure))));
            }
        }
        content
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
            log.relative()
                .child(list)
                .child(crate::controls::scrollbar(&self.chat.transcript.list))
        } else {
            log = log
                .track_scroll(&self.chat.transcript.compact_scroll)
                .overflow_y_scroll()
                .py(px(9.));
            for i in 0..self.chat.transcript.len() {
                log = log.child(self.transcript_line(i, window, cx));
            }
            self.chat
                .transcript
                .compact_view(log.relative().child(crate::controls::scrollbar(
                    &self.chat.transcript.compact_scroll,
                )))
        }
    }
    fn transcript_line(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use crate::appearance as style;
        use crate::transcript::Line;
        let viewport = if self.agent {
            f32::from(window.viewport_size().width)
        } else {
            self.panel_width(window)
        };
        // The panel includes a one-pixel divider. Give Markdown its actual reading
        // width during layout so wrapped lines count toward their message's height.
        let column_width = (viewport - 1.).min(style::chat_width());
        let wrap = column()
            .w(px(column_width))
            .flex_shrink_0()
            .mx_auto()
            .px(px(20.))
            .py(px(7.));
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
                (
                    m.id.clone(),
                    m.role == "user",
                    m.content.clone(),
                    chrono::DateTime::parse_from_rfc3339(&m.created_at)
                        .ok()
                        .map(|time| time.to_utc()),
                )
            }
            Line::Prompt(i) => {
                let t = &self.chat.turns[i];
                (
                    t.user_message_id(),
                    true,
                    t.request.prompt.clone(),
                    chrono::DateTime::from_timestamp_millis(t.started_at_ms as i64),
                )
            }
            Line::Reply(i) => {
                let t = &self.chat.turns[i];
                (
                    t.assistant_message_id(),
                    false,
                    t.reply.clone(),
                    t.ended_at_ms
                        .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64)),
                )
            }
            Line::Error(i) => {
                let t = &self.chat.turns[i];
                (
                    format!("{}-error", t.request.id),
                    false,
                    t.error.clone().unwrap_or_default(),
                    None,
                )
            }
            Line::Working(i) => {
                let t = &self.chat.turns[i];
                (
                    format!("{}-working", t.request.id),
                    false,
                    format!("{} is working…", t.request.harness.label()),
                    None,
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
        let (id, user, content, timestamp) = text;
        let content: SharedString = content.into();
        let available = column_width - 40.;
        let mut text_width = available - 4.;
        if user {
            // Short prompts hug their text. A long or multiline prompt uses the
            // same 85% maximum as the release, regardless of the selected font.
            let limit = (available * 0.85 - 24.).max(1.);
            text_width = if content.len() > 512 {
                limit
            } else {
                content
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(|line| {
                        let mut run = window.text_style().to_run(line.len());
                        run.font.family = style::reading_family().into();
                        let shaped = window.text_system().shape_line(
                            line.to_owned().into(),
                            px(style::reading_size()),
                            &[run],
                            None,
                        );
                        f32::from(shaped.width).ceil() + 1.
                    })
                    .fold(1., f32::max)
                    .min(limit)
            };
        }
        let saved_reply = match line {
            Line::Portable(i) => self.chat.messages[i].role == "assistant",
            Line::Reply(i) => self.chat.turns[i].status.is_terminal(),
            _ => false,
        };
        let links = saved_reply.then(|| self.reply_file_links(cx)).flatten();
        let body = crate::transcript::prose::message(&id, content.clone(), text_width, links, window, cx);
        let surface = column()
            .flex_shrink_0()
            .when(user, |d| {
                d.px(px(12.))
                    .pt(px(7.))
                    .pb(px(7. + style::paragraph_gap()))
                    .rounded(px(16.))
                    .bg(style::chat_bubble())
            })
            .when(!user, |d| d.px(px(2.)).py(px(6.)))
            .child(body);
        wrap.group("chat-message")
            .when(user, |d| d.items_end())
            .child(surface)
            .when_some(timestamp, |d, time| {
                let copy = Button::new(SharedString::from(format!("copy-{id}")))
                    .ghost()
                    .compact()
                    .tooltip("Copy Message")
                    .w(px(22.))
                    .h(px(20.))
                    .cursor_default()
                    .child(icon("copy", 13., MUTED))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(content.to_string()));
                    });
                d.child(
                    row()
                        .id(SharedString::from(format!("footer-{id}")))
                        .focusable()
                        .h(px(24.))
                        .mt(px(2.))
                        .gap(px(4.))
                        .when(user, |d| d.mb(px(-8.)))
                        .opacity(0.)
                        .group_hover("chat-message", |d| d.opacity(1.))
                        .in_focus(|d| d.opacity(1.))
                        .child(copy)
                        .child(
                            div().text_size(px(11.)).text_color(rgb(MUTED)).child(
                                time.with_timezone(&chrono::Local)
                                    .format("%b %-d, %-I:%M %p")
                                    .to_string(),
                            ),
                        ),
                )
            })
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
            .map(|pane| with_separator(pane, Placement::Bottom))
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
            .child(self.attachment_menu(cx))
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
    fn worker_chat_header(&self, cx: &Context<Self>) -> Div {
        let title = self
            .chat
            .chats
            .iter()
            .find(|c| c.id == self.chat.id)
            .map_or("New Chat", |c| c.title.as_str())
            .to_owned();
        let view = cx.weak_entity();
        let back_label = self.back_label();
        row()
            .w_full()
            .h(px(56.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(6.))
            .child(
                row()
                    .id("back-from-chat")
                    .w(px(28.)).h(px(26.)).flex_shrink_0().justify_center().rounded_full()
                    .control_feedback().focusable()
                    .tooltip(move |w,cx| Tooltip::new(back_label).build(w,cx))
                    .child(icon("back", 16., MUTED))
                    .on_key_down(cx.listener(|v, e: &gpui::KeyDownEvent, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            v.show_folder_panel(v.chat.return_to_history, w, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .on_click(cx.listener(|v, _, w, cx| {
                        v.show_folder_panel(v.chat.return_to_history, w, cx)
                    })),
            )
            .child(
                Button::new("worker-chat-title")
                    .ghost()
                    .compact()
                    .min_w_0()
                    .px(px(6.))
                    .h(px(26.))
                    .gap(px(4.))
                    .cursor_default()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(crate::appearance::text_size()))
                            .font_family(
                                if crate::appearance::reading_family()
                                    == crate::appearance::interface_family()
                                {
                                    crate::appearance::strong_reading_family()
                                } else {
                                    crate::appearance::interface_family()
                                },
                            )
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(icon("chevron", 10., MUTED))
                    .dropdown_menu(move |mut menu, w, cx| {
                        let new_view = view.clone();
                        menu = menu.item(
                            gpui_component::menu::PopupMenuItem::new("New Chat").on_click(
                                move |_, w, cx| {
                                    let _ =
                                        new_view.update(cx, |v, cx| v.new_worker_message(w, cx));
                                },
                            ),
                        );
                        crate::child_chats::chat_menu(menu, view.clone(), w, cx)
                    }),
            )
    }
    fn inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let hint=self.composer_hint();
        if self.chat.refs.placeholder!=hint {
            self.chat.refs.placeholder=hint.clone();
            self.chat.input.update(cx,|input,cx|input.set_placeholder(hint,window,cx));
        }
        let frame = self.panel_motion.sample(Some(self.chat.tab), !self.extras.templates_collapsed, window);
        let tab = self.chat.tab;
        let connected = self.folder.is_some() || self.agent;
        let tab_width = (self.panel_width(window) - 28.).clamp(4., 240.);
        let segment = (tab_width - 4.) * 0.5;
        let mut tabs = row().relative()
            .w(px(tab_width))
            .h(px(29.))
            .bg(rgb(CONTROL))
            .rounded(px(7.))
            .p(px(2.))
            .child(div().absolute().left(px(2. + segment * frame.thumb)).top(px(2.)).bottom(px(2.))
                .w(px(segment)).rounded(px(5.)).bg(rgb(ACTIVE)));
        for (i, (label, kind)) in [
            ("Info", PanelTab::Info),
            ("History", PanelTab::History),
        ]
        .into_iter()
        .enumerate()
        {
            tabs = tabs.child(
                row()
                    .id(("tab", i))
                    .when(kind==PanelTab::History,|d|d.relative().children(self.tour.mark(tour::Step::History,cx)))
                    .flex_1()
                    .h_full()
                    .justify_center()
                    .rounded(px(5.))
                    .when(tab != kind, |button| button.control_feedback())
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
        let mut view = frame.arrival.apply(column())
            .overflow_x_hidden()
            .w(px(self.panel_width(window)))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(INSPECT))
            .map(|pane| with_separator(pane, Placement::Left))
            .when(!self.agent && self.folder.is_some() && tab != PanelTab::Chat, |d| {
                d.child(div().w_full().flex().justify_center().p(px(14.)).child(tabs))
            })
            .when(!self.agent && tab == PanelTab::Chat && self.chat.child.is_none(), |d| d.child(self.worker_chat_header(cx)))
            .when(self.agent, |d| d.w_full().when(self.chat.child.is_none(),|d|d.child(self.agent_header(cx))));
        if let Some(child)=self.selected_child().cloned().filter(|_|tab==PanelTab::Chat){
            let parent=self.parent_chat_title(&child);
            let depth=self.extras.branches.find(&child.folder,&child.parent).is_some();
            view=view.child(row().h(px(38.)).px(px(8.)).gap(px(4.))
                .child(Button::new("back-from-child").ghost().compact().child(icon("back",14.,MUTED)).label(parent)
                .on_click(cx.listener(|v,_,w,cx|v.chat_back(w,cx)))))
                .child(column().px(px(12.)).gap(px(3.)).child(div().font_weight(FontWeight::SEMIBOLD).child(child.title.clone())).child(caption(self.child_meta(&child))))
                .children(self.child_links(cx));
            if let Some((task,key))=&child.native {
                let current=self.chat.turns.iter().find(|t|t.request.id==*task).and_then(|t|t.native_children.iter().find(|n|n.id==*key));
                let mut steps=column().id("native-child-steps").flex_1().min_h_0().overflow_y_scroll().p(px(12.)).gap(px(9.));
                if let Some(current)=current{
                    if !current.prompt.is_empty(){steps=steps.child(caption("Assignment")).child(current.prompt.clone());}
                    for step in &current.steps{steps=steps.child(caption(step.title.clone())).child(step.text.clone());}
                    if current.steps.is_empty(){steps=steps.child(caption("No steps recorded yet."));}
                }else{steps=steps.child(caption(if self.chat.opening{"Loading Chat…"}else{"No steps recorded yet."}));}
                view=view.child(steps).children(self.interaction_form(window,cx));
            }else{
                view=view.child(self.transcript(window,cx)).children(self.question_cards(cx));
            }
            return view.child(div().px(px(12.)).py(px(8.)).child(caption(if depth{"Follow up in the original Chat."}else{"Follow up in the parent Chat."})));
        }
        if self.agent && self.overview.open {
            return view.child(self.agent_overview(cx));
        }
        match tab {
            PanelTab::Info => {
                let mut info = column().id("folder-info").flex_1().min_h_0().overflow_y_scroll();
                if self.extras.setup_offer && self.folder.is_some() && !self.agent {
                    info=info.child(column().mx(px(12.)).mt(px(12.)).p(px(12.)).gap(px(8.)).rounded(px(8.)).bg(rgb(CONTROL))
                        .child("Set Up This Folder")
                        .child(caption("Your Worker can look this folder over, organize it, and give it a look that fits."))
                        .child(row().gap(px(8.)).child(text_button("setup-worker","Set Up for Me").on_click(cx.listener(|v,_,w,cx|v.answer_setup(true,w,cx))))
                        .child(text_button("dismiss-worker-setup","No Thanks").on_click(cx.listener(|v,_,w,cx|v.answer_setup(false,w,cx))))));
                }
                view = view.child(frame.page.apply(info.child(self.info(self.panel_width(window), frame.disclosure, cx))));
            }
            PanelTab::Chat => {
                view = view.children(self.child_links(cx)).child(frame.page.apply(self.transcript(window, cx)));
                if let Some(cards) = self.question_cards(cx) {
                    view = view.child(cards);
                }
            }
            PanelTab::History => {
                view = view.child(frame.page.apply(self.history_contents(cx)));
            }
        }
        if let Some(err) = &self.chat.error {
            view = view.child(caption(err.clone()).mx(px(12.)).text_color(rgb(Color::DangerText)))
        }
        if connected {
            let mut footer = column().relative().w_full().p(px(10.)).gap(px(6.));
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
                            })), i,
                    ));
                }
            }
            {
                let running = self.chat.running().is_some();
                let can_send = self.chat.has_message && self.chat.refs.checking == 0
                    && (!self.chat.busy || self.chat.opening) && self.chat.deferred_send.is_none();
                let panel_width = if self.agent {
                    f32::from(window.viewport_size().width)
                } else {
                    self.panel_width(window)
                };
                // GPUI's text input needs a measured width for its text and caret layout.
                let input_width = px((panel_width - 68.).max(1.));
                footer = footer
                    .children(self.reference_chips(cx))
                    .child(
                        row()
                            .id("composer-drop").relative().children(self.tour.mark(tour::Step::Message,cx))
                            .w_full()
                            .when(!self.agent,|row|row
                                .drag_over::<crate::transfers::Dragged>(|s,_,_,_|s.border_color(rgb(Color::AccentText)))
                                .drag_over::<gpui::ExternalPaths>(|s,_,_,_|s.border_color(rgb(Color::AccentText)))
                                .on_drop(cx.listener(|s,files:&crate::transfers::Dragged,_,cx|{cx.stop_propagation();s.drop_worker_files(files.paths(),cx)}))
                                .on_drop(cx.listener(|s,files:&gpui::ExternalPaths,_,cx|{cx.stop_propagation();s.drop_worker_files(files.paths().to_vec(),cx)})))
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
                            .pl(px(10.))
                            .child(
                                div()
                                    .relative()
                                    .w(input_width)
                                    .when(!self.agent, |d|d.h(px(32.)))
                                    .when(self.agent, |d|d.min_h(px(32.)).key_context("AgentComposer").capture_action(cx.listener(|s,a:&gpui_component::input::Enter,w,cx|{
                                        if !a.secondary {cx.stop_propagation();s.send(w,cx);}
                                    })))
                                    .child(
                                        Input::new(&self.chat.input)
                                            .w(input_width)
                                            .when(!self.agent, |d|d.h(px(32.)))
                                            .appearance(false),
                                    )
                                    .children(self.accessibility.composer_bounds(cx)),
                            )
                            .child(
                                icon_button("send-stop", if running { "Stop" } else { "Send Message" },
                                    if running { "stop" } else { "send" }, running || can_send, running || can_send)
                                    .flex_shrink_0()
                                    .when(running || can_send, |b| b.on_click(cx.listener(move |this, _, w, cx| {
                                        if running { this.stop(cx) } else { this.send(w, cx) }
                                    }))),
                            ),
                    )
                    .child(self.model_control(cx));
            }
            view = view.child(footer)
        } else if !self.loading && self.special.is_none() {
            view = view.child(
                column().p(px(14.)).child(
                    row()
                        .gap(px(6.))
                        .flex_wrap()
                        .child(
                            text_button("connect", "Connect This Folder")
                                .relative()
                                .children(self.tour.mark(tour::Step::Connect, cx))
                                .on_click(cx.listener(|this, _, w, cx| this.connect(w, cx))),
                        )
                        .child(text_button("connect-ai", "Set Up AI…").on_click(
                            cx.listener(|this, _, w, cx| settings::connect_your_ai(this, w, cx)),
                        )),
                ),
            );
        }
        view
    }

    fn model_control(&self, cx: &Context<Self>) -> Div {
        let picker = &self.chat.models;
        let control = Button::new("harness-picker")
            .relative()
            .children(self.tour.mark(tour::Step::Model, cx))
            .compact()
            .ghost()
            .disabled(self.chat.running().is_some() || self.chat.busy)
            .child(caption(picker.label()).truncate());
        if picker.needs_setup() {
            return row().child(control.on_click(cx.listener(|v, _, w, cx| v.show_models(false, w, cx))));
        }
        row().child(
            Popover::new("chat-models")
                .anchor(gpui::Corner::BottomLeft)
                .open(picker.open)
                .track_focus(&picker.focus)
                .trigger(control.child(icon("chevron",12.,MUTED)))
                .on_open_change(cx.listener(|v, open, w, cx| {
                    if *open != v.chat.models.open {
                        v.show_models(false, w, cx);
                    }
                }))
                .when(picker.open, |p| p.child(self.model_picker(cx).w(px(280.)))),
        ).when(self.chat.tab==PanelTab::Chat && picker.selected.is_some(),|row|row.justify_between().child(self.context_control(cx)))
    }
}
impl Render for FileManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.focus_model_menu(window,cx);
        self.sync_folder_suggestions(cx);
        if self.chat.tab == PanelTab::Chat {
            self.prepare_question_inputs(window, cx);
        }
        self.sync_tour(window,cx);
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
        let tour=self.tour_overlay(window,cx);
        if !self.panel {
            self.panel_motion.sample(None, !self.extras.templates_collapsed, window);
        }
        let panel = self.panel.then(|| self.inspector(window, cx));
        let preview = self.preview_overlay(cx);
        self.bind_file_actions(self.bind_places(row(), cx), cx)
            .capture_key_down(cx.listener(|s,e:&gpui::KeyDownEvent,w,cx|s.tour_key(e,w,cx)))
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
            .on_action(cx.listener(|v, _: &crate::file_actions::OpenTrash, w, cx| v.go_special(SpecialPlace::Trash, w, cx)))
            .on_action(cx.listener(|_, _: &crate::trash::OpenTrashTab, _, cx| cx.emit(tabs::TabEvent::OpenSpecial(SpecialPlace::Trash))))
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
                if this.chat.tab==PanelTab::History {this.show_history(cx);}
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
                    v.open_path_sheet(w,cx)
                }),
            )
            .on_action(cx.listener(|v, _: &NewConnectedFolder, w, cx| {
                v.name(file_actions::NameAction::NewConnectedFolder, w, cx)
            }))
            .on_action(cx.listener(|v, _: &NewWorkerChat, w, cx| v.new_worker_message(w, cx)))
            .on_action(cx.listener(|v, _: &StopWorker, _, cx| v.stop(cx)))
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
    }
}
