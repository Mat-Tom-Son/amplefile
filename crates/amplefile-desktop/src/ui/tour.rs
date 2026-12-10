use super::{Ui, column, row, tokens::*};
use gpui::{
    Bounds, BoxShadow, Div, FontWeight, IntoElement, PathBuilder, Pixels, Point, Rgba, Size,
    Styled, canvas, div, point, prelude::*, px,
};

const MARGIN: Pixels = SPACE_12;
const GAP: Pixels = SPACE_16;
const ARROW_INSET: Pixels = SPACE_16;
const ARROW_HALF: Pixels = SPACE_6;
const SPOT_RADIUS: Pixels = SPACE_8;

#[derive(Clone, Copy)]
pub enum TourCardKind {
    Intro,
    Callout,
    Model,
}

/// .fm-tour-card, .fm-tour-content, and the spotlight and its arrow.
pub struct TourCard;

impl TourCard {
    pub const RADIUS: Pixels = px(13.);
    pub const ESTIMATED_HEIGHT: Pixels = px(180.);
    pub const SPOT_INSET: Pixels = SPACE_3;

    pub fn width(kind: TourCardKind, available: Pixels) -> Pixels {
        let width = match kind {
            TourCardKind::Intro => px(356.),
            TourCardKind::Callout => px(312.),
            TourCardKind::Model => px(430.),
        };
        width.min((available - MARGIN * 2.).max(Pixels::ZERO))
    }

    pub fn frame<S: Styled>(frame: S, ui: Ui, width: Pixels, max_height: Pixels) -> S {
        frame
            .w(width)
            .max_h(max_height)
            .rounded(Self::RADIUS)
            .bg(ui.palette.card)
            .text_color(ui.palette.text)
            .shadow(vec![
                BoxShadow {
                    color: ui.palette.menu_shadow.into(),
                    offset: point(Pixels::ZERO, SPACE_8),
                    blur_radius: px(32.),
                    spread_radius: Pixels::ZERO,
                },
                BoxShadow {
                    color: ui.palette.card_border.into(),
                    offset: Point::default(),
                    blur_radius: Pixels::ZERO,
                    spread_radius: BORDER,
                },
            ])
    }

    pub fn content(ui: Ui) -> Div {
        column()
            .p(SPACE_20)
            .rounded(Self::RADIUS)
            .bg(ui.palette.card)
    }

    pub fn scrolling_content(content: impl IntoElement, max_height: Pixels) -> impl IntoElement {
        div()
            .id("tour-scroll")
            .max_h(max_height)
            .overflow_y_scroll()
            .rounded(Self::RADIUS)
            .child(content)
    }

    pub fn outgoing_content(content: impl IntoElement) -> Div {
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .rounded(Self::RADIUS)
            .child(content)
    }

