//! The running step's light or dark text gradient.
use crate::appearance;
use gpui::{ElementId, Window, canvas, point, prelude::*, px};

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
        let start = *window
            .use_keyed_state(self.id, cx, |_, _| std::time::Instant::now())
            .read(cx);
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
                        window.request_animation_frame();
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
                        let phase = (start.elapsed().as_secs_f32() % 1.7) / 1.7;
                        let width = f32::from(line.width);
                        let center = width * (-0.78 + 4.16 * phase);
                        let radius = 0.312 * width;
                        let scale = window.scale_factor();
                        let left = ((center - radius).max(0.) * scale).floor() / scale;
                        let right = ((center + radius).min(width) * scale).ceil() / scale;
                        let height = bounds.size.height;
                        if right <= left || radius <= 0. {
                            let _ = line.paint(bounds.origin, height, window, cx);
                            return;
                        }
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
