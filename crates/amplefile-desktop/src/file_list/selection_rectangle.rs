//! Select by geometry while the pointer moves. Only the visible rows consult
//! the rectangle during paint. Resolve its paths once, when the button lifts.
use super::*;
use gpui::{
    Bounds, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, canvas, fill,
    point, size,
};
use std::time::Duration;

pub(super) const GRID_WIDTH: f32 = 104.;
pub(super) const GRID_HEIGHT: f32 = 96.;
const INSET: f32 = 8.;
const EDGE: f32 = 28.;

#[derive(Clone, Copy)]
struct Layout {
    columns: usize,
    grid: bool,
    width: Pixels,
    row_height: Pixels,
}

impl Layout {
    fn cell(self, index: usize) -> Bounds<Pixels> {
        let x = if self.grid {
            px(GRID_WIDTH) * (index % self.columns)
        } else {
            px(0.)
        };
        Bounds::new(
            point(x, self.row_height * (index / self.columns)),
            size(
                if self.grid {
                    px(GRID_WIDTH)
                } else {
                    self.width
                },
                self.row_height,
            ),
        )
    }

    fn touches(self, index: usize, rect: Bounds<Pixels>) -> bool {
        let cell = self.cell(index);
        cell.left() <= rect.right()
            && cell.right() >= rect.left()
            && cell.top() <= rect.bottom()
            && cell.bottom() >= rect.top()
    }