    pub fn title(ui: Ui, title: impl Into<gpui::SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::TourTitle)
            .font_weight(FontWeight(650.))
            .child(title.into())
    }

    pub fn lockup(source: gpui::ImageSource) -> Div {
        div()
            .mt(SPACE_2)
            .mb(SPACE_12)
            .child(gpui::img(source).w(px(148.)).h(px(28.)))
    }

    pub fn paragraph(ui: Ui, body: impl Into<gpui::SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::TourBody)
            .mt(SPACE_6)
            .text_color(ui.palette.muted)
            .child(body.into())
    }

    pub fn options() -> Div {
        row().flex_wrap().gap(SPACE_8).mt(px(13.))
    }

    /// .fm-tour-app-list around the provider setup controls.
    pub fn providers(ui: Ui) -> Div {
        column()
            .mt(SPACE_2)
            .border(BORDER)
            .border_color(ui.palette.line)
            .rounded(RADIUS_CARD)
            .overflow_hidden()
    }

    pub fn footer() -> Div {
        row().gap(SPACE_8).mt(SPACE_18)
    }

    pub fn progress(ui: Ui, count: usize, current: usize) -> Div {
        row().gap(SPACE_4).children((0..count).map(|index| {
            div().size(SPACE_5).rounded_full().bg(if index == current {
                ui.palette.accent
            } else {
                ui.palette.selected
            })
        }))
    }

    pub fn focus_outline(color: Rgba) -> impl IntoElement {
        canvas(
            |bounds, _, _| bounds,
            move |_, bounds, window, _| {
                window.paint_quad(
                    gpui::outline(bounds.dilate(SPACE_4), color, gpui::BorderStyle::Solid)
                        .corner_radii(Self::RADIUS + SPACE_4)
                        .border_widths(SPACE_2),
                );
            },
        )
        .absolute()
        .inset_0()
    }

    pub fn spotlight(
        top: Pixels,
        target: Option<Bounds<Pixels>>,
        dim: Rgba,
        highlight: Rgba,
        halo: Rgba,
        live: bool,
    ) -> Div {
        let layer = || div().absolute().inset_0().top(top).overflow_hidden();
        let shade = || div().absolute().occlude().bg(dim);
        let Some(spot) = target.map(|target| target.dilate(Self::SPOT_INSET)) else {
            return layer().child(shade().inset_0());
        };
        let spot = Bounds::new(spot.origin - gpui::point(Pixels::ZERO, top), spot.size);
        let outline = canvas(
            |bounds, _, _| bounds,
            move |_, bounds, window, _| {
                for (spread, color) in [(SPACE_5, halo), (SPACE_2, highlight)] {
                    window.paint_quad(
                        gpui::outline(bounds.dilate(spread), color, gpui::BorderStyle::Solid)
                            .corner_radii(SPOT_RADIUS + spread)
                            .border_widths(spread),
                    );
                }
            },
        )
        .absolute()
        .inset_0();
        layer()
            .child(
                shade()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(spot.top().max(Pixels::ZERO)),
            )
            .child(shade().top(spot.bottom()).bottom_0().left_0().right_0())
            .child(
                shade()
                    .left_0()
                    .top(spot.top())
                    .w(spot.left().max(Pixels::ZERO))
                    .h(spot.size.height),
            )
            .child(
                shade()
                    .left(spot.right())
                    .right_0()
                    .top(spot.top())
                    .h(spot.size.height),
            )
            .child(
                div()
                    .absolute()
                    .left(spot.left())
                    .top(spot.top())
                    .w(spot.size.width)
                    .h(spot.size.height)
                    .rounded(SPOT_RADIUS)
                    .when(!live, |spot| spot.occlude())
                    .child(outline),
            )
    }
}

#[derive(Clone, Copy)]
enum Side {
    Right,
    Left,
    Bottom,
    Top,
}

impl Side {
    fn horizontal(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }
}

pub struct TourPlacement {
    pub max_height: Pixels,
    origin: Point<Pixels>,
    arrow: Option<(Side, Point<Pixels>)>,
}

impl TourPlacement {
    pub fn new(
        window: Size<Pixels>,
        width: Pixels,
        natural_height: Pixels,
        target: Option<Bounds<Pixels>>,
    ) -> Self {
        let mut max_height = (window.height - MARGIN * 2.).max(Pixels::ZERO);
        let mut height = natural_height.min(max_height);
        let Some(target) = target else {
            return Self {
                max_height,
                origin: Point::default(),
                arrow: None,
            };
        };
        let center = target.center();
        let room = [
            (Side::Right, window.width - target.right() - width),
            (Side::Left, target.left() - width),
            (Side::Bottom, window.height - target.bottom() - height),
            (Side::Top, target.top() - height),
        ];
        let fits = || room.into_iter().filter(|(_, space)| *space >= GAP + MARGIN);
        let fit = fits()
            .find(|(side, _)| {
                let (center, extent) = if side.horizontal() {
                    (center.y, window.height)
                } else {
                    (center.x, window.width)
                };
                center >= MARGIN + ARROW_INSET && center <= extent - MARGIN - ARROW_INSET
            })
            .or_else(|| fits().next());
        let side = fit.map(|(side, _)| side).unwrap_or_else(|| {
            let below = window.height - target.bottom();
            let (side, available) = if target.top() > below {
                (Side::Top, target.top())
            } else {
                (Side::Bottom, below)
            };
            let available = available - GAP - MARGIN;
            if available > px(72.) {
                max_height = available;
                height = height.min(max_height);
                side
            } else {
                room.into_iter()
                    .reduce(|best, next| if best.1 >= next.1 { best } else { next })
                    .map_or(side, |(side, _)| side)
            }
        });
        let x = match side {
            Side::Right => target.right() + GAP,
            Side::Left => target.left() - GAP - width,
            _ => center.x - width / 2.,
        };
        let y = match side {
            Side::Bottom => target.bottom() + GAP,
            Side::Top => target.top() - GAP - height,
            _ => center.y - height / 2.,
        };
        let origin = point(
            x.clamp(MARGIN, (window.width - width - MARGIN).max(MARGIN)),
            y.clamp(MARGIN, (window.height - height - MARGIN).max(MARGIN)),
        );
        let inset = |axis: Pixels, edge: Pixels, span: Pixels| {
            axis.clamp(
                edge + ARROW_INSET,
                (edge + span - ARROW_INSET).max(edge + ARROW_INSET),
            )
        };
        let arrow = match side {
            Side::Right => point(origin.x, inset(center.y, origin.y, height)),
            Side::Left => point(origin.x + width, inset(center.y, origin.y, height)),
            Side::Bottom => point(inset(center.x, origin.x, width), origin.y),
            Side::Top => point(inset(center.x, origin.x, width), origin.y + height),
        };
        Self {
            max_height,
            origin,
            arrow: Some((side, arrow)),
        }
    }

