mod icon_caption;
mod listing;
mod row;
mod selection_rectangle;
pub(crate) use listing::{Listing, Updates, link_kind};
pub(crate) use selection_rectangle::SelectionRectangle;

use super::*;
use crate::appearance::{rgb, theme::Color};
use crate::controls::{ControlFeedback, text_button};
use crate::places::{bytes, friendly_date, kind_label};
use crate::semantics::Description;
use crate::views::{BLUE, caption, column, row, styled_glyph};
use accesskit::{Action, ActionData, ActionRequest, NodeId, Role, ScrollHint, SortDirection};
use amplefile_core::EntryKind;
use amplefile_desktop::ui::{ColumnHeader, EmptyFiles, FileTile, ResultColumns, Ui, icons, tokens};
use gpui::{ClickEvent, Div, Pixels, ScrollStrategy, SharedString, div, uniform_list};
use std::rc::Rc;

pub(super) fn boot_loading(progress: f32) -> Div {
    use gpui::{PaintTransform, point};
    let art = crate::assets::brand_lockup(!crate::appearance::is_light()).map(|art| {
        div()
            .child(
                gpui::img(art)
                    .w(tokens::FILE_WINDOW_LOCKUP_WIDTH)
                    .h(tokens::FILE_WINDOW_LOCKUP_HEIGHT),
            )
            .when(progress < 1., |art| {
                let t = crate::motion::brand_entrance(progress);
                art.opacity(t).paint_transform(PaintTransform::new(
                    0.97 + 0.03 * t,
                    point(gpui::Pixels::ZERO, tokens::SPACE_6 * (1. - t)),
                    point(0.5, 0.5),
                ))
            })
    });
    let message = "Loading your Connected Folders and Workers.";
    column()
        .size_full()
        .justify_center()
        .items_center()
        .gap(tokens::SPACE_20)
        .bg(rgb(Color::Window))
        .children(art.map(|art| Description::new("boot-brand", Role::Image, "AmpleFile").wrap(art)))
        .child(
            Description::new("boot-loading", Role::Status, message)
                .properties(|node| node.set_live(accesskit::Live::Polite))
                .wrap(caption(message)),
        )
}

struct RowLayout {
    columns: usize,
    grid: bool,
    dragging: bool,
    drop_feedback: bool,
    focused: bool,
    accessible: bool,
    tile_stride: Pixels,
    column_widths: [Pixels; 3],
    ui: Ui,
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

fn recent_heading(ui: Ui, label: &'static str, column: usize) -> Div {
    div().min_w_0().h_full().child(
        Description::new(
            SharedString::from(format!("recents-column:{label}")),
            Role::ColumnHeader,
            label,
        )
        .properties(|node| node.set_column_index(column))
        .wrap(ColumnHeader::cell(ui, label, false)),
    )
}

fn worker_change_dot(path: &Path, selected: bool) -> gpui::AnyElement {
    use gpui::AnimationExt;
    let dot = div()
        .id(("worker-change", row_id(path).0))
        .size(tokens::SPACE_7)
        .flex_shrink_0()
        .rounded_full()
        .bg(if selected {
            gpui::rgb(crate::appearance::selection_text())
        } else {
            rgb(BLUE)
        })
        .tooltip(|_, cx| crate::controls::tooltip("Changed by the Worker", cx));
    if crate::appearance::reduce_motion() {
        return dot.into_any_element();
    }
    dot.with_animation(
        ("worker-change-in", row_id(path).0),
        gpui::Animation::new(std::time::Duration::from_millis(240)),
        |dot, time| {
            let progress = motion::activity_pop(time);
            dot.opacity(progress.min(1.))
                .paint_transform(gpui::PaintTransform::new(
                    progress,
                    gpui::point(gpui::Pixels::ZERO, gpui::Pixels::ZERO),
                    gpui::point(0.5, 0.5),
                ))
        },
    )
    .into_any_element()
}
fn link_badge(grid: bool) -> Div {
    let width = if grid {
        tokens::ICON_GUTTER
    } else {
        tokens::CARET_ICON
    };
    div()
        .absolute()
        .left(if grid {
            tokens::SPACE_2
        } else {
            -tokens::SPACE_2
        })
        .bottom(-tokens::SPACE_1)
        .size(width)
        .rounded(tokens::SPACE_3)
        .border_1()
        .bg(rgb(Color::Window))
        .border_color(rgb(Color::Text))
        .text_color(rgb(Color::Text))
        .flex()
        .items_center()
        .justify_center()
        .child(icons::glyph("open", width - tokens::SPACE_3))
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
        FileTile::columns(self.contents_width(window))
    }

    pub(super) fn contents_width(&self, window: &Window) -> Pixels {
        window.viewport_size().width
            - Pixels::from(self.side_width(window))
            - if self.panel {
                Pixels::from(self.panel_width(window))
            } else {
                Pixels::ZERO
            }
    }

