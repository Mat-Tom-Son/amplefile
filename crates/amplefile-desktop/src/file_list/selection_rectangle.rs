//! The rectangle updates just the entering and leaving cells. Idle lists
//! have one mouse-down handler and no rectangle paint or move/up handlers.
use super::*;
use gpui::{
    Bounds, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, canvas, fill,
    point, size,
};
use std::time::Duration;

#[derive(Clone, Copy)]
struct Layout {
    columns: usize,
    grid: bool,
    width: Pixels,
    row_height: Pixels,
    column_stride: Pixels,
}

// Half-open intervals in the virtual grid, independent of which rows are painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cells {
    top: usize,
    bottom: usize,
    left: usize,
    right: usize,
}

impl Cells {
    fn valid(self) -> Option<Self> {
        (self.top < self.bottom && self.left < self.right).then_some(self)
    }

    fn indices(self, columns: usize, count: usize) -> impl Iterator<Item = usize> {
        (self.top..self.bottom)
            .flat_map(move |row| (self.left..self.right).map(move |col| row * columns + col))
            .take_while(move |&index| index < count)
    }

    fn last(self, columns: usize, count: usize) -> Option<usize> {
        let tail = (self.bottom - 1) * columns;
        let available = count.saturating_sub(tail).min(self.right);
        if available > self.left {
            Some(tail + available - 1)
        } else if self.bottom - self.top > 1 {
            Some(tail - columns + self.right - 1)
        } else {
            None
        }
    }

    fn outside(self, other: Option<Self>) -> impl Iterator<Item = Self> {
        let mut parts = [None; 4];
        let overlap = other.and_then(|other| {
            Self {
                top: self.top.max(other.top),
                bottom: self.bottom.min(other.bottom),
                left: self.left.max(other.left),
                right: self.right.min(other.right),
            }
            .valid()
        });
        if let Some(overlap) = overlap {
            parts = [
                Self {
                    bottom: overlap.top,
                    ..self
                }
                .valid(),
                Self {
                    top: overlap.bottom,
                    ..self
                }
                .valid(),
                Self {
                    left: self.left,
                    right: overlap.left,
                    ..overlap
                }
                .valid(),
                Self {
                    left: overlap.right,
                    right: self.right,
                    ..overlap
                }
                .valid(),
            ];
        } else {
            parts[0] = Some(self);
        }
        parts.into_iter().flatten()
    }
}

impl Layout {
    fn region(self, rect: Bounds<Pixels>, count: usize) -> Option<Cells> {
        let stride = if self.grid {
            self.column_stride
        } else {
            self.width
        };
        let lines = count.div_ceil(self.columns);
        if rect.right() < Pixels::ZERO
            || rect.bottom() < Pixels::ZERO
            || rect.left() > stride * self.columns
            || rect.top() > self.row_height * lines
        {
            return None;
        }
        let first = |edge: Pixels, step: Pixels| ((edge / step).ceil() as usize).saturating_sub(1);
        let after = |edge: Pixels, step: Pixels| ((edge / step).floor() as usize).saturating_add(1);
        Cells {
            top: first(rect.top(), self.row_height),
            bottom: after(rect.bottom(), self.row_height).min(lines),
            left: first(rect.left(), stride),
            right: after(rect.right(), stride).min(self.columns),
        }
        .valid()
    }

    #[cfg(test)]
    fn hits(self, rect: Bounds<Pixels>, count: usize) -> impl Iterator<Item = usize> {
        self.region(rect, count)
            .into_iter()
            .flat_map(move |cells| cells.indices(self.columns, count))
    }
}

pub(crate) struct SelectionRectangle {
    start: Point<Pixels>,
    pointer: Point<Pixels>,
    viewport: Bounds<Pixels>,
    layout: Layout,
    additive: bool,
    rect: Option<Bounds<Pixels>>,
    hits: Option<Cells>,
    base: Option<BTreeSet<PathBuf>>,
    base_preview: Vec<usize>,
}