    pub fn place(&self, card: impl IntoElement) -> Div {
        let frame = div().absolute();
        if self.arrow.is_some() {
            frame.left(self.origin.x).top(self.origin.y).child(card)
        } else {
            frame
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(card)
        }
    }

    pub fn arrow(&self, ui: Ui) -> Option<impl IntoElement + use<>> {
        let (side, tip) = self.arrow?;
        let zero = Pixels::ZERO;
        let offsets = match side {
            Side::Right => [
                point(BORDER, -ARROW_HALF),
                point(-ARROW_HALF, zero),
                point(BORDER, ARROW_HALF),
            ],
            Side::Left => [
                point(-BORDER, -ARROW_HALF),
                point(ARROW_HALF, zero),
                point(-BORDER, ARROW_HALF),
            ],
            Side::Bottom => [
                point(-ARROW_HALF, BORDER),
                point(zero, -ARROW_HALF),
                point(ARROW_HALF, BORDER),
            ],
            Side::Top => [
                point(-ARROW_HALF, -BORDER),
                point(zero, ARROW_HALF),
                point(ARROW_HALF, -BORDER),
            ],
        };
        Some(
            canvas(
                |bounds, _, _| bounds.origin,
                move |_, origin, window, _| {
                    let mut path = PathBuilder::fill();
                    path.add_polygon(&offsets.map(|offset| origin + tip + offset), true);
                    if let Ok(path) = path.build() {
                        window.paint_path(path, ui.palette.card);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn a_callout_uses_the_side_that_keeps_its_arrow_clear_of_the_corner() {
        let window = size(px(800.), px(600.));
        let width = TourCard::width(TourCardKind::Callout, window.width);
        let target = Bounds {
            origin: point(px(20.), px(16.)),
            size: size(px(200.), px(20.)),
        };
        let placement = TourPlacement::new(window, width, px(160.), Some(target));
        assert_eq!(placement.origin, point(px(12.), px(52.)));
        assert!(matches!(
            placement.arrow,
            Some((Side::Bottom, anchor)) if anchor == point(px(120.), px(52.))
        ));
    }

    #[test]
    fn a_tall_model_card_scrolls_above_the_trigger_in_a_narrow_window() {
        let window = size(px(440.), px(480.));
        let width = TourCard::width(TourCardKind::Model, window.width);
        let target = Bounds {
            origin: point(px(298.), px(414.)),
            size: size(px(117.), px(20.)),
        };
        let placement = TourPlacement::new(window, width, px(460.), Some(target));
        assert_eq!(width, px(416.));
        assert_eq!(placement.origin, point(px(12.), px(12.)));
        assert_eq!(placement.max_height, px(386.));
        assert!(matches!(
            placement.arrow,
            Some((Side::Top, anchor)) if anchor == point(px(356.5), px(398.))
        ));
    }
}
