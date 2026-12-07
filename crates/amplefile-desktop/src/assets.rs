use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let bytes: &'static [u8] = match path {
            "back" => include_bytes!("../assets/back.svg"),
            "chat" => include_bytes!("../assets/chat.svg"),
            "check" => include_bytes!("../assets/check.svg"),
            "chevron" => include_bytes!("../assets/chevron.svg"),
            "close" => include_bytes!("../assets/close.svg"),
            "connect" => include_bytes!("../assets/connect.svg"),
            "desktop" => include_bytes!("../assets/desktop.svg"),
            "documents" => include_bytes!("../assets/documents.svg"),
            "downloads" => include_bytes!("../assets/downloads.svg"),
            "drive" => include_bytes!("../assets/drive.svg"),
            "folder" => include_bytes!("../assets/folder.svg"),
            "forward" => include_bytes!("../assets/forward.svg"),
            "grid" => include_bytes!("../assets/grid.svg"),
            "history" => include_bytes!("../assets/history.svg"),
            "home" => include_bytes!("../assets/home.svg"),
            "list" => include_bytes!("../assets/list.svg"),
            "panel" => include_bytes!("../assets/panel.svg"),
            "pictures" => include_bytes!("../assets/pictures.svg"),
            "plus" => include_bytes!("../assets/plus.svg"),
            "refresh" => include_bytes!("../assets/refresh.svg"),
            "search" => include_bytes!("../assets/search.svg"),
            "settings" => include_bytes!("../assets/settings.svg"),
            "trash" => include_bytes!("../assets/trash.svg"),
            "stop" => include_bytes!("../assets/stop.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(bytes)))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}
