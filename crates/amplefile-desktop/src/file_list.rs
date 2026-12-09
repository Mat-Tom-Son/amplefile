mod icon_caption;
mod listing;
mod selection_rectangle;
pub(crate) use listing::{Listing, Updates, link_kind};
pub(crate) use selection_rectangle::SelectionRectangle;

use super::*;
use crate::appearance::{rgb, theme::Color};
use crate::controls::{ControlFeedback, text_button};
use crate::places::{bytes, friendly_date, kind_label};
use crate::semantics::Description;
use crate::views::{BLUE, MUTED, caption, column, row, styled_glyph, with_separator};
use accesskit::{Action, ActionData, ActionRequest, NodeId, Role, ScrollHint, SortDirection};
use amplefile_core::EntryKind;
use gpui::{ClickEvent, Div, ScrollStrategy, SharedString, Stateful, div, uniform_list};
use gpui_component::{Placement, tooltip::Tooltip};
use std::rc::Rc;

struct RowLayout {
    columns: usize,
    grid: bool,
    focused: bool,
    accessible: bool,
    compact: bool,
    column_widths: [f32; 3],
    now: Option<chrono::DateTime<chrono::Local>>,
}

fn measured_size_text(size: &amplefile_core::FolderSize) -> String {
    let amount = bytes(size.bytes);
    if size.complete && size.unreadable == 0 && size.other_volumes == 0 {
        amount
    } else {
        format!("≥ {amount}")
    }
}

fn row_id(path: &Path) -> NodeId {
    crate::accessibility::id(("file-row", path))
}