    fn hits(self, rect: Bounds<Pixels>, count: usize) -> impl Iterator<Item = usize> {
        let stride = if self.grid {
            px(GRID_WIDTH)
        } else {
            self.width
        };
        let first = |edge: Pixels, step: Pixels| ((edge / step).ceil() as usize).saturating_sub(1);
        let last = |edge: Pixels, step: Pixels| (edge / step).floor() as usize;
        let first_col = first(rect.left(), stride);
        let last_col = last(rect.right(), stride).min(self.columns - 1);
        let first_row = first(rect.top(), self.row_height);
        let last_row = last(rect.bottom(), self.row_height).min(count.div_ceil(self.columns));
        (first_row..=last_row)
            .flat_map(move |row| (first_col..=last_col).map(move |col| row * self.columns + col))
            .filter(move |&i| i < count && self.touches(i, rect))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SelectionRectangle {
    start: Point<Pixels>,
    pointer: Point<Pixels>,
    viewport: Bounds<Pixels>,
    layout: Layout,
    additive: bool,
    rect: Option<Bounds<Pixels>>,
}

impl SelectionRectangle {
    fn local(self, pointer: Point<Pixels>, offset: Pixels) -> Point<Pixels> {
        pointer - self.viewport.origin - point(px(0.), offset)
    }

    fn update(&mut self, offset: Pixels) {
        let end = self.local(self.pointer, offset);
        let delta = end - self.start;
        if self.rect.is_none() && delta.x.abs() < px(4.) && delta.y.abs() < px(4.) {
            return;
        }
        self.rect = Some(Bounds::new(
            point(self.start.x.min(end.x), self.start.y.min(end.y)),
            size(delta.x.abs(), delta.y.abs()),
        ));
    }

    fn scroll_step(self) -> Pixels {
        let top = self.viewport.top() + px(EDGE);
        let bottom = self.viewport.bottom() - px(EDGE);
        if top >= bottom {
            px(0.)
        } else if self.pointer.y < top {
            -((top - self.pointer.y) * 0.5).ceil().min(px(40.))
        } else if self.pointer.y > bottom {
            ((self.pointer.y - bottom) * 0.5).ceil().min(px(40.))
        } else {
            px(0.)
        }
    }
}

impl FileManager {
    pub(super) fn rectangle_selected(&self, index: usize, selected: bool) -> bool {
        if let Some(band) = self.selection_rectangle
            && let Some(rect) = band.rect
        {
            return (band.additive && selected) || band.layout.touches(index, rect);
        }
        selected
    }

    pub(super) fn selection_rectangle(&self, columns: usize, cx: &Context<Self>) -> Div {
        let grid = self.mode == ViewMode::Icons;
        let row_height = px(if grid {
            GRID_HEIGHT
        } else {
            crate::appearance::row_height()
        });
        let weak = cx.weak_entity();
        let down = cx.listener(
            move |this, &(viewport, ref event): &(Bounds<Pixels>, MouseDownEvent), w, cx| {
                if crate::dialog::active(w, cx) || cx.has_active_drag() || !this.front_tab {
                    return;
                }
                let scroll = this.scroll.0.borrow();
                let Some(sizes) = scroll.last_item_size else {
                    return;
                };
                if sizes.contents.height > sizes.item.height
                    && event.position.x
                        >= viewport.right()
                            - (crate::appearance::theme::SCROLLBAR_WIDTH - px(INSET))
                {
                    return;
                }
                let start =
                    event.position - viewport.origin - point(px(0.), scroll.base_handle.offset().y);
                let layout = Layout {
                    columns,
                    grid,
                    width: viewport.size.width,
                    row_height,
                };
                if grid
                    && start.x < px(GRID_WIDTH) * columns
                    && (start.y / row_height) as usize * columns
                        + ((start.x / px(GRID_WIDTH)) as usize)
                        < this.entries.len()
                {
                    return;
                }
                this.selection_rectangle = Some(SelectionRectangle {
                    start,
                    pointer: event.position,
                    viewport,
                    layout,
                    additive: event.modifiers.shift
                        || event.modifiers.control
                        || event.modifiers.platform,
                    rect: None,
                });
            },
        );
        let moved = cx.listener(|this, event: &MouseMoveEvent, w, cx| {
            if let Some(band) = this.selection_rectangle.as_mut() {
                if event.pressed_button != Some(MouseButton::Left) {
                    this.finish_rectangle(w, cx);
                    return;
                }
                let active = band.rect.is_some();
                band.pointer = event.position;
                band.update(this.scroll.0.borrow().base_handle.offset().y);
                if band.rect.is_some() {
                    if !active {
                        this.focus.focus(w);
                        this.scroll_rectangle(w, cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }
        });
        let up = cx.listener(|this, event: &MouseUpEvent, w, cx| {
            if event.button == MouseButton::Left && this.finish_rectangle(w, cx) {
                cx.stop_propagation();
            }
        });
        div()
            .absolute()
            .inset_0()
            .left(px(INSET))
            .right(px(INSET))
            .child(
                canvas(
                    |_, _, _| (),
                    move |viewport, (), w, cx| {
                        if let Some(view) = weak.upgrade() {
                            let this = view.read(cx);
                            if let Some(band) = this.selection_rectangle
                                && let Some(rect) = band.rect
                            {
                                let offset = this.scroll.0.borrow().base_handle.offset().y;
                                let screen = Bounds::new(
                                    viewport.origin + rect.origin + point(px(0.), offset),
                                    rect.size,
                                );
                                let color = gpui::Hsla::from(gpui::rgb(
                                    crate::appearance::selection_color(true),
                                ));
                                if screen.intersects(&viewport) {
                                    let clipped = screen.intersect(&viewport);
                                    w.paint_quad(fill(clipped, color.opacity(0.22)));
                                    w.paint_quad(gpui::outline(
                                        clipped,
                                        color,
                                        gpui::BorderStyle::Solid,
                                    ));
                                }
                            }
                        }
                        w.on_mouse_event(move |event: &MouseDownEvent, phase, w, cx| {
                            if phase.capture()
                                && event.button == MouseButton::Left
                                && viewport.contains(&event.position)
                            {
                                down(&(viewport, event.clone()), w, cx);
                            }
                        });
                        w.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
                            if phase.capture() {
                                moved(event, w, cx);
                            }
                        });
                        w.on_mouse_event(move |event: &MouseUpEvent, phase, w, cx| {
                            if phase.bubble() {
                                up(event, w, cx);
                            }
                        });
                    },
                )
                .size_full(),
            )
    }

    fn scroll_rectangle(&self, w: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(w, async move |view, w| {
            loop {
                gpui::Timer::after(Duration::from_millis(16)).await;
                let next = view.update_in(w, |this, _, cx| {
                    let Some(band) = this
                        .selection_rectangle
                        .as_mut()
                        .filter(|b| b.rect.is_some())
                    else {
                        return false;
                    };
                    let scroll = this.scroll.0.borrow();
                    let Some(sizes) = scroll.last_item_size else {
                        return false;
                    };
                    let old = scroll.base_handle.offset();
                    let max = (sizes.contents.height - sizes.item.height).max(px(0.));
                    let y = (old.y - band.scroll_step()).clamp(-max, px(0.));
                    if y != old.y {
                        scroll.base_handle.set_offset(point(old.x, y));
                        band.update(y);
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

    fn finish_rectangle(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(band) = self.selection_rectangle.take() else {
            return false;
        };
        let Some(rect) = band.rect else { return false };
        if !band.additive {
            self.selected.clear();
            self.cursor = None;
        }
        for index in band.layout.hits(rect, self.entries.len()) {
            self.selected.insert(self.entries[index].path.clone());
            self.cursor = Some(index);
        }
        self.anchor = self.cursor;
        self.last_entry_click = None;
        if self.chat.tab == chat::PanelTab::History {
            self.show_history(cx);
        }
        self.refresh_item_info(cx);
        cx.notify();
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
            width: px(752.),
            row_height: px(96.),
        };
        let rect = Bounds::new(point(px(112.), px(950_404.)), size(px(108.), px(250.)));
        let hits: Vec<_> = layout.hits(rect, 100_000).collect();
        assert_eq!(hits, [69_301, 69_302, 69_308, 69_309, 69_315, 69_316]);
        let blank = Bounds::new(point(px(734.), px(0.)), size(px(10.), px(500.)));
        assert_eq!(layout.hits(blank, 100_000).count(), 0);
        let tail = Bounds::new(point(px(0.), px(96.)), size(px(780.), px(300.)));
        assert_eq!(
            layout.hits(tail, 10).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
        );
    }

    #[test]
    fn rectangle_keeps_its_content_origin_when_the_pointer_stays_at_the_edge() {
        let mut band = SelectionRectangle {
            start: point(px(8.), px(160.)),
            pointer: point(px(10.), px(389.)),
            viewport: Bounds::new(point(px(0.), px(20.)), size(px(600.), px(380.))),
            layout: Layout {
                columns: 1,
                grid: false,
                width: px(600.),
                row_height: px(26.),
            },
            additive: true,
            rect: None,
        };
        assert_eq!(band.scroll_step(), px(9.));
        band.update(px(-100.));
        let rect = band.rect.expect("scrolled rectangle");
        assert_eq!(rect.top(), px(160.));
        assert_eq!(
            band.layout.hits(rect, 100_000).collect::<Vec<_>>(),
            (6..=18).collect::<Vec<_>>()
        );
    }
}