    fn table_columns(&self, window: &Window) -> [Pixels; 3] {
        let width = self.contents_width(window);
        if width <= tokens::FILE_COMPACT_WIDTH {
            [
                tokens::FILE_COMPACT_MODIFIED_COLUMN,
                Pixels::ZERO,
                Pixels::ZERO,
            ]
        } else if width <= tokens::FILE_NARROW_WIDTH {
            [
                tokens::FILE_KIND_COLUMN,
                tokens::FILE_NARROW_SIZE_COLUMN,
                Pixels::ZERO,
            ]
        } else {
            [
                tokens::FILE_MODIFIED_COLUMN,
                tokens::FILE_SIZE_COLUMN,
                tokens::FILE_KIND_COLUMN,
            ]
        }
    }
    fn header(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let ui = crate::appearance::ui();
        let header = ColumnHeader::bar(ui, rgb(Color::Border));
        let header = if self.special == Some(SpecialPlace::Recents) {
            header
                .child(recent_heading(ui, "Name", 0).flex_1())
                .child(ResultColumns::detail(recent_heading(
                    ui,
                    "Date Modified",
                    1,
                )))
                .child(ResultColumns::location(recent_heading(ui, "Where", 2)))
        } else {
            self.folder_header(header, window, cx)
        };
        Description::new("file-header", Role::Row, "")
            .properties(|node| node.set_row_index(0))
            .wrap(header)
    }