fn recent_heading(label: &'static str) -> Div {
    div().min_w_0().child(
        Description::new(
            SharedString::from(format!("recents-column:{label}")),
            Role::ColumnHeader,
            label,
        )
        .wrap(div().truncate().child(label)),
    )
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
fn link_badge(grid: bool) -> Div {
    let width = if grid { 18. } else { 11. };
    div()
        .absolute()
        .left(px(if grid { 2. } else { -2. }))
        .bottom(px(-1.))
        .size(px(width))
        .rounded(px(3.))
        .border_1()
        .bg(rgb(Color::Window))
        .border_color(rgb(Color::Text))
        .text_color(rgb(Color::Text))
        .text_size(px(width - 3.))
        .flex()
        .items_center()
        .justify_center()
        .child("↗")
}

impl FileManager {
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
    pub(super) fn single_selected_entry(&self) -> Option<&FileEntry> {
        let path = self.selected.first().filter(|_| self.selected.len() == 1)?;
        self.cursor
            .and_then(|index| self.entries.get(index))
            .filter(|entry| entry.path == *path)
            .or_else(|| {
                self.entries
                    .index(path)
                    .and_then(|index| self.entries.get(index))
            })
    }

    pub(super) fn first_selected_row(&self) -> Option<usize> {
        self.selected
            .iter()
            .filter_map(|path| self.entries.index(path))
            .min()
    }

    pub(crate) fn reconcile_listing_selection(&mut self) {
        self.selected
            .retain(|path| self.entries.index(path).is_some());
        self.cursor = self.first_selected_row();
        self.anchor = self.cursor;
    }

    pub(super) fn select(
        &mut self,
        index: usize,
        extend: bool,
        toggle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_trash() {
            self.select_trash(index, extend, toggle, window, cx);
            return;
        }
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        self.focus.focus(window);
        if extend {
            let anchor = self.anchor.unwrap_or(index).min(self.entries.len() - 1);
            if !toggle {
                self.selected.clear();
            }
            for e in &self.entries[index.min(anchor)..=index.max(anchor)] {
                self.selected.insert(e.path.clone());
            }
        } else if toggle {
            if !self.selected.remove(&entry.path) {
                self.selected.insert(entry.path.clone());
            }
            self.anchor = Some(index);
        } else {
            self.selected.clear();
            self.selected.insert(entry.path.clone());
            self.anchor = Some(index);
        }
        let old = self.cursor;
        self.cursor = Some(index);
        if self.chat.tab == chat::PanelTab::History {
            self.show_history(cx);
        }
        self.refresh_item_info(cx);
        let columns = self.columns(window);
        self.scroll.scroll_to_item(
            index / columns,
            if old.is_some_and(|v| index < v) {
                ScrollStrategy::Top
            } else {
                ScrollStrategy::Bottom
            },
        );
        cx.notify();
    }
    pub(super) fn step(
        &mut self,
        delta: isize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_trash() {
            let next = self.trash.next(delta);
            self.select_trash(next, extend, false, window, cx);
            return;
        }
        self.step_entries(delta * self.columns(window) as isize, extend, window, cx);
    }
    fn step_entries(
        &mut self,
        delta: isize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.entries.is_empty() {
            return;
        }
        let last = self.entries.len() - 1;
        let next = self.cursor.map_or(if delta < 0 { last } else { 0 }, |i| {
            i.saturating_add_signed(delta).min(last)
        });
        self.select(next, extend, false, window, cx)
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
        if self.special == Some(SpecialPlace::Recents) {
            return header
                .gap(px(8.))
                .child(recent_heading("Name").w(gpui::relative(0.38)))
                .child(recent_heading("Date Modified").flex_1())
                .child(recent_heading("Where").w(gpui::relative(0.26)));
        }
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
                Description::new(("file-column", i), Role::ColumnHeader, title)
                    .properties(|node| {
                        if sort == self.sort {
                            node.set_sort_direction(if self.descending {
                                SortDirection::Descending
                            } else {
                                SortDirection::Ascending
                            });
                            node.set_description(if self.descending {
                                "Descending"
                            } else {
                                "Ascending"
                            });
                        }
                    })
                    .press(
                        div()
                            .id(("heading", i))
                            .control_feedback()
                            .when(width == 0., |d| d.flex_1().min_w_0())
                            .when(width > 0., |d| d.w(px(width)).flex_shrink_0())
                            .when(sort == Sort::Size, |d| d.pr(px(14.)).text_right())
                            .text_color(rgb(if sort == self.sort {
                                Color::Text
                            } else {
                                MUTED
                            }))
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
    fn entry_glyph(
        &mut self,
        entry: &FileEntry,
        size: f32,
        opacity: Option<f32>,
        badge: bool,
    ) -> gpui::AnyElement {
        match self.entry_icons.get(entry) {
            crate::file_icons::EntryIcon::Folder(id) => styled_glyph(
                true,
                id.is_some(),
                id.as_ref().and_then(|id| self.extras.styles.get(id)),
                size,
            )
            .when(badge, |glyph| glyph.child(link_badge(false)))
            .when_some(opacity, |glyph, opacity| glyph.opacity(opacity))
            .into_any_element(),
            crate::file_icons::EntryIcon::File(icon) => {
                let image = icon
                    .draw(size)
                    .when_some(opacity, |glyph, opacity| glyph.opacity(opacity));
                if badge {
                    div()
                        .relative()
                        .size(px(size))
                        .flex_shrink_0()
                        .child(image)
                        .child(link_badge(false))
                        .into_any_element()
                } else {
                    image.into_any_element()
                }
            }
        }
    }
    fn entry(&mut self, i: usize, layout: &RowLayout, cx: &mut Context<Self>) -> gpui::AnyElement {
        let file = self.entries[i].clone();
        let folder = file.kind == EntryKind::Folder;
        let spotlighted = folder && self.tour.is_expected_folder(&file.path);
        let changed = self.worker_changed(&file.path);
        let selected = self.selected.contains(&file.path);
        let cut = crate::file_clipboard::is_cut(&file.path, cx);
        let hidden = file.name.starts_with('.');
        let name_opacity = if cut {
            Some(0.45)
        } else if hidden {
            Some(0.55)
        } else {
            None
        };
        let RowLayout {
            focused,
            grid,
            accessible,
            compact,
            column_widths: [date_width, size_width, kind_width],
            ..
        } = *layout;
        let folder = file.kind == EntryKind::Folder;
        let link = self.entries.link_label(&file.path);
        let is_link = link.is_some();
        let icon_opacity = (link == Some("Broken Link"))
            .then_some(0.5)
            .or(name_opacity);
        let kind = (accessible || !grid && !compact && self.special.is_none())
            .then(|| link.map_or_else(|| kind_label(&file), str::to_owned));
        let modified = file
            .modified
            .zip(layout.now)
            .map(|(time, now)| friendly_date(chrono::DateTime::from(time), now));
        let size = if grid && !accessible {
            None
        } else if folder {
            match self.measurement(&file.path) {
                Some(item_info::Measurement::Ready(value)) => Some(measured_size_text(value)),
                _ => None,
            }
        } else {
            file.size_bytes.map(bytes)
        };
        let mut out = div()
            .id(("entry", i))
            .when(selected && spotlighted, |d| {
                d.relative().children(self.tour.mark(tour::Step::Open, cx))
            })
            .when(selected && focused, |d| {
                d.text_color(gpui::rgb(crate::appearance::selection_text()))
            })
            .flex()
            .min_w_0()
            .items_center()
            .rounded(px(5.))
            .when(!grid, |d| d.overflow_hidden())
            .map(|d| {
                if selected && !grid {
                    d.bg(gpui::rgb(crate::appearance::selection_color(focused)))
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
                        if this.entries[i].kind == EntryKind::Folder
                            && (mods.control || mods.platform)
                        {
                            cx.emit(tabs::TabEvent::Open(path));
                        } else {
                            this.open_entry(i, w, cx);
                        }
                    }
                }
            }));
        if grid {
            const GLYPH: f32 = 46.;
            const ART_WIDTH: f32 = 74.;
            const ART_HEIGHT: f32 = 55.;
            const ART_TOP: f32 = 4.;
            let picture = self.thumbnail(&file, cx);
            let artwork = if picture.is_none()
                && !selected
                && !is_link
                && !folder
                && let crate::file_icons::EntryIcon::File(icon) = self.entry_icons.get(&file)
            {
                icon.draw(GLYPH)
                    .absolute()
                    .top(px(ART_TOP + (ART_HEIGHT - GLYPH) / 2.))
                    .left(px((selection_rectangle::GRID_WIDTH - GLYPH) / 2.))
                    .when_some(icon_opacity, |icon, opacity| icon.opacity(opacity))
                    .into_any_element()
            } else {
                let art = match picture {
                    Some(pic) => gpui::img(pic)
                        .w(px(ART_WIDTH))
                        .h(px(48.))
                        .object_fit(gpui::ObjectFit::Contain)
                        .when_some(icon_opacity, |icon, opacity| icon.opacity(opacity))
                        .into_any_element(),
                    None => self.entry_glyph(&file, GLYPH, icon_opacity, false),
                };
                row()
                    .justify_center()
                    .w(px(ART_WIDTH))
                    .h(px(ART_HEIGHT))
                    .mt(px(ART_TOP))
                    .when(selected, |art| {
                        art.rounded(px(10.)).bg(rgb(Color::ControlSelected))
                    })
                    .child(art)
                    .when(is_link, |icon| icon.relative().child(link_badge(true)))
                    .into_any_element()
            };
            let name = div()
                .min_w_0()
                .max_w_full()
                .text_center()
                .text_size(px(12.))
                .line_height(px(16.))
                .px(px(4.))
                .py(px(1.))
                .whitespace_normal()
                .when(!selected, |d| d.line_clamp(2).text_ellipsis())
                .when(selected, |d| {
                    d.rounded(px(4.))
                        .bg(gpui::rgb(crate::appearance::selection_color(focused)))
                })
                .when_some(name_opacity, |name, opacity| name.opacity(opacity))
                .when(changed, |name| {
                    name.child(worker_change_dot(i, selected && focused))
                })
                .child(file.name.clone());
            let name = if selected {
                icon_caption::deferred(
                    row()
                        .absolute()
                        .top(px(61.))
                        .left(px(3.))
                        .right(px(3.))
                        .justify_center()
                        .child(name),
                )
            } else {
                name.absolute()
                    .top(px(61.))
                    .left(px(3.))
                    .right(px(3.))
                    .into_any_element()
            };
            out = out
                .relative()
                .w(px(selection_rectangle::GRID_WIDTH))
                .h(px(selection_rectangle::GRID_HEIGHT))
                .flex_col()
                .child(artwork)
                .child(name);
        } else if self.special == Some(SpecialPlace::Recents) {
            out = out
                .h(px(crate::appearance::row_height()))
                .w_full()
                .px(px(8.))
                .gap(px(8.))
                .child(
                    row()
                        .w(gpui::relative(0.38))
                        .gap(px(7.))
                        .min_w_0()
                        .child(self.entry_glyph(&file, 19., icon_opacity, false))
                        .child(
                            div()
                                .truncate()
                                .when_some(name_opacity, |name, opacity| name.opacity(opacity))
                                .child(file.name.clone()),
                        ),
                )
                .child(
                    caption(modified.as_deref().unwrap_or_default().to_owned())
                        .flex_1()
                        .truncate(),
                )
                .child(
                    caption(self.recent_location(&file.path))
                        .w(gpui::relative(0.26))
                        .truncate(),
                );
        } else {
            let mut name = row()
                .id(("entry-name", i))
                .max_w_full()
                .min_w_0()
                .mr(px(8.))
                .gap(px(7.))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.finish_rectangle(cx);
                    }),
                )
                .child(self.entry_glyph(&file, 19., icon_opacity, is_link))
                .child(
                    div()
                        .min_w_0()
                        .when_some(name_opacity, |name, opacity| name.opacity(opacity))
                        .truncate()
                        .child(file.name.clone()),
                )
                .when(changed, |r| {
                    r.child(worker_change_dot(i, selected && focused))
                });
            if !self.folders.iter().any(|f| f.root == file.path) {
                let drag = crate::transfers::Dragged::from_row(file.path.clone(), cx.weak_entity());
                name = name.on_drag(drag, |drag, _, _, cx| drag.begin(cx));
            }
            out = out
                .h(px(crate::appearance::row_height()))
                .w_full()
                .px(px(8.))
                .child(name);
            // The first detail column takes up unused width. Keep that space
            // out of the name hitbox so a drag there starts the rectangle.
            if !compact {
                out = out.child(
                    caption(modified.as_deref().unwrap_or_default().to_owned())
                        .ml_auto()
                        .when(selected && focused, |d| {
                            d.text_color(gpui::rgb(crate::appearance::selection_text()))
                        })
                        .w(px(date_width))
                        .when(hidden, |cell| cell.opacity(0.55))
                        .flex_shrink_0()
                        .truncate(),
                );
            }
            out = out.child(
                caption(size.as_deref().unwrap_or("–").to_owned())
                    .when(compact, |d| d.ml_auto())
                    .when(selected && focused, |d| {
                        d.text_color(gpui::rgb(crate::appearance::selection_text()))
                    })
                    .w(px(size_width))
                    .when(hidden, |cell| cell.opacity(0.55))
                    .flex_shrink_0()
                    .pr(px(14.))
                    .text_right()
                    .truncate(),
            );
            if !compact {
                out = out.child(
                    caption(kind.as_deref().unwrap_or_default().to_owned())
                        .when(selected && focused, |d| {
                            d.text_color(gpui::rgb(crate::appearance::selection_text()))
                        })
                        .w(px(kind_width))
                        .when(hidden, |cell| cell.opacity(0.55))
                        .flex_shrink_0()
                        .truncate(),
                );
            }
        }
        if (grid || self.special.is_some()) && !self.folders.iter().any(|f| f.root == file.path) {
            let drag = crate::transfers::Dragged::from_row(file.path.clone(), cx.weak_entity());
            out = out.on_drag(drag, |drag, _, _, cx| drag.begin(cx));
        }
        if folder {
            out = crate::transfers::destination(out, file.path.clone(), cx).on_mouse_down(
                gpui::MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    if let Some(entry) = this
                        .entries
                        .get(i)
                        .filter(|entry| entry.kind == EntryKind::Folder)
                    {
                        cx.emit(tabs::TabEvent::OpenLocation(
                            Location::Folder(entry.path.clone()),
                            true,
                        ));
                    }
                    cx.stop_propagation();
                }),
            );
        }
        let out = out.on_mouse_down(
            gpui::MouseButton::Right,
            cx.listener(move |this, event: &gpui::MouseDownEvent, w, cx| {
                cx.stop_propagation();
                this.open_item_menu(i, event.position, w, cx);
            }),
        );
        if !accessible {
            return out.into_any_element();
        }
        let key = row_id(&file.path);
        let columns = layout.columns;
        let position = file.path;
        let description = Description::new(
            ("file-row", key.0),
            if grid {
                Role::GridCell
            } else {
                Role::ListBoxOption
            },
            file.name,
        )
        .identified_by(key)
        .properties(|node| {
            let mut detail = kind.into_iter().collect::<Vec<_>>();
            detail.extend(modified);
            detail.extend(size);
            if changed {
                detail.push("Changed by the Worker".into());
            }
            if cut {
                detail.push("Cut".into());
            }
            if self.special == Some(SpecialPlace::Recents)
                && let Some(parent) = position.parent()
            {
                detail.push(parent.display().to_string());
            }
            node.set_description(detail.join(", "));
            node.set_selected(selected);
            node.set_position_in_set(i + 1);
            node.set_size_of_set(self.entries.len());
            if grid {
                node.set_row_index(i / columns);
                node.set_column_index(i % columns);
                node.set_row_index_text(format!("Row {}", i / columns + 1));
                node.set_column_index_text(format!("Column {}", i % columns + 1));
            }
        })
        .actions(
            &[Action::Focus, Action::Click, Action::ScrollIntoView],
            Rc::new(cx.listener(move |this, request: &ActionRequest, w, cx| {
                let Some(index) = this.entries.index(&position) else {
                    return;
                };
                if request.action == Action::Click
                    && this.tour.is_expected_folder(&position)
                    && this.entries[index].kind == EntryKind::Folder
                {
                    this.open_entry(index, w, cx);
                    return;
                }
                if request.action != Action::ScrollIntoView {
                    this.select(index, false, false, w, cx);
                    return;
                }
                let row = index / this.columns(w);
                match request.data {
                    Some(ActionData::ScrollHint(ScrollHint::TopEdge | ScrollHint::TopLeft)) => {
                        this.scroll.scroll_to_item_strict(row, ScrollStrategy::Top);
                    }
                    Some(ActionData::ScrollHint(
                        ScrollHint::BottomEdge | ScrollHint::BottomRight,
                    )) => {
                        this.scroll
                            .scroll_to_item_strict(row, ScrollStrategy::Bottom);
                    }
                    _ => this.scroll.scroll_to_item(row, ScrollStrategy::Center),
                }
                cx.notify();
            })),
        );
        let description = if spotlighted {
            description.with_parent(tour::dialog_id())
        } else {
            description
        };
        description.wrap(out).into_any_element()
    }
    pub(super) fn files(&self, window: &Window, cx: &Context<Self>) -> Div {
        let columns = self.columns(window);
        let grid = self.mode == ViewMode::Icons && self.special.is_none();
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
                if this.special.is_some() {
                    return;
                }
                if !key.modifiers.modified()
                    || key.modifiers.shift
                        && !key.modifiers.control
                        && !key.modifiers.alt
                        && !key.modifiers.platform
                {
                    if this.mode == ViewMode::Icons && matches!(key.key.as_str(), "left" | "right")
                    {
                        let delta = if key.key == "left" { -1 } else { 1 };
                        this.step_entries(delta, key.modifiers.shift, w, cx);
                        cx.stop_propagation();
                        w.prevent_default();
                        return;
                    }
                    if let Some(text) = &key.key_char
                        && let Some(typed) = text.chars().next()
                        && text.chars().count() == 1
                        && !typed.is_whitespace()
                        && !typed.is_control()
                    {
                        let index = this.type_select.typed(
                            typed,
                            std::time::Instant::now(),
                            this.cursor,
                            this.entries.iter().map(|entry| entry.name.as_str()),
                        );
                        if let Some(index) = index {
                            this.select(index, false, false, w, cx);
                            cx.stop_propagation();
                            w.prevent_default();
                            return;
                        }
                    }
                }
                if key.key != "menu" && !(key.key == "f10" && key.modifiers.shift) {
                    return;
                }
                if let Some((index, entry)) = this
                    .cursor
                    .and_then(|index| this.entries.get(index).map(|entry| (index, entry)))
                    .filter(|(_, entry)| this.selected.contains(&entry.path))
                {
                    let position = this
                        .accessibility
                        .file_menu_position(&entry.path, w)
                        .unwrap_or_else(|| gpui::point(px(this.side_width(w) + 16.), px(92.)));
                    this.open_item_menu(index, position, w, cx);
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
        let unavailable = self.special.is_none() && self.folder_unavailable;
        if self.entries.is_empty() {
            let message: SharedString = if self.loading {
                "Loading…".into()
            } else if unavailable {
                self.error
                    .clone()
                    .map_or_else(|| "Couldn’t load this folder.".into(), Into::into)
            } else if self.special == Some(SpecialPlace::Recents) {
                "Nothing has changed in the last 30 days.".into()
            } else {
                "This folder is empty.".into()
            };
            list = list.child(
                column()
                    .m_auto()
                    .items_center()
                    .gap_2()
                    .child(caption(message))
                    .when(unavailable && !self.loading, |body| {
                        body.child(
                            Description::new("retry-folder", Role::Button, "Try Again").press(
                                text_button("retry-folder", "Try Again"),
                                cx.listener(|this, _, w, cx| this.load(w, cx)),
                            ),
                        )
                        .when_some(
                            self.path.parent().map(Path::to_owned),
                            |body, parent| {
                                body.child(
                                    Description::new(
                                        "enclosing-folder",
                                        Role::Button,
                                        "Go to Enclosing Folder",
                                    )
                                    .press(
                                        text_button("enclosing-folder", "Go to Enclosing Folder"),
                                        cx.listener(move |this, _, w, cx| {
                                            this.go(parent.clone(), w, cx)
                                        }),
                                    ),
                                )
                            },
                        )
                    })
                    .when(
                        !self.loading && !unavailable && self.special.is_none(),
                        |empty| {
                            empty.child(
                                Description::new("empty-new-folder", Role::Button, "New Folder…")
                                    .press(
                                        text_button("empty-new-folder", "New Folder…"),
                                        cx.listener(|this, _, w, cx| this.new_folder_here(w, cx)),
                                    ),
                            )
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
                        let accessible = this.accessibility.is_listening();
                        let layout = RowLayout {
                            columns,
                            grid,
                            accessible,
                            focused: this.focus.is_focused(w)
                                && !crate::dialog::active(w, cx)
                                && w.is_window_active(),
                            compact: this.compact(w),
                            column_widths: this.table_columns(w),
                            now: (!grid || accessible).then(chrono::Local::now),
                        };
                        let detents = cx.compositor_name() == "X11";
                        range
                            .map(|line| {
                                let start = line * columns;
                                let end = (start + columns).min(this.entries.len());
                                let row = row()
                                    .w_full()
                                    .children((start..end).map(|i| this.entry(i, &layout, cx)));
                                // X11 sends a conventional wheel detent as three lines.
                                // Pointing devices with continuous deltas keep GPUI's handling.
                                let row = row.when(detents, |row| {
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
                                });
                                if grid && accessible {
                                    Description::new(
                                        ("file-icon-row", line),
                                        Role::Row,
                                        format!("Row {}", line + 1),
                                    )
                                    .properties(|node| node.set_row_index(line))
                                    .wrap(row)
                                    .into_any_element()
                                } else {
                                    row.into_any_element()
                                }
                            })
                            .collect()
                    }),
                )
                .track_scroll(self.scroll.clone())
                .flex_1(),
            );
        }
        let name = if self.special == Some(SpecialPlace::Recents) {
            "Recent files".into()
        } else {
            format!("{} contents", self.place_name())
        };
        let listing = Description::new(
            "file-contents",
            if grid { Role::Grid } else { Role::ListBox },
            name,
        )
        .focused_with(self.focus.clone())
        .properties(|node| {
            node.set_multiselectable();
            if grid {
                node.set_row_count(self.entries.len().div_ceil(columns));
                node.set_column_count(columns);
            }
            if let Some(entry) = self.cursor.and_then(|index| self.entries.get(index)) {
                node.set_active_descendant(row_id(&entry.path));
            }
        })
        .actions(
            &[Action::ScrollDown, Action::ScrollUp],
            Rc::new(cx.listener(|this, request: &ActionRequest, _, cx| {
                let scroll = this.scroll.0.borrow();
                let Some(size) = scroll.last_item_size else {
                    return;
                };
                let offset = scroll.base_handle.offset();
                let page = size.item.height;
                let delta = if request.action == Action::ScrollDown {
                    -page
                } else {
                    page
                };
                let max_scroll = (size.contents.height - page).max(px(0.));
                let y = (offset.y + delta).clamp(-max_scroll, px(0.));
                if y != offset.y {
                    scroll.base_handle.set_offset(gpui::point(offset.x, y));
                    cx.notify();
                }
            })),
        )
        .wrap(
            list.relative()
                .when(self.special.is_none() && !self.entries.is_empty(), |list| {
                    list.capture_any_mouse_down(cx.listener(move |this, event, w, cx| {
                        this.start_rectangle(columns, event, w, cx);
                    }))
                })
                .when(self.selection_rectangle.is_some(), |list| {
                    list.child(self.rectangle_overlay(cx))
                })
                .child(crate::controls::scrollbar(
                    "file-scrollbar",
                    &self.scroll,
                    self.focus.clone(),
                )),
        );
        area = area.child(listing);
        if self.entries.truncated {
            let note = "Some items are not shown. This folder holds more than the 200,000 items AmpleFile lists at once.";
            area = area.child(
                Description::new("listing-limit", Role::Status, note)
                    .wrap(caption(note).px(px(12.)).py(px(5.))),
            );
        }
        area.child(self.path_bar(window, cx))
    }
}

