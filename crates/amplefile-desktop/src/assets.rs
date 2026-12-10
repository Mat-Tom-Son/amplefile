use gpui::{AssetSource, RenderImage, SharedString};
use std::{borrow::Cow, cell::OnceCell, sync::Arc};

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if let Some(path) = path.strip_prefix("file-artwork/") {
            return Ok(crate::file_icons::file_artwork(path));
        }
        if path.starts_with("connected-folder-icons/") {
            return Ok(crate::connected_folder_icons::asset(path).map(Cow::Owned));
        }
        if let Some(svg) = amplefile_desktop::ui::icons::asset(path) {
            return Ok(Some(Cow::Borrowed(svg)));
        }
        let bytes: &'static [u8] = match path {
            "tour-dark.png" => include_bytes!("../assets/tour-dark.png"),
            "tour-light.png" => include_bytes!("../assets/tour-light.png"),
            "about-app.png" => include_bytes!(
                "../../../desktop/assets/brand/AmpleFile.iconset/icon_128x128@2x.png"
            ),
            "harness-claude" => include_bytes!("../assets/harness-claude.svg"),
            "harness-codex" => include_bytes!("../assets/harness-codex.svg"),
            "harness-antigravity" => include_bytes!("../assets/harness-antigravity.svg"),
            "harness-copilot" => include_bytes!("../assets/harness-copilot.svg"),
            "harness-pi" => include_bytes!("../assets/harness-pi.svg"),
            path if path.starts_with("icons/") => return gpui_component_assets::Assets.load(path),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(bytes)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        gpui_component_assets::Assets.list(path)
    }
}

pub(super) fn brand_lockup(dark: bool) -> Option<Arc<RenderImage>> {
    thread_local! {
        static IMAGES: [OnceCell<Option<Arc<RenderImage>>>; 2] = const { [const { OnceCell::new() }; 2] };
    }
    IMAGES.with(|images| {
        images[usize::from(dark)]
            .get_or_init(|| {
                let svg = if dark {
                    include_bytes!("../../../desktop/assets/brand/amplefile-lockup-dark.svg")
                        .as_slice()
                } else {
                    include_bytes!("../../../desktop/assets/brand/amplefile-lockup.svg").as_slice()
                };
                let tree = resvg::usvg::Tree::from_data(svg, &Default::default()).ok()?;
                let scale = 260. / tree.size().width();
                let mut pixels = resvg::tiny_skia::Pixmap::new(
                    260,
                    (tree.size().height() * scale).ceil() as u32,
                )?;
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::from_scale(scale, scale),
                    &mut pixels.as_mut(),
                );
                // Supply ready pixels on the first frame so image decoding
                // cannot consume the opacity and translation entrance.
                let bgra = pixels
                    .pixels()
                    .iter()
                    .flat_map(|pixel| {
                        let color = pixel.demultiply();
                        [color.blue(), color.green(), color.red(), color.alpha()]
                    })
                    .collect();
                let buffer = image::RgbaImage::from_raw(pixels.width(), pixels.height(), bgra)?;
                Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
            })
            .clone()
    })
}
