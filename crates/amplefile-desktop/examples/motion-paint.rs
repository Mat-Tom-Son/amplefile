//! A real GPUI window for the motion pixel probe.
use gpui::{
    App, Application, Bounds, Context, Entity, MouseButton, PaintCapture, PaintSnapshot,
    PaintTransform, Render, StyleTransition, Window, WindowBounds, WindowOptions, canvas, div,
    point, prelude::*, px, rgb, size,
};
use std::time::Duration;

fn region(x: f32, y: f32, width: f32, height: f32) -> gpui::Div {
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(width))
        .h(px(height))
}

fn ease_out(fraction: f32) -> f32 {
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..16 {
        let u: f32 = (lo + hi) / 2.;
        let x = 1.74 * (1. - u) * u * u + u.powi(3);
        if x < fraction {
            lo = u;
        } else {
            hi = u;
        }
    }
    let u: f32 = (lo + hi) / 2.;
    u * u * (3. - 2. * u)
}

fn control_effects() -> gpui::Stateful<gpui::Div> {
    let shadow = |color: gpui::Rgba| gpui::BoxShadow {
        color: color.into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(5.),
    };
    let mut control = region(90., 155., 85., 32.)
        .id("control-effects")
        .bg(rgb(0x7090b0))
        .hover(|mut style| {
            style.paint_brightness = Some(0.8);
            style.box_shadow = Some(vec![shadow(rgb(0x0040ff))]);
            style
        })
        .child(region(10., 10., 12., 12.).bg(rgb(0xe0a050)));
    control.style().box_shadow = Some(vec![shadow(gpui::transparent_black().into())]);
    control
        .interactivity()
        .set_style_transition(StyleTransition {
            duration: Duration::from_millis(110),
            easing: ease_out,
            press: None,
            reduced: std::env::var_os("AMPLEFILE_PROBE_REDUCED").is_some(),
        });
    control
}

struct Swatch(PaintCapture);

impl Render for Swatch {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x00ff00))
            .capture_paint(self.0.clone())
    }
}

struct Probe {
    phase: u8,
    swatch: Entity<Swatch>,
    capture: PaintCapture,
    replay: Option<PaintSnapshot>,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = region(20., 95., 100., 30.)
            .id("transition-row")
            .bg(rgb([0xff0000, 0x0000ff, 0x00ff00][self.phase as usize]));
        if self.phase != 1 {
            row.interactivity().set_style_transition(StyleTransition {
                duration: Duration::from_secs(2),
                easing: |t| t,
                press: None,
                reduced: false,
            });
        }
        let clipped_transform = region(20., 20., 80., 50.)
            .overflow_hidden()
            .child(region(40., 0., 76., 22.).bg(rgb(0xff0000)).paint_transform(
                PaintTransform::new(1., point(px(25.), px(0.)), point(0., 0.)),
            ))
            .child(
                region(40., 25., 76., 25.)
                    .overflow_hidden()
                    .paint_transform(PaintTransform::new(
                        1.,
                        point(px(-25.), px(0.)),
                        point(0., 0.),
                    ))
                    .child(div().size_full().bg(rgb(0x0000ff))),
            );
        div()
            .size_full()
            .bg(rgb(0x000000))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    match this.phase {
                        0 => this.phase = 1,
                        1 => {
                            this.replay = this.capture.snapshot(window);
                            this.phase = 2;
                        }
                        _ => return,
                    }
                    cx.notify();
                }),
            )
            .child(clipped_transform)
            .child(row)
            .child(control_effects())
            .when(self.phase == 1, |root| {
                // Shift cached paint indices and leave an unmistakable phase marker.
                root.child(region(140., 95., 20., 20.).bg(rgb(0x0000ff)))
            })
            .when(self.phase < 2, |root| {
                root.child(
                    region(180., 20., 100., 40.).child(
                        gpui::AnyView::from(self.swatch.clone())
                            .cached(div().size_full().style().clone()),
                    ),
                )
            })
            .when_some(self.replay.clone(), |root, paint| {
                root.child(
                    region(300., 20., 50., 40.).overflow_hidden().child(
                        canvas(
                            move |_, _, _| (),
                            move |_, (), window, _| {
                                paint.replay(
                                    window,
                                    PaintTransform::new(1., point(px(125.), px(0.)), point(0., 0.)),
                                    0.5,
                                );
                            },
                        )
                        .size_full(),
                    ),
                )
            })
            .child(region(245., 150., 50., 80.).bg(rgb(0xffffff)))
            .child(region(345., 150., 50., 80.).bg(rgb(0xffffff)))
            .when(self.phase < 2, |root| {
                root.child(blur(230., 1.)).child(blur(330., 0.5))
            })
    }
}

fn blur(x: f32, opacity: f32) -> gpui::Div {
    region(x, 170., 40., 30.).opacity(opacity).child(
        canvas(
            |_, _, _| (),
            |bounds, (), window, _| {
                window.paint_backdrop_blur(bounds, px(4.));
            },
        )
        .size_full(),
    )
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let capture = PaintCapture::default();
        let swatch = cx.new(|_| Swatch(capture.clone()));
        let bounds = Bounds::centered(None, size(px(480.), px(260.)), cx);
        let window = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                window.set_window_title("Motion Paint Probe");
                cx.new(|_| Probe {
                    phase: 0,
                    swatch,
                    capture,
                    replay: None,
                })
            },
        );
        if let Err(error) = window {
            eprintln!("{error:#}");
            cx.quit();
        } else {
            cx.activate(true);
        }
    });
}