#[derive(Default)]
pub(crate) struct TypeSelect {
    prefix: String,
    last: Option<std::time::Instant>,
}

impl TypeSelect {
    fn typed<'a>(
        &mut self,
        key: char,
        now: std::time::Instant,
        cursor: Option<usize>,
        names: impl Iterator<Item = &'a str> + Clone,
    ) -> Option<usize> {
        const INTERVAL: std::time::Duration = std::time::Duration::from_millis(900);
        if self
            .last
            .is_none_or(|last| now.duration_since(last) >= INTERVAL)
        {
            self.prefix.clear();
        }
        self.last = Some(now);
        self.prefix.extend(key.to_lowercase());
        let matches_prefix = |name: &str, prefix: &str| {
            if name.is_ascii() {
                name.get(..prefix.len())
                    .is_some_and(|part| part.eq_ignore_ascii_case(prefix))
            } else {
                name.to_lowercase().starts_with(prefix)
            }
        };
        let find = |prefix: &str| {
            let start = cursor
                .filter(|_| prefix.chars().count() == 1)
                .map_or(0, |index| index + 1);
            names
                .clone()
                .enumerate()
                .skip(start)
                .find(|(_, name)| matches_prefix(name, prefix))
                .or_else(|| {
                    names
                        .clone()
                        .enumerate()
                        .take(start)
                        .find(|(_, name)| matches_prefix(name, prefix))
                })
                .map(|(index, _)| index)
        };
        let result = find(&self.prefix);
        if result.is_none()
            && self.prefix.chars().count() > 1
            && self
                .prefix
                .chars()
                .all(|letter| Some(letter) == key.to_lowercase().next())
        {
            self.prefix.clear();
            self.prefix.extend(key.to_lowercase());
            find(&self.prefix)
        } else {
            result
        }
    }
}

