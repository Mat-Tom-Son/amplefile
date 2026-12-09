use super::{BASE, appearance, smooth};
use gpui::{Bounds, Pixels, Window};
use std::time::Instant;

#[derive(Default)]
pub(crate) struct TabChrome {
    current: Option<(u64, Bounds<Pixels>)>,
    flight: Option<(Instant, Bounds<Pixels>)>,
}

impl TabChrome {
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

pub(crate) fn tab_entry<T: gpui::Styled + gpui::IntoElement + 'static>(
    tab: T,
    id: u64,
) -> gpui::AnyElement {
    use gpui::{Animation, AnimationExt, IntoElement, px};
    if appearance::reduce_motion() {
        return tab.into_any_element();
    }
    tab.with_animation(
        ("folder-tab-enter", id),
        Animation::new(BASE).with_easing(smooth),
        |tab, t| {
            if t >= 1. {
                tab
            } else {
                tab.min_w(px(85. * t))
                    .max_w(px(205. * t))
                    .overflow_hidden()
                    .opacity(t)
            }
        },
    )
    .into_any_element()
}
