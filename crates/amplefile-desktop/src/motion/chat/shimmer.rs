//! Paint the release's moving highlight on a retained glyph run.

use crate::appearance;
use gpui::{Bounds, ElementId, GlyphRamp, Window, canvas, prelude::*};
use std::time::{Duration, Instant};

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
            .use_keyed_state(self.id, cx, |_, _| Instant::now())
            .read(cx);
        let peak = if light {
            gpui::Rgba { a: 0.3, ..base }
        } else {
            appearance::rgb(Color::Text)
        };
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
                        let font_size = style.font_size.to_pixels(window.rem_size());
                        let mut run = style.to_run(label.len());
                        run.color = base.into();
                        Some(
                            window
                                .text_system()
                                .shape_line(label, font_size, &[run], None),
                        )
                    },
                    move |bounds, line, window, cx| {
                        let Some(line) = line else { return };
                        let run =
                            Bounds::new(bounds.origin, gpui::size(line.width, bounds.size.height));
                        window.with_glyph_ramp(
                            GlyphRamp {
                                bounds: run,
                                peak,
                                centers: [-0.78, 3.38],
                                radius: 0.312,
                                period: Duration::from_millis(1700),
                                start,
                            },
                            |window| {
                                let _ = line.paint(bounds.origin, bounds.size.height, window, cx);
                            },
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
