use super::chat::PanelTab;
use super::places::{bytes, date, folder_name, kind_label};
use super::*;
use amplefile_core::EntryKind;
use gpui::{
    ClickEvent, Div, ElementId, FontWeight, SharedString, Stateful, div, rgb, svg, uniform_list,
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
fn glyph(folder: bool, connected: bool, n: f32) -> Div {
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
    let (back, edge, front) = if connected {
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
                .when(connected, |d| {
                    d.flex().items_center().justify_center().child(icon(
                        "desktop",
                        n * 0.31,
                        0xb64161,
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
fn caption(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(MUTED))
        .child(text.into())
}
fn selection_marker(active: bool) -> u32 {
    if active { ACTIVE } else { SIDE }
}

impl FileManager {
    fn side_width(&self, window: &Window) -> f32 {
        if window.viewport_size().width < px(1000.) {
            173.
        } else {
            232.
        }
    }
    fn panel_width(&self, window: &Window) -> f32 {
        if window.viewport_size().width < px(1000.) {
            251.
        } else {
            315.
        }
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
        let active = self.path == path;
        let target = path.clone();
        let view = cx.weak_entity();
        row()
            .id(("place", id))
            .h(px(29.))
            .w_full()
            .gap(px(9.))
            .px(px(12.))
            .rounded(px(6.))
            .cursor_pointer()
            .bg(rgb(selection_marker(active)))
            .hover(|s| s.bg(rgb(ACTIVE)))
            .when(connected, |d| d.child(glyph(true, true, 18.)))
            .when(!connected, |d| d.child(icon(glyph_name, 17., BLUE)))
            .child(div().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |this, _, w, cx| this.go(path.clone(), w, cx)))
            .context_menu(move |menu, _, _| {
                super::commands::place_menu(menu, view.clone(), target.clone(), true)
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
                    .id("trash-place")
                    .mt(px(16.))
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
            body = body.child(self.place(index, path.clone(), label.clone(), icon, false, cx));
        }
        body = body.child(section("Connected Folders"));
        for (i, f) in self.folders.iter().enumerate() {
            let nested = self
                .folders
                .iter()
                .any(|p| p.root != f.root && f.root.starts_with(&p.root));
            body = body.child(div().when(nested, |d| d.pl(px(12.))).child(self.place(
                i + self.standard.len(),
                f.root.clone(),
                f.name.clone(),
                "folder",
                true,
                cx,
            )));
        }
        body = body.child(section("Drives")).child(self.place(
            usize::MAX,
            "/".into(),
            "File System".into(),
            "drive",
            false,
            cx,
        ));
        if self.folder.is_some() {
            body =
                body.child(
                    row()
                        .justify_between()
                        .mx(px(9.))
                        .mt(px(20.))
                        .mb(px(5.))
                        .child(caption("Chats"))
                        .child(button("new-chat", "New Chat", "plus", false).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.open_chat(format!("conversation-{}", Uuid::new_v4()), w, cx)
                            }),
                        )),
                );
            for (i, chat) in self
                .chat
                .chats
                .iter()
                .filter(|c| c.archived_at.is_none())
                .enumerate()
            {
                let id = chat.id.clone();
                body = body.child(
                    row()
                        .id(("chat", i))
                        .h(px(35.))
                        .gap(px(8.))
                        .px(px(12.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(ACTIVE)))
                        .child(icon("chat", 16., MUTED))
                        .child(div().min_w_0().truncate().child(chat.title.clone()))
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.open_chat(id.clone(), w, cx)),
                        ),
                );
            }
        }
        column()
            .flex_shrink_0()
            .w(px(self.side_width(window)))
            .h_full()
            .bg(rgb(SIDE))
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
                    .id("folder-picker")
                    .m(px(11.))
                    .px(px(8.))
                    .h(px(29.))
                    .gap(px(8.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(ACTIVE)))
                    .child(icon("folder", 17., BLUE))
                    .child("Open Folder…")
                    .on_click(cx.listener(|this, _, w, cx| this.pick(&OpenFolder, w, cx))),
            )
    }
    fn toolbar(&self, cx: &Context<Self>) -> Div {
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
            .child(glyph(
                true,
                self.folder.as_ref().is_some_and(|f| f.root == self.path),
                20.,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(15.))
                    .child(folder_name(&self.path)),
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
                        super::commands::place_menu(
                            menu.action_context(focus.clone()),
                            view.clone(),
                            target.clone(),
                            true,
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
    fn header(&self, window: &Window, cx: &Context<Self>) -> Div {
        let mut header = row()
            .h(px(27.))
            .px(px(8.))
            .mx(px(8.))
            .border_b_1()
            .border_color(rgb(LINE));
        let compact = self.compact(window);
        for (i, (title, sort, width)) in [
            ("Name", Sort::Name, 0.),
            ("Date Modified", Sort::Modified, 143.),
            ("Size", Sort::Size, 64.),
            ("Kind", Sort::Kind, 120.),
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
                    .when(width > 0., |d| d.w(px(width)))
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
    fn entry(&self, i: usize, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let file = &self.entries[i];
        let selected = self.selected.contains(&file.path);
        let grid = self.mode == ViewMode::Icons;
        let folder = file.kind == EntryKind::Folder;
        let mut out = div()
            .id(("entry", i))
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
                if event.click_count() == 2 {
                    this.open_entry(i, w, cx)
                }
            }));
        if grid {
            out = out
                .w(px(104.))
                .h(px(96.))
                .flex_col()
                .justify_center()
                .gap(px(7.))
                .child(glyph(folder, false, 46.))
                .child(div().max_w(px(96.)).truncate().child(file.name.clone()));
        } else {
            out = out.h(px(26.)).w_full().px(px(8.)).child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(px(7.))
                    .pr(px(8.))
                    .child(glyph(folder, false, 19.))
                    .child(div().min_w_0().truncate().child(file.name.clone())),
            );
            if !self.compact(window) {
                out = out.child(
                    caption(file.modified.map(date).unwrap_or_default())
                        .w(px(143.))
                        .truncate(),
                );
            }
            out = out.child(
                caption(file.size_bytes.map(bytes).unwrap_or_else(|| "–".into()))
                    .w(px(64.))
                    .truncate(),
            );
            if !self.compact(window) {
                out = out.child(caption(kind_label(file)).w(px(120.)).truncate());
            }
        }
        let target = file.path.clone();
        let view = cx.weak_entity();
        out.context_menu(move |menu, _, _| {
            super::commands::entry_menu(menu, view.clone(), target.clone(), folder)
        })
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
                                if self.edits.busy { "Saving…" } else { "Save" },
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
                                row()
                                    .w_full()
                                    .children((start..end).map(|i| this.entry(i, w, cx)))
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
        area.child(pathbar)
    }
    fn search_results(&self, cx: &Context<Self>) -> Div {
        let mut controls = row().w_full().gap(px(5.)).px(px(8.)).py(px(5.)).child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(&self.search.input).w_full()),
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
                    self.search.hits.len(),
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
                self.search.hits.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let hit = &this.search.hits[i];
                            let target = hit.path.clone();
                            let dir = hit.directory;
                            let menu_target = target.clone();
                            let view = cx.weak_entity();
                            row()
                                .id(("hit", i))
                                .h(px(44.))
                                .gap(px(9.))
                                .px(px(12.))
                                .when(i % 2 == 1, |d| d.bg(rgb(CONTROL)))
                                .cursor_pointer()
                                .child(glyph(dir, false, 18.))
                                .child(
                                    column()
                                        .min_w_0()
                                        .child(div().truncate().child(hit.title.clone()))
                                        .child(caption(hit.detail.clone()).truncate()),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    if dir {
                                        this.go(target.clone(), w, cx)
                                    } else {
                                        cx.open_with_system(&target)
                                    }
                                }))
                                .context_menu(move |m, _, _| {
                                    super::commands::place_menu(
                                        m,
                                        view.clone(),
                                        menu_target.clone(),
                                        dir,
                                    )
                                })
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
            selected.map_or_else(|| folder_name(&self.path), |f| f.name.clone())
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
            .child(glyph(is_folder, connected, 94.))
            .child(
                div()
                    .mt(px(18.))
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center()
                    .child(name),
            )
            .child(caption(detail));
        if is_folder && !multi {
            let path = selected.map_or_else(|| self.path.clone(), |f| f.path.clone());
            let label = self
                .measured
                .as_ref()
                .filter(|(p, _)| p == &path)
                .map_or("Calculate Size", |(_, s)| s.as_str())
                .to_owned();
            content = content.child(
                div()
                    .id("measure-folder")
                    .cursor_pointer()
                    .text_color(rgb(BLUE))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.measure(path.clone(), cx))),
            );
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
        let mut log = column()
            .id("transcript")
            .track_scroll(&self.chat.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .px(px(12.))
            .py(px(8.))
            .gap(px(10.));
        let persisted: std::collections::HashSet<_> =
            self.chat.messages.iter().map(|m| m.id.as_str()).collect();
        let mut visible = vec![];
        for message in &self.chat.messages {
            if message.role == "user" || message.role == "assistant" {
                visible.push((message.role == "user", message.content.clone()));
            }
        }
        for turn in &self.chat.turns {
            let prompt_id = turn.user_message_id();
            let reply_id = turn.assistant_message_id();
            if !persisted.contains(prompt_id.as_str()) {
                visible.push((true, turn.request.prompt.clone()));
            }
            if !turn.reply.is_empty() && !persisted.contains(reply_id.as_str()) {
                visible.push((false, turn.reply.clone()));
            }
            if let Some(e) = &turn.error {
                visible.push((false, e.clone()));
            }
            if !turn.status.is_terminal() && turn.reply.is_empty() {
                visible.push((
                    false,
                    format!("{} is working…", turn.request.harness.label()),
                ));
            }
        }
        for (i, (user, text)) in visible.into_iter().enumerate() {
            log = log.child(
                column()
                    .p(px(9.))
                    .gap(px(5.))
                    .rounded(px(6.))
                    .when(user, |d| d.bg(rgb(CONTROL)))
                    .child(caption(if user {
                        "You"
                    } else if self.agent {
                        "AmpleFile Agent"
                    } else {
                        "Worker"
                    }))
                    .child(TextView::markdown(("message", i), text, window, cx).selectable(true)),
            );
        }
        for turn in self.chat.turns.iter().filter(|t| !t.status.is_terminal()) {
            for tool in turn.tools.iter().rev().take(8).rev() {
                log = log.child(caption(format!("{} · {}", tool.name, tool.status)));
            }
        }
        if let Some(form) = self.interaction_form(window, cx) {
            log = log.child(form);
        }
        log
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
        match tab {
            PanelTab::Info => view = view.child(self.info(cx)).child(div().flex_1()),
            PanelTab::Chat => view = view.child(self.transcript(window, cx)),
            PanelTab::History => {
                let mut list = column()
                    .id("history")
                    .overflow_y_scroll()
                    .flex_1()
                    .p(px(12.))
                    .gap(px(8.));
                if self.chat.history.is_empty() {
                    list = list.child(caption(if connected {
                        "No checkpoints"
                    } else {
                        "Connect this folder to use History."
                    }));
                }
                for item in &self.chat.history {
                    list = list.child(
                        div()
                            .rounded_md()
                            .bg(rgb(CONTROL))
                            .p(px(9.))
                            .child(item.clone()),
                    );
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
            if self.chat.models.open {
                footer = footer.child(self.model_picker(cx));
            }
            {
                let running = self.chat.running().is_some();
                footer = footer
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
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&self.chat.input).w_full().appearance(false)),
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
        } else if !self.loading {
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
        if self.agent {
            return column()
                .size_full()
                .bg(rgb(INSPECT))
                .text_color(rgb(TEXT))
                .text_size(px(14.))
                .child(self.inspector(window, cx));
        }
        let panel = self.panel.then(|| self.inspector(window, cx));
        self.bind_file_actions(self.bind_places(row(), cx), cx)
            .size_full()
            .items_start()
            .bg(rgb(MAIN))
            .text_color(rgb(TEXT))
            .font_family(if cfg!(target_os = "macos") {
                ".AppleSystemUIFont"
            } else {
                "Noto Sans"
            })
            .text_size(px(13.))
            .on_action(cx.listener(Self::pick))
            .on_action(
                cx.listener(|this, _: &super::search::FindFiles, w, cx| this.toggle_search(w, cx)),
            )
            .on_action(cx.listener(|this, _: &super::search::CloseSearch, w, cx| {
                if this.search.open {
                    this.toggle_search(w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Refresh, w, cx| this.load(w, cx)))
            .on_action(cx.listener(|this, _: &Back, w, cx| this.history_back(w, cx)))
            .on_action(cx.listener(|this, _: &Forward, w, cx| this.history_forward(w, cx)))
            .on_action(cx.listener(|this, _: &Up, w, cx| {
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
            .on_action(cx.listener(|this, _: &ConnectFolder, w, cx| this.connect(w, cx)))
            .on_action(cx.listener(|this, _: &FocusChat, w, cx| {
                if this.folder.is_some() {
                    this.open_chat(this.chat.id.clone(), w, cx)
                }
            }))
            .child(self.sidebar(window, cx))
            .child(self.files(window, cx))
            .children(panel)
    }
}
