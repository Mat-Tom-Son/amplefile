use super::{Ui, row, tokens::*};
use gpui::{Div, FontWeight, ImageSource, ObjectFit, Resource, Rgba, img, prelude::*};

/// The icon and name in the Linux application title bar.
pub struct WindowBrand;

impl WindowBrand {
    pub fn render(ui: Ui, ink: Rgba) -> Div {
        ui.metrics
            .text(row(), Text::WindowBrand)
            .gap(SPACE_8)
            .pr(SPACE_4)
            .flex_shrink_0()
            .text_color(ink)
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                img(ImageSource::Resource(Resource::Embedded(
                    "window-brand.png".into(),
                )))
                .size(WINDOW_BRAND_ICON)
                .object_fit(ObjectFit::Contain)
                .flex_shrink_0(),
            )
            .child("AmpleFile")
    }
}
