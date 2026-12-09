//! The running step's light or dark text gradient.
use crate::appearance;
use gpui::{ElementId, Task, Window, canvas, point, prelude::*, px};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const CYCLE: f32 = 1.7;
const TRAVEL: f32 = 4.16;
const OFFSET: f32 = 0.78;
const RADIUS: f32 = 0.312;
const ENTER: f32 = (OFFSET - RADIUS) / TRAVEL;
const LEAVE: f32 = (1. + OFFSET + RADIUS) / TRAVEL;

struct Clock {
    start: Instant,
    wake: RefCell<Option<(Instant, Task<()>)>>,
}

#[derive(IntoElement)]
pub struct Shimmer {
    pub id: ElementId,
    pub label: gpui::SharedString,
}

impl RenderOnce for Shimmer {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        use crate::appearance::theme::Color;

        let light = appearance::is_light();
        let base = appearance::rgb(if light {
            Color::TextMuted
        } else {
            Color::TextSubtle
        });
        let caption = crate::views::caption(self.label.clone()).text_color(base);
        if appearance::reduce_motion() {
            return caption;
        }
        let clock = window
            .use_keyed_state(self.id, cx, |_, _| {
                Rc::new(Clock {
                    start: Instant::now(),
                    wake: RefCell::new(None),
                })
            })
            .read(cx)
            .clone();
        let label = self.label;
        caption
            .relative()
            .truncate()
            .text_color(gpui::transparent_black())
            .child(
                canvas(
                    move |bounds, window, _| {
                        if !bounds.intersects(&window.content_mask().bounds) {
                            return None;
                        }
                        let style = window.text_style();
                        Some((
                            style.font_size.to_pixels(window.rem_size()),
                            style.to_run(label.len()),
                            label.clone(),
                        ))
                    },
                    move |bounds, shaped, window, cx| {
                        let Some((font_size, mut run, text)) = shaped else {
                            return;
                        };
                        let glint = if light {
                            gpui::Rgba { a: 0.3, ..base }
                        } else {
                            appearance::rgb(Color::Text)
                        };
                        run.color = base.into();
                        let line = window.text_system().shape_line(
                            text.clone(),
                            font_size,
                            std::slice::from_ref(&run),
                            None,
                        );
                        let now = Instant::now();
                        let phase = (now.duration_since(clock.start).as_secs_f32() % CYCLE) / CYCLE;
                        let width = f32::from(line.width);
                        let center = width * (TRAVEL * phase - OFFSET);
                        let radius = RADIUS * width;
                        let scale = window.scale_factor();
                        let left = ((center - radius).max(0.) * scale).floor() / scale;
                        let right = ((center + radius).min(width) * scale).ceil() / scale;
                        let height = bounds.size.height;
                        if phase < ENTER || phase >= LEAVE || radius <= 0. {
                            // The CSS gradient spends part of each cycle outside the text.
                            // Wake on its next entry instead of redrawing identical paint.
                            let mut wake = clock.wake.borrow_mut();
                            if radius > 0. && wake.as_ref().is_none_or(|(at, _)| now >= *at) {
                                let wait = if phase < ENTER {
                                    ENTER - phase
                                } else {
                                    1. + ENTER - phase
                                };
                                let wait = Duration::from_secs_f32(wait * CYCLE);
                                let timer = cx.background_executor().timer(wait);
                                let task = window.spawn(cx, async move |cx| {
                                    timer.await;
                                    let _ = cx.update(|window, _| window.refresh());
                                });
                                *wake = Some((now + wait, task));
                            }
                            let _ = line.paint(bounds.origin, height, window, cx);
                            return;
                        }
                        clock.wake.borrow_mut().take();
                        window.request_animation_frame();
                        // Text uses the glyph atlas as its mask. Paint the constant
                        // color in two spans and sample the moving glint once per
                        // device pixel. The spans never composite over each other.
                        let mut span = |from: f32, to: f32, color: gpui::Rgba| {
                            if from >= to {
                                return;
                            }
                            let clip = gpui::ContentMask {
                                bounds: gpui::Bounds::new(
                                    bounds.origin + point(px(from), px(0.)),
                                    gpui::size(px(to - from), height),
                                ),
                            };
                            run.color = color.into();
                            let line = window.text_system().shape_line(
                                text.clone(),
                                font_size,
                                std::slice::from_ref(&run),
                                None,
                            );
                            window.with_content_mask(Some(clip), |window| {
                                let _ = line.paint(bounds.origin, height, window, cx);
                            });
                        };
                        span(0., left, base);
                        let mut x = left;
                        let pixel = 1. / scale;
                        while x < right {
                            let amount = (1. - ((x + 0.5 * pixel - center) / radius).abs()).max(0.);
                            let color = gpui::Rgba {
                                r: base.r + (glint.r - base.r) * amount,
                                g: base.g + (glint.g - base.g) * amount,
                                b: base.b + (glint.b - base.b) * amount,
                                a: base.a + (glint.a - base.a) * amount,
                            };
                            span(x, (x + pixel).min(right), color);
                            x += pixel;
                        }
                        span(right, width, base);
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
