use crate::appearance;
use crate::motion::{FrameStart, OutgoingOverlay, OverlayExit, ease_out, smooth};
use amplefile_desktop::ui::tokens::SPACE_3;
use gpui::{AnyElement, PaintCapture, Pixels, Window, point, prelude::*};
use std::time::Duration;

#[derive(Default)]
pub(super) struct TourMotion {
    pub body: PaintCapture,
    outgoing: Option<OutgoingOverlay>,
    outline: Option<FrameStart>,
}

impl TourMotion {
    pub fn change_step(&mut self, window: &Window) {
        let body = std::mem::take(&mut self.body);
        self.outgoing = (!appearance::reduce_motion())
            .then(|| body.snapshot(window))
            .flatten()
            .map(|paint| OutgoingOverlay::new(paint, OverlayExit::TourStep));
        self.outline = (!appearance::reduce_motion()).then(FrameStart::default);
    }

    pub fn outgoing(&mut self, window: &Window) -> Option<AnyElement> {
        let paint = self.outgoing.as_mut()?.paint_in_place(window);
        if paint.is_none() {
            self.outgoing = None;
        }
        paint
    }

    pub fn outline(&mut self, window: &Window, visible: bool) -> f32 {
        const DURATION: Duration = Duration::from_millis(180);
        if appearance::reduce_motion() {
            self.outline = None;
        }
        if visible && let Some(start) = &mut self.outline {
            let elapsed = start.elapsed(window);
            if elapsed < DURATION {
                window.request_animation_frame();
                return ease_out(elapsed.as_secs_f32() / DURATION.as_secs_f32());
            }
            self.outline = None;
        }
        1.
    }
}

#[derive(IntoElement)]
pub(super) struct OpeningFolder {
    step: u64,
    row: gpui::Stateful<gpui::Div>,
}

impl OpeningFolder {
    pub fn new(step: u64, row: gpui::Stateful<gpui::Div>) -> Self {
        Self { step, row }
    }
}

impl RenderOnce for OpeningFolder {
    fn render(self, w: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        const DURATION: Duration = Duration::from_millis(220);
        let clock = w.use_keyed_state(("tour-open-folder", self.step), cx, |_, _| {
            (!appearance::reduce_motion()).then(FrameStart::default)
        });
        let progress = clock.update(cx, |clock, _| {
            if !appearance::reduce_motion()
                && let Some(start) = clock.as_mut()
            {
                let elapsed = start.elapsed(w);
                if elapsed < DURATION {
                    w.request_animation_frame();
                    return smooth(elapsed.as_secs_f32() / DURATION.as_secs_f32());
                }
            }
            *clock = None;
            1.
        });
        self.row.when(progress < 1., |row| {
            row.opacity(0.25 + 0.75 * progress)
                .paint_transform(gpui::PaintTransform::new(
                    1.,
                    point(Pixels::ZERO, SPACE_3 * (1. - progress)),
                    point(0., 0.),
                ))
        })
    }
}