    fn folder_header(&self, mut header: Div, window: &Window, cx: &Context<Self>) -> Div {
        let ui = crate::appearance::ui();
        let [when, bytes, kind] = self.table_columns(window);
        for (i, (title, sort, width)) in [
            ("Name", Sort::Name, Pixels::ZERO),
            ("Date Modified", Sort::Modified, when),
            ("Size", Sort::Size, bytes),
            ("Kind", Sort::Kind, kind),
        ]
        .into_iter()
        .filter(|(_, sort, width)| *sort == Sort::Name || *width > Pixels::ZERO)
        .enumerate()
        {
            header = header.child(
                Description::new(("file-column", i), Role::ColumnHeader, title)
                    .properties(|node| {
                        node.set_column_index(i);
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
                        ColumnHeader::sort_cell(ui, title, sort == Sort::Size)
                            .id(("heading", i))
                            .control_feedback()
                            .when(sort == Sort::Name, |cell| cell.flex_1())
                            .when(sort != Sort::Name, |cell| cell.w(width).flex_shrink_0())
                            .when(sort == self.sort, |cell| cell.text_color(ui.palette.text))
                            .when(sort == self.sort, |header| {
                                header.child(icons::glyph(
                                    if self.descending {
                                        "chevron-down"
                                    } else {
                                        "chevron-up"
                                    },
                                    tokens::FILE_SORT_ICON,
                                ))
                            }),
                        cx.listener(move |this, _, w, cx| this.sort_by(sort, w, cx)),
                    ),
            );
        }
        header
    }
    pub(super) fn settle_file_contents(&mut self) {
        self.folder_slide = Some((motion::FolderSlide::Settle, None));
    }

    pub(super) fn paint_file_contents(&mut self, window: &Window, contents: Div) -> Div {
        let Some((direction, started)) = &mut self.folder_slide else {
            return contents;
        };
        if crate::appearance::reduce_motion() {
            self.folder_slide = None;
            return contents;
        }
        if self.loading && *direction != motion::FolderSlide::Settle {
            return contents;
        }
        let start = *started.get_or_insert_with(std::time::Instant::now);
        if start.elapsed() >= std::time::Duration::from_millis(220) {
            self.folder_slide = None;
            return contents;
        }
        direction.apply(start, window, contents)
    }

    pub(super) fn files(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let dragging = cx.has_active_drag();
        if self.file_dragging && !dragging {
            self.file_drop_ended = Some(std::time::Instant::now());
        }
        self.file_dragging = dragging;
        if self.file_drop_ended.is_some_and(|ended| {
            ended.elapsed().as_millis() >= 140 || crate::appearance::reduce_motion()
        }) {
            self.file_drop_ended = None;
        }
        let drop_feedback = dragging || self.file_drop_ended.is_some();
        let columns = self.columns(window);
        let grid = self.mode == ViewMode::Icons && self.special.is_none();
        let frame = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.toolbar(window, cx))
            .children(self.folder_tabs.clone());
        if self.is_trash() {
            return self.trash_files(frame, window, cx);
        }
        if self.search.has_query {
            return frame
                .child(self.search_contents(window, cx))
                .child(self.path_bar(window, cx));
        }
        let mut area = column().flex_1().min_w_0().min_h_0();
        if !grid {
            area = area.child(self.header(window, cx));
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
                        .unwrap_or_else(|| {
                            gpui::point(
                                Pixels::from(this.side_width(w)) + tokens::SPACE_16,
                                tokens::TOOLBAR_HEIGHT
                                    + tokens::FILE_HEADER_HEIGHT
                                    + tokens::SPACE_8,
                            )
                        });
                    this.open_item_menu(index, position, true, w, cx);
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }))
            .flex_1()
            .min_h_0()
            .px(if grid {
                tokens::SPACE_16
            } else {
                tokens::SPACE_8
            })
            .pt(if grid {
                tokens::SPACE_16
            } else {
                tokens::SPACE_4
            })
            .when(grid, |list| {
                list.border_t(tokens::BORDER)
                    .border_color(rgb(Color::Border))
            });
        if self.special.is_none() {
            if drop_feedback {
                // Keep the outline's state out of the virtual list's element IDs.
                // The folder targets paint above this absolute background layer.
                let outline = div()
                    .id("file-contents-drop")
                    .absolute()
                    .inset_0()
                    .transition_feedback(140, None)
                    .when(dragging, |outline| {
                        // A drag-over style alone does not give a GPUI div a hitbox.
                        crate::transfers::drop_feedback(
                            outline.cursor_default(),
                            tokens::BORDER * 2.,
                            false,
                        )
                    });
                list = list.relative().child(outline);
            }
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
                EmptyFiles::layout(crate::appearance::ui())
                    .child(message)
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
                        if (grid && !range.is_empty()) || range.contains(&0) {
                            this.first_row_frame(w);
                        }
                        let accessible = this.accessibility.is_listening();
                        let layout = RowLayout {
                            columns,
                            grid,
                            dragging,
                            drop_feedback,
                            accessible,
                            focused: (this.focus.is_focused(w) || this.preview.is_some())
                                && !crate::dialog::active(w, cx)
                                && w.is_window_active(),
                            tile_stride: FileTile::stride(this.contents_width(w), columns),
                            ui: crate::appearance::file_ui(),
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
                                    .when(grid, |row| {
                                        row.items_start()
                                            .h(tokens::FILE_TILE_STRIDE)
                                            .gap(tokens::SPACE_6)
                                    })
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
                                                .max(Pixels::ZERO);
                                            let old = scroll.base_handle.offset();
                                            let next = (old.y + tokens::X11_WHEEL_LINE * lines.y)
                                                .clamp(-max_y, Pixels::ZERO);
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
                .when(grid, |list| {
                    list.with_item_size(gpui::size(
                        (self.contents_width(window) - tokens::SPACE_16 * 2.).max(Pixels::ZERO),
                        tokens::FILE_TILE_STRIDE,
                    ))
                })
                .track_scroll(self.scroll.clone())
                .flex_1(),
            );
        }
        let name = if self.special == Some(SpecialPlace::Recents) {
            "Recent files".into()
        } else {
            format!("{} contents", self.place_name())
        };
        let listing = list
            .relative()
            .when(self.special.is_none() && !self.entries.is_empty(), |list| {
                list.capture_any_mouse_down(cx.listener(move |this, event, w, cx| {
                    this.start_rectangle(columns, event, w, cx);
                }))
                // A move or release can follow the press before the next
                // paint. Keep the capture handlers in the current scene.
                .child(self.rectangle_overlay(cx))
            })
            .child(crate::controls::scrollbar(
                "file-scrollbar",
                &self.scroll,
                self.focus.clone(),
            ));
        let clip = column().flex_1().min_h_0().overflow_hidden();
        area = area.child(if self.folder_slide.is_some() {
            let moving = column().flex_1().min_h_0().child(listing);
            clip.child(self.paint_file_contents(window, moving))
        } else {
            clip.child(listing)
        });
        if self.entries.truncated {
            let note = "Some items are not shown. This folder holds more than the 200,000 items AmpleFile lists at once.";
            area = area.child(
                Description::new("listing-limit", Role::Status, note)
                    .wrap(caption(note).px(tokens::SPACE_12).py(tokens::SPACE_5)),
            );
        }
        let listing_tree = Description::new("file-contents", Role::Grid, name)
            .focused_with(self.focus.clone())
            .properties(|node| {
                node.set_multiselectable();
                if grid {
                    node.set_row_count(self.entries.len().div_ceil(columns));
                    node.set_column_count(columns);
                } else {
                    node.set_row_count(self.entries.len() + 1);
                    let count = if self.special == Some(SpecialPlace::Recents) {
                        3
                    } else {
                        1 + self
                            .table_columns(window)
                            .into_iter()
                            .filter(|width| *width > Pixels::ZERO)
                            .count()
                    };
                    node.set_column_count(count);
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
                    let max_scroll = (size.contents.height - page).max(Pixels::ZERO);
                    let y = (offset.y + delta).clamp(-max_scroll, Pixels::ZERO);
                    if y != offset.y {
                        scroll.base_handle.set_offset(gpui::point(offset.x, y));
                        cx.notify();
                    }
                })),
            )
            .wrap(area);
        frame.child(listing_tree).child(self.path_bar(window, cx))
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