impl SelectionRectangle {
    fn local(&self, pointer: Point<Pixels>, offset: Pixels) -> Point<Pixels> {
        pointer - self.viewport.origin - point(Pixels::ZERO, offset)
    }

    fn update(&mut self, offset: Pixels) {
        let end = self.local(self.pointer, offset);
        let delta = end - self.start;
        if self.rect.is_none() && delta.x.abs() < tokens::SPACE_4 && delta.y.abs() < tokens::SPACE_4
        {
            return;
        }
        self.rect = Some(Bounds::new(
            point(self.start.x.min(end.x), self.start.y.min(end.y)),
            size(delta.x.abs(), delta.y.abs()),
        ));
    }

    fn scroll_step(&self) -> Pixels {
        let top = self.viewport.top() + tokens::SELECTION_SCROLL_EDGE;
        let bottom = self.viewport.bottom() - tokens::SELECTION_SCROLL_EDGE;
        if top >= bottom {
            Pixels::ZERO
        } else if self.pointer.y < top {
            -((top - self.pointer.y) * 0.5)
                .ceil()
                .min(tokens::SELECTION_SCROLL_MAX)
        } else if self.pointer.y > bottom {
            ((self.pointer.y - bottom) * 0.5)
                .ceil()
                .min(tokens::SELECTION_SCROLL_MAX)
        } else {
            Pixels::ZERO
        }
    }
}

impl FileManager {
    pub(crate) fn dragging_rectangle(&self) -> bool {
        self.browser
            .rectangle
            .as_ref()
            .is_some_and(|band| band.rect.is_some())
    }

    pub(crate) fn rectangle_info_rows(&self) -> Option<Vec<&FileEntry>> {
        let band = self
            .browser
            .rectangle
            .as_ref()
            .filter(|band| band.rect.is_some())?;
        let mut indices = band.base_preview.clone();
        if let Some(hits) = band.hits {
            indices.extend(
                hits.indices(band.layout.columns, self.browser.entries.len())
                    .take(8),
            );
        }
        indices.sort_unstable();
        indices.dedup();
        Some(
            indices
                .into_iter()
                .take(8)
                .filter_map(|i| self.browser.entries.get(i))
                .collect(),
        )
    }

    pub(super) fn start_rectangle(
        &mut self,
        columns: usize,
        event: &MouseDownEvent,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left
            || crate::dialog::active(w, cx)
            || cx.has_active_drag()
            || !self.nav.front_tab
        {
            return;
        }

        let grid = self.browser.mode == ViewMode::Icons;
        let row_height = if grid {
            tokens::FILE_TILE_STRIDE
        } else {
            crate::appearance::ui().metrics.list_row()
        };
        let column_stride = FileTile::stride(self.contents_width(w), columns);
        let scroll = self.browser.scroll.0.borrow();
        let Some(sizes) = scroll.last_item_size else {
            return;
        };
        let viewport = scroll.base_handle.bounds();
        if !viewport.contains(&event.position)
            || sizes.contents.height > sizes.item.height
                && event.position.x
                    >= viewport.right() - (tokens::SCROLLBAR_WIDTH - tokens::SPACE_8)
        {
            return;
        }
        let start =
            event.position - viewport.origin - point(Pixels::ZERO, scroll.base_handle.offset().y);
        if grid
            && start.x < column_stride * columns
            && (start.y / row_height) as usize * columns + ((start.x / column_stride) as usize)
                < self.browser.entries.len()
        {
            return;
        }
        let layout = Layout {
            columns,
            grid,
            width: viewport.size.width,
            row_height,
            column_stride,
        };
        drop(scroll);
        self.finish_rectangle(cx);
        self.browser.rectangle = Some(SelectionRectangle {
            start,
            pointer: event.position,
            viewport,
            layout,
            additive: event.modifiers.shift || event.modifiers.control || event.modifiers.platform,
            rect: None,
            hits: None,
            base: None,
            base_preview: Vec::new(),
        });
        cx.notify();
    }

