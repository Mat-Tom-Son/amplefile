use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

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
