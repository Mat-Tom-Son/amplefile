use super::{BASE, appearance, ease_out, replay_in_slot, smooth};
use gpui::{AnyElement, Bounds, PaintSnapshot, Pixels, Window, div, prelude::*, px};
use std::time::{Duration, Instant};

pub(crate) const TAB_WIDTH: f32 = 200.;
pub(crate) const TAB_HEIGHT: f32 = 28.;
pub(crate) const TAB_GAP: f32 = 2.;

const CLOSE_DURATION: Duration = Duration::from_millis(170);

pub(crate) struct ClosingTab {
    pub before: Option<u64>,
    started: Instant,
    paint: PaintSnapshot,
}

impl ClosingTab {
    pub fn new(before: Option<u64>, paint: PaintSnapshot) -> Self {
        Self {
            before,
            started: Instant::now(),
            paint,
        }
    }

    pub fn active(&self, now: Instant) -> bool {
        now.duration_since(self.started) < CLOSE_DURATION
    }

    fn time(&self, now: Instant) -> f32 {
        now.duration_since(self.started).as_secs_f32() / CLOSE_DURATION.as_secs_f32()
    }

    pub fn width_with_gap(&self, now: Instant) -> f32 {
        (f32::from(self.paint.bounds().size.width) + TAB_GAP) * (1. - smooth(self.time(now)))
    }

    pub fn element(&self, now: Instant, has_next: bool) -> AnyElement {
        let time = self.time(now);
        let width = self.paint.bounds().size.width * (1. - smooth(time));
        let margin = px(-TAB_GAP * smooth(time));
        let opacity = (1. - ease_out(time) / 0.6).max(0.);
        div()
            .flex_none()
            .w(width)
            .h(px(TAB_HEIGHT))
            .overflow_hidden()
            .map(|slot| {
                if has_next {
                    slot.mr(margin)
                } else {
                    slot.ml(margin)
                }
            })
            .child(replay_in_slot(self.paint.clone(), opacity))
            .into_any_element()
    }
}

#[derive(Default)]
pub(crate) struct TabChrome {
    current: Option<(u64, Bounds<Pixels>)>,
    flight: Option<(Instant, Bounds<Pixels>)>,
    compact_tabs: Vec<u64>,
}

impl TabChrome {
    pub fn compact(&self, id: u64) -> bool {
        self.compact_tabs.contains(&id)
    }

    pub fn sync_compact(&mut self, compact: impl Iterator<Item = u64> + Clone) -> bool {
        if self.compact_tabs.iter().copied().eq(compact.clone()) {
            return false;
        }
        self.compact_tabs.clear();
        self.compact_tabs.extend(compact);
        true
    }

    pub fn sample(&mut self, id: u64, bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
        let now = Instant::now();
        let visible = self.current.map(|(_, target)| self.visible(now, target));
        if appearance::reduce_motion() {
            self.flight = None;
        } else if let Some((previous, target)) = self.current {
            if previous != id {
                self.flight = visible.map(|from| (now, from));
            } else if target != bounds {
                // Resizing/reordering the strip moves the frame with the
                // selected tab. Only a different selection starts travel.
                self.flight = None;
            }
        }
        self.current = Some((id, bounds));
        if self
            .flight
            .is_some_and(|(started, _)| now.duration_since(started) >= BASE)
        {
            self.flight = None;
        }
        if self.flight.is_some() {
            window.request_animation_frame();
        }
        self.visible(now, bounds)
    }

    fn visible(&self, now: Instant, target: Bounds<Pixels>) -> Bounds<Pixels> {
        let Some((started, from)) = self.flight else {
            return target;
        };
        let progress = smooth(now.duration_since(started).as_secs_f32() / BASE.as_secs_f32());
        let mut paint = target;
        paint.origin.x = from.origin.x + (target.origin.x - from.origin.x) * progress;
        paint.size.width = from.size.width + (target.size.width - from.size.width) * progress;
        paint
    }
}

#[derive(Default)]
pub(crate) struct TabEntry {
    started: Option<Instant>,
    settled: bool,
}

impl TabEntry {
    pub fn apply<T: Styled>(&mut self, tab: T, minimum: f32, window: &Window) -> (T, f32) {
        if self.settled {
            return (tab, TAB_WIDTH);
        }
        let started = *self.started.get_or_insert_with(Instant::now);
        if appearance::reduce_motion() || started.elapsed() >= BASE {
            self.settled = true;
            (tab, TAB_WIDTH)
        } else {
            window.request_animation_frame();
            let t = smooth(started.elapsed().as_secs_f32() / BASE.as_secs_f32());
            let width = TAB_WIDTH * t;
            (
                tab.flex_basis(px(width))
                    .w(px(width))
                    .min_w(px(minimum * t))
                    .max_w(px(width))
                    .overflow_hidden()
                    .opacity(t),
                width,
            )
        }
    }
}
