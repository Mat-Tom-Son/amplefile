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
        let bytes: &'static [u8] = match path {
            "icons/window-close.svg" => include_bytes!("../assets/close.svg"),
            "icons/window-minimize.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M3 11h10v1H3z"/></svg>"#,
            "icons/window-maximize.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill-rule="evenodd" d="M3 3h10v10H3zm1 1v8h8V4z"/></svg>"#,
            "icons/window-restore.svg" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill-rule="evenodd" d="M5 2h9v9h-2v3H2V5h3zm1 1v2h6v5h1V3zM3 6v7h8V6z"/></svg>"#,
            "tour-dark.png"=>include_bytes!("../assets/tour-dark.png"),
            "tour-light.png"=>include_bytes!("../assets/tour-light.png"),
            "appearance" => include_bytes!("../assets/appearance.svg"),
            "providers" => include_bytes!("../assets/providers.svg"),
            "models" => include_bytes!("../assets/models.svg"),
            "automations" => include_bytes!("../assets/automations.svg"),
            "terminal" => include_bytes!("../assets/terminal.svg"),
            "folder-open" => include_bytes!("../assets/folder-open.svg"),
            "keyboard" => include_bytes!("../assets/keyboard.svg"),
            "info" => include_bytes!("../assets/info.svg"),
            "notice-info" => include_bytes!("../assets/notice-info.svg"),
            "notice-success" => include_bytes!("../assets/notice-success.svg"),
            "notice-error" => include_bytes!("../assets/notice-error.svg"),
            "model-arrows" => include_bytes!("../assets/model-arrows.svg"),
            "about-app.png" => include_bytes!("../../../desktop/assets/brand/AmpleFile.iconset/icon_128x128@2x.png"),
            "back" => include_bytes!("../assets/back.svg"),
            "chat-archive" => include_bytes!("../assets/chat-archive.svg"),
            "chat" => include_bytes!("../assets/chat.svg"),
            "check" => include_bytes!("../assets/check.svg"),
            "chevron" => include_bytes!("../assets/chevron.svg"),
            "copy" => include_bytes!("../assets/copy.svg"),
            "close" => include_bytes!("../assets/close.svg"),
            "connect" => include_bytes!("../assets/connect.svg"),
            "desktop" => include_bytes!("../assets/desktop.svg"),
            "documents" => include_bytes!("../assets/documents.svg"),
            "downloads" => include_bytes!("../assets/downloads.svg"),
            "drive" => include_bytes!("../assets/drive.svg"),
            "folder" => include_bytes!("../assets/folder.svg"),
            "forward" => include_bytes!("../assets/forward.svg"),
            "grid" => include_bytes!("../assets/grid.svg"),
            "agent-new-chat" => include_bytes!("../assets/agent-new-chat.svg"),
            "harness-claude" => include_bytes!("../assets/harness-claude.svg"),
            "harness-codex" => include_bytes!("../assets/harness-codex.svg"),
            "harness-antigravity" => include_bytes!("../assets/harness-antigravity.svg"),
            "harness-copilot" => include_bytes!("../assets/harness-copilot.svg"),
            "harness-pi" => include_bytes!("../assets/harness-pi.svg"),
            "history" => include_bytes!("../assets/history.svg"),
            "home" => include_bytes!("../assets/home.svg"),
            "list" => include_bytes!("../assets/list.svg"),
            "panel" => include_bytes!("../assets/panel.svg"),
            "pictures" => include_bytes!("../assets/pictures.svg"),
            "plus" => include_bytes!("../assets/plus.svg"),
            "refresh" => include_bytes!("../assets/refresh.svg"),
            "search" => include_bytes!("../assets/search.svg"),
            "sparkle" => include_bytes!("../assets/sparkle.svg"),
            "settings" => include_bytes!("../assets/settings.svg"),
            "trash" => include_bytes!("../assets/trash.svg"),
            "send" => include_bytes!("../assets/send.svg"),
            "stop" => include_bytes!("../assets/stop.svg"),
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
