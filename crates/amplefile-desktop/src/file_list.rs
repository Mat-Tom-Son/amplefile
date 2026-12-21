mod icon_caption;
mod icon_position;
pub(crate) use icon_position::IconAnchor;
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
use crate::views::{BLUE, caption, column, row};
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
        .child(icons::glyph("file-link", width - tokens::SPACE_3))
}

impl FileManager {
    fn first_row_frame(&mut self, window: &Window) {
        let Some(marker) = self.chrome.ready_marker.take() else {
            return;
        };
        let evidence = serde_json::json!({"folder":self.nav.path,"count":self.browser.entries.len(),"first":self.browser.entries[0].name});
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
    pub(super) fn select(
        &mut self,
        index: usize,
        extend: bool,
        toggle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.is_trash() {
            self.select_trash(index, extend, toggle, window, cx);
            return;
        }
        let Some(scroll) = self.browser.select(index, extend, toggle) else {
            return;
        };
        self.focus.focus(window);
        if self.chat.tab == chat::PanelTab::History {
            self.show_history(cx);
        }
        self.refresh_item_info(cx);
        let columns = self.columns(window);
        self.browser.scroll.scroll_to_item(index / columns, scroll);
        cx.notify();
    }
    pub(super) fn step(
        &mut self,
        delta: isize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.is_trash() {
            let next = self.browser.trash.next(delta);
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
        if self.browser.entries.is_empty() {
            return;
        }
        let last = self.browser.entries.len() - 1;
        let next = self
            .browser
            .cursor
            .map_or(if delta < 0 { last } else { 0 }, |i| {
                i.saturating_add_signed(delta).min(last)
            });
        self.select(next, extend, false, window, cx)
    }
    pub(super) fn change_file_view(
        &mut self,
        mode: ViewMode,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.browser.mode == mode {
            return;
        }
        let browser = &self.browser;
        let selection = browser
            .cursor
            .filter(|&index| {
                browser
                    .entries
                    .get(index)
                    .is_some_and(|e| browser.selected.contains(&e.path))
            })
            .or_else(|| browser.first_selected_row());
        // Preserve an item rather than reusing a pixel offset across layouts.
        let anchor = selection.or_else(|| {
            if let Some(icon) = browser.visible_icon() {
                return Some(icon.index());
            }
            let scroll = browser.scroll.0.borrow();
            let height = scroll.last_item_size?.contents.height;
            if height <= Pixels::ZERO {
                return None;
            }
            let columns = self.columns(window);
            let rows = browser.entries.len().div_ceil(columns);
            let top = -scroll.base_handle.offset().y / height;
            Some(
                ((top * rows as f32) as usize * columns)
                    .min(browser.entries.len().saturating_sub(1)),
            )
        });
        self.settle_file_contents();
        self.browser.mode = mode;
        self.save_view(cx);
        self.browser.scroll = Default::default();
        self.browser.icon_columns = 0;
        self.browser.icon_anchor = if mode == ViewMode::Icons && selection.is_none() {
            anchor.map(IconAnchor::first)
        } else {
            None
        };
        if let Some(item) = anchor.filter(|&i| i < self.browser.entries.len()) {
            let strategy = if selection.is_some() {
                ScrollStrategy::Center
            } else {
                ScrollStrategy::Top
            };
            self.browser
                .scroll
                .scroll_to_item_strict(item / self.columns(window), strategy);
        }
        cx.notify();
    }

    pub fn columns(&self, window: &Window) -> usize {
        if self.browser.mode == ViewMode::List {
            return 1;
        }
        FileTile::columns(self.contents_width(window))
    }

    pub(super) fn contents_width(&self, window: &Window) -> Pixels {
        window.viewport_size().width
            - Pixels::from(self.side_width(window))
            - if self.inspector.visible {
                Pixels::from(self.panel_width(window))
            } else {
                Pixels::ZERO
            }
    }

    fn table_columns(&self, window: &Window) -> [Pixels; 3] {
        let width = self.contents_width(window);
        let scale = crate::appearance::geometry().text_scale.factor();
        if self.nav.special == Some(SpecialPlace::Recents) {
            return ResultColumns::search(width);
        }
        if width <= tokens::FILE_PANE_MIN_WIDTH * scale.max(1.) {
            [Pixels::ZERO; 3]
        } else if width <= tokens::FILE_COMPACT_WIDTH {
            [
                tokens::FILE_COMPACT_MODIFIED_COLUMN * scale.max(1.),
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
        let header = if self.nav.special == Some(SpecialPlace::Recents) {
            header
                .child(recent_heading(ui, "Name", 0).flex_1())
                .child(ResultColumns::detail(recent_heading(
                    ui,
                    "Date Modified",
                    1,
                )))
                .when(self.table_columns(window)[2] > Pixels::ZERO, |row| {
                    row.child(ResultColumns::location(recent_heading(ui, "Where", 2)))
                })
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
                        if sort == self.browser.sort {
                            node.set_sort_direction(if self.browser.descending {
                                SortDirection::Descending
                            } else {
                                SortDirection::Ascending
                            });
                            node.set_description(if self.browser.descending {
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
                            .when(sort == self.browser.sort, |cell| {
                                cell.text_color(ui.palette.text)
                            })
                            .when(sort == self.browser.sort, |header| {
                                header.child(icons::glyph(
                                    if self.browser.descending {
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
        self.browser.slide = Some((motion::FolderSlide::Settle, None));
    }

    pub(super) fn paint_file_contents(&mut self, window: &Window, contents: Div) -> Div {
        let Some((direction, started)) = &mut self.browser.slide else {
            return contents;
        };
        if crate::appearance::reduce_motion() {
            self.browser.slide = None;
            return contents;
        }
        if self.nav.loading && *direction != motion::FolderSlide::Settle {
            return contents;
        }
        let start = *started.get_or_insert_with(std::time::Instant::now);
        if start.elapsed() >= std::time::Duration::from_millis(220) {
            self.browser.slide = None;
            return contents;
        }
        direction.apply(start, window, contents)
    }

    pub(super) fn files(&mut self, window: &Window, cx: &Context<Self>) -> Div {
        let dragging = cx.has_active_drag();
        if self.browser.dragging && !dragging {
            self.browser.drop_ended = Some(std::time::Instant::now());
        }
        self.browser.dragging = dragging;
        if self.browser.drop_ended.is_some_and(|ended| {
            ended.elapsed().as_millis() >= 140 || crate::appearance::reduce_motion()
        }) {
            self.browser.drop_ended = None;
        }
        let drop_feedback = dragging || self.browser.drop_ended.is_some();
        let columns = self.columns(window);
        let grid = self.browser.mode == ViewMode::Icons && self.nav.special.is_none();
        let frame = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.toolbar(window, cx))
            .children(self.nav.tab_strip.clone());
        if self.nav.is_trash() {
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
            .key_context(file_actions::list_context(self.nav.special))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
                let key = &event.keystroke;
                if this.nav.special.is_some() {
                    return;
                }
                if !key.modifiers.modified()
                    || key.modifiers.shift
                        && !key.modifiers.control
                        && !key.modifiers.alt
                        && !key.modifiers.platform
                {
                    if this.browser.mode == ViewMode::Icons
                        && matches!(key.key.as_str(), "left" | "right")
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
                        let index = this.browser.type_select.typed(
                            typed,
                            std::time::Instant::now(),
                            this.browser.cursor,
                            this.browser.entries.iter().map(|entry| entry.name.as_str()),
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
                    .browser
                    .cursor
                    .and_then(|index| this.browser.entries.get(index).map(|entry| (index, entry)))
                    .filter(|(_, entry)| this.browser.selected.contains(&entry.path))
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
        #[cfg(target_os = "macos")]
        {
            list = crate::mac_menu::file_edits(list, &self.focus, self.nav.special);
        }
        if self.nav.special.is_none() && !self.nav.unavailable {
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
            list = crate::transfers::destination(list, self.nav.path.clone(), cx).on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, w, cx| {
                    this.open_background_menu(event.position, w, cx);
                }),
            );
        }
        let unavailable = self.nav.special.is_none() && self.nav.unavailable;
        if self.browser.entries.is_empty() {
            let message: SharedString = if self.nav.loading {
                "Loading…".into()
            } else if unavailable {
                self.chrome
                    .error
                    .clone()
                    .map_or_else(|| "Couldn’t load this folder.".into(), Into::into)
            } else if self.nav.special == Some(SpecialPlace::Recents) {
                "Nothing has changed in the last 30 days.".into()
            } else {
                "This folder is empty.".into()
            };
            list = list.child(
                EmptyFiles::layout(crate::appearance::ui())
                    .child(message)
                    .when(unavailable && !self.nav.loading, |body| {
                        body.child(
                            Description::new("retry-folder", Role::Button, "Try Again").press(
                                text_button("retry-folder", "Try Again"),
                                cx.listener(|this, _, w, cx| this.load(w, cx)),
                            ),
                        )
                        .when_some(
                            self.nav.path.parent().map(Path::to_owned),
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
                        !self.nav.loading && !unavailable && self.nav.special.is_none(),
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
            if grid {
                self.browser.reflow_icons(columns);
            }
            list = list.child(
                uniform_list(
                    "files",
                    self.browser.entries.len().div_ceil(columns),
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
                            focused: (this.focus.is_focused(w) || this.inspector.preview.is_some())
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
                                let end = (start + columns).min(this.browser.entries.len());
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
                                            let scroll = this.browser.scroll.0.borrow();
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
                .track_scroll(self.browser.scroll.clone())
                .flex_1(),
            );
        }
        let name = if self.nav.special == Some(SpecialPlace::Recents) {
            "Recent files".into()
        } else {
            format!("{} contents", self.nav.place_name())
        };
        let listing = list
            .relative()
            .when(
                self.nav.special.is_none() && !self.browser.entries.is_empty(),
                |list| {
                    list.capture_any_mouse_down(cx.listener(move |this, event, w, cx| {
                        this.start_rectangle(columns, event, w, cx);
                    }))
                    // A move or release can follow the press before the next
                    // paint. Keep the capture handlers in the current scene.
                    .child(self.rectangle_overlay(cx))
                },
            )
            .child(crate::controls::scrollbar(
                "file-scrollbar",
                &self.browser.scroll,
                self.focus.clone(),
            ));
        let clip = column().flex_1().min_h_0().overflow_hidden();
        area = area.child(if self.browser.slide.is_some() {
            let moving = column().flex_1().min_h_0().child(listing);
            clip.child(self.paint_file_contents(window, moving))
        } else {
            clip.child(listing)
        });
        if self.browser.entries.truncated {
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
                node.set_description(crate::places::item_count(self.browser.entries.len()));
                if grid {
                    node.set_row_count(self.browser.entries.len().div_ceil(columns));
                    node.set_column_count(columns);
                } else {
                    node.set_row_count(self.browser.entries.len() + 1);
                    let count = if self.nav.special == Some(SpecialPlace::Recents) {
                        2 + usize::from(self.table_columns(window)[2] > Pixels::ZERO)
                    } else {
                        1 + self
                            .table_columns(window)
                            .into_iter()
                            .filter(|width| *width > Pixels::ZERO)
                            .count()
                    };
                    node.set_column_count(count);
                }
                if let Some(entry) = self
                    .browser
                    .cursor
                    .and_then(|index| self.browser.entries.get(index))
                {
                    node.set_active_descendant(row_id(&entry.path));
                }
            })
            .actions(
                &[Action::ScrollDown, Action::ScrollUp],
                Rc::new(cx.listener(|this, request: &ActionRequest, _, cx| {
                    let scroll = this.browser.scroll.0.borrow();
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

/// The listing and its selection, display options and transient file interactions.
pub(super) struct FileBrowser {
    pub(crate) entries: file_list::Listing,
    pub(crate) icons: file_icons::EntryIcons,
    pub(crate) selected: BTreeSet<PathBuf>,
    pub(crate) rectangle: Option<file_list::SelectionRectangle>,
    pub(crate) background_menu: file_menu_popup::FileMenuPopup,
    pub(crate) item_menu: file_menu_popup::FileMenuPopup,
    pub(crate) cursor: Option<usize>,
    pub(crate) anchor: Option<usize>,
    pub(crate) last_click: Option<PathBuf>,
    pub(crate) trash: trash::TrashState,
    pub(crate) scroll: UniformListScrollHandle,
    icon_columns: usize,
    icon_anchor: Option<IconAnchor>,
    pub(crate) hidden: bool,
    pub(crate) mode: ViewMode,
    pub(crate) sort: Sort,
    pub(crate) descending: bool,
    pub(crate) type_select: file_list::TypeSelect,
    pub(crate) name_editor: file_actions::NameEditor,
    pub(crate) slide: Option<(motion::FolderSlide, Option<std::time::Instant>)>,
    pub(crate) drop_ended: Option<std::time::Instant>,
    pub(crate) dragging: bool,
}

impl FileBrowser {
    pub(super) fn new(window: &mut Window, cx: &mut Context<FileManager>) -> Self {
        Self {
            entries: Default::default(),
            icons: Default::default(),
            selected: BTreeSet::new(),
            rectangle: None,
            background_menu: Default::default(),
            item_menu: Default::default(),
            cursor: None,
            anchor: None,
            last_click: None,
            trash: Default::default(),
            scroll: Default::default(),
            icon_columns: 0,
            icon_anchor: None,
            hidden: false,
            mode: ViewMode::List,
            sort: Sort::Name,
            descending: false,
            type_select: Default::default(),
            name_editor: file_actions::NameEditor::new(window, cx),
            slide: None,
            drop_ended: None,
            dragging: false,
        }
    }
}

impl FileManager {
    pub(super) fn file_action_row(&self) -> Option<usize> {
        if self.nav.special == Some(SpecialPlace::Recents) {
            self.browser
                .entries
                .selected_cursor(&self.browser.selected, self.browser.cursor)
        } else {
            self.browser.cursor
        }
    }

    pub(crate) fn open_entry(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.browser.entries.get(index) else {
            return;
        };
        match e.kind {
            amplefile_core::EntryKind::Folder => self.go(e.path.clone(), window, cx),
            amplefile_core::EntryKind::Symlink => self.open_link(e.path.clone(), false, window, cx),
            _ => cx.open_with_system(&e.path),
        }
    }
    pub(crate) fn sort_by(&mut self, sort: Sort, window: &Window, cx: &mut Context<Self>) {
        self.browser.descending = sort.next_descending(self.browser.sort, self.browser.descending);
        self.browser.sort = sort;
        self.save_view(cx);
        self.load(window, cx);
        self.browser.cursor = self.browser.first_selected_row();
        self.browser.anchor = self.browser.cursor;
        cx.notify()
    }
}

impl FileBrowser {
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

    fn select(&mut self, index: usize, extend: bool, toggle: bool) -> Option<ScrollStrategy> {
        let entry = self.entries.get(index)?;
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
        Some(if old.is_some_and(|row| index < row) {
            ScrollStrategy::Top
        } else {
            ScrollStrategy::Bottom
        })
    }

    pub(crate) fn show_folder_listing(&mut self, entries: Listing, view: preferences::FolderView) {
        self.icons.clear();
        self.entries = entries;
        self.mode = view.mode;
        self.sort = view.sort;
        self.descending = view.descending;
    }

    pub(crate) fn restore_icon(&mut self, anchor: Option<IconAnchor>) {
        self.icon_columns = 0;
        self.icon_anchor = anchor.filter(|_| self.mode == ViewMode::Icons);
    }

    pub(crate) fn close_menus(&mut self) {
        self.background_menu = Default::default();
        self.item_menu = Default::default();
    }

    pub(crate) fn clear_folder(&mut self) {
        self.entries.clear();
        self.icons.clear();
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.type_select = Default::default();
        self.scroll = Default::default();
        self.restore_icon(None);
        self.rectangle = None;
    }
}