    fn move_rectangle(&mut self, event: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_rectangle(cx);
            return;
        }
        let Some(band) = self.browser.rectangle.as_mut() else {
            return;
        };
        let starting = band.rect.is_none();
        band.pointer = event.position;
        band.update(self.browser.scroll.0.borrow().base_handle.offset().y);
        if band.rect.is_none() {
            return;
        }
        self.apply_rectangle(starting, cx);
        if starting {
            self.focus.focus(w);
            self.scroll_rectangle(w, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn apply_rectangle(&mut self, starting: bool, cx: &mut Context<Self>) {
        let Some(band) = self.browser.rectangle.as_mut() else {
            return;
        };
        let count = self.browser.entries.len();
        let next = band.rect.and_then(|rect| band.layout.region(rect, count));
        if !starting && next == band.hits {
            return;
        }
        let previous_count = self.browser.selected.len();
        if starting {
            if band.additive {
                band.base_preview = self
                    .browser
                    .entries
                    .selected_rows(&self.browser.selected, 8)
                    .filter_map(|entry| self.browser.entries.index(&entry.path))
                    .collect();
                band.base = Some(self.browser.selected.clone());
            } else {
                self.browser.selected.clear();
            }
        }
        for i in band
            .hits
            .into_iter()
            .flat_map(|hits| hits.outside(next))
            .flat_map(|cells| cells.indices(band.layout.columns, count))
        {
            let path = &self.browser.entries[i].path;
            if band.base.as_ref().is_none_or(|base| !base.contains(path)) {
                self.browser.selected.remove(path);
            }
        }
        for i in next
            .into_iter()
            .flat_map(|hits| hits.outside(band.hits))
            .flat_map(|cells| cells.indices(band.layout.columns, count))
        {
            self.browser
                .selected
                .insert(self.browser.entries[i].path.clone());
        }
        band.hits = next;
        self.browser.cursor = next
            .and_then(|cells| cells.last(band.layout.columns, count))
            .or_else(|| band.base_preview.last().copied());
        if starting || previous_count <= 1 || self.browser.selected.len() <= 1 {
            self.refresh_item_info(cx);
        }
    }

    pub(super) fn rectangle_overlay(&self, cx: &Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let moved = cx.listener(Self::move_rectangle);
        let up = cx.listener(|this, event: &MouseUpEvent, _, cx| {
            if event.button == MouseButton::Left && this.finish_rectangle(cx) {
                cx.stop_propagation();
            }
        });
        canvas(
            |_, _, _| (),
            move |_, (), w, cx| {
                if let Some(view) = weak.upgrade() {
                    let this = view.read(cx);
                    if let Some(band) = &this.browser.rectangle
                        && let Some(rect) = band.rect
                    {
                        let offset = this.browser.scroll.0.borrow().base_handle.offset().y;
                        let screen = Bounds::new(
                            band.viewport.origin + rect.origin + point(Pixels::ZERO, offset),
                            rect.size,
                        );
                        if screen.intersects(&band.viewport) {
                            let clipped = screen.intersect(&band.viewport);
                            let color = gpui::Hsla::from(gpui::rgb(
                                crate::appearance::selection_color(true),
                            ));
                            w.paint_quad(fill(clipped, color.opacity(0.22)));
                            w.paint_quad(gpui::outline(clipped, color, gpui::BorderStyle::Solid));
                        }
                    }
                }
                w.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
                    if phase.capture() {
                        moved(event, w, cx);
                    }
                });
                w.on_mouse_event(move |event: &MouseUpEvent, phase, w, cx| {
                    if phase.capture() {
                        up(event, w, cx);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn scroll_rectangle(&self, w: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(w, async move |view, w| {
            loop {
                gpui::Timer::after(Duration::from_millis(16)).await;
                let next = view.update_in(w, |this, _, cx| {
                    let Some(band) = this.browser.rectangle.as_mut().filter(|b| b.rect.is_some())
                    else {
                        return false;
                    };
                    let scroll = this.browser.scroll.0.borrow();
                    let Some(sizes) = scroll.last_item_size else {
                        return false;
                    };
                    let old = scroll.base_handle.offset();
                    let max = (sizes.contents.height - sizes.item.height).max(Pixels::ZERO);
                    let y = (old.y - band.scroll_step()).clamp(-max, Pixels::ZERO);
                    if y != old.y {
                        scroll.base_handle.set_offset(point(old.x, y));
                        band.update(y);
                        drop(scroll);
                        this.apply_rectangle(false, cx);
                        cx.notify();
                    }
                    true
                });
                if !matches!(next, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn finish_rectangle(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(band) = self.browser.rectangle.take() else {
            return false;
        };
        cx.notify();
        if band.rect.is_none() {
            return false;
        }
        self.browser.anchor = self.browser.cursor;
        self.browser.last_click = None;
        if self.chat.tab == chat::PanelTab::History {
            self.show_history(cx);
        }
        self.refresh_item_info(cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_hits_cover_only_the_crossed_columns_in_each_scrolled_row() {
        let layout = Layout {
            columns: 7,
            grid: true,
            width: Pixels::from(752.),
            row_height: Pixels::from(96.),
            column_stride: Pixels::from(104.),
        };
        let rect = Bounds::new(
            point(Pixels::from(112.), Pixels::from(950_404.)),
            size(Pixels::from(108.), Pixels::from(250.)),
        );
        let hits: Vec<_> = layout.hits(rect, 100_000).collect();
        assert_eq!(hits, [69_301, 69_302, 69_308, 69_309, 69_315, 69_316]);
        let blank = Bounds::new(
            point(Pixels::from(734.), Pixels::ZERO),
            size(Pixels::from(10.), Pixels::from(500.)),
        );
        assert_eq!(layout.hits(blank, 100_000).count(), 0);
        let tail = Bounds::new(
            point(Pixels::ZERO, Pixels::from(96.)),
            size(Pixels::from(780.), Pixels::from(300.)),
        );
        assert_eq!(
            layout.hits(tail, 10).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
        );
    }

    #[test]
    fn a_shrinking_or_moving_rectangle_changes_only_entering_and_leaving_cells() {
        let old = Cells {
            top: 2,
            bottom: 10,
            left: 0,
            right: 4,
        };
        let new = Cells {
            top: 1,
            bottom: 7,
            left: 2,
            right: 6,
        };
        let count = 61;
        let indices = |cells: Cells| cells.indices(6, count).collect::<BTreeSet<_>>();
        let changed = |from: Cells, to: Cells| {
            from.outside(Some(to))
                .flat_map(|part| part.indices(6, count))
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(
            changed(old, new),
            indices(old).difference(&indices(new)).copied().collect()
        );
        assert_eq!(
            changed(new, old),
            indices(new).difference(&indices(old)).copied().collect()
        );
        assert!(changed(new, new).is_empty());
        assert_eq!(old.outside(None).collect::<Vec<_>>(), [old]);
    }

    #[test]
    fn rectangle_keeps_its_content_origin_when_the_pointer_stays_at_the_edge() {
        let mut band = SelectionRectangle {
            start: point(tokens::SPACE_8, Pixels::from(160.)),
            pointer: point(Pixels::from(10.), Pixels::from(389.)),
            viewport: Bounds::new(
                point(Pixels::ZERO, Pixels::from(20.)),
                size(Pixels::from(600.), Pixels::from(380.)),
            ),
            layout: Layout {
                columns: 1,
                grid: false,
                width: Pixels::from(600.),
                row_height: Pixels::from(26.),
                column_stride: Pixels::ZERO,
            },
            additive: true,
            rect: None,
            hits: None,
            base: None,
            base_preview: Vec::new(),
        };
        assert_eq!(band.scroll_step(), Pixels::from(9.));
        band.update(Pixels::from(-100.));
        let rect = band.rect.expect("scrolled rectangle");
        assert_eq!(rect.top(), Pixels::from(160.));
        assert_eq!(
            band.layout.hits(rect, 100_000).collect::<Vec<_>>(),
            (6..=18).collect::<Vec<_>>()
        );
    }
}