#[cfg(test)]
mod type_select_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn rapid_keys_choose_prefixes_and_repeat_cycles_with_wraparound() {
        let mut typing = TypeSelect::default();
        let names = ["Archive", "Apricot", "Book", "Blueprint", "Étude"];
        let start = Instant::now();
        let mut input = |key, milliseconds, current| {
            typing.typed(
                key,
                start + Duration::from_millis(milliseconds),
                current,
                names.into_iter(),
            )
        };
        assert_eq!(input('a', 0, None), Some(0));
        assert_eq!(input('A', 100, Some(0)), Some(1));
        assert_eq!(input('a', 200, Some(1)), Some(0));
        assert_eq!(input('p', 300, Some(0)), Some(1));
        assert_eq!(input('b', 1500, Some(1)), Some(2));
        assert_eq!(input('l', 1600, Some(2)), Some(3));
        assert_eq!(input('é', 3000, Some(3)), Some(4));
    }
}

#[cfg(test)]
mod measured_size_tests {
    use super::*;
    use amplefile_core::FolderSize;

    #[test]
    fn partial_sizes_are_marked_as_a_lower_bound() {
        let size = FolderSize {
            bytes: 3072,
            complete: true,
            ..FolderSize::default()
        };
        assert_eq!(measured_size_text(&size), "3.0 KB");
        assert_eq!(
            measured_size_text(&FolderSize {
                complete: false,
                ..size.clone()
            }),
            "≥ 3.0 KB"
        );
        assert_eq!(
            measured_size_text(&FolderSize {
                unreadable: 1,
                ..size
            }),
            "≥ 3.0 KB"
        );
    }
}
