//! Fluent and hand-drawn interface artwork from the Linux 0.4.1 renderer.
//! See scripts/generate-desktop-ui-icons.py and the third-party notices.

use gpui::{
    App, AssetSource, IntoElement, Pixels, RenderOnce, SharedString, StyleRefinement, Styled, Svg,
    Window, svg,
};
use std::borrow::Cow;

/// Renders a monochrome glyph in the color inherited from its control.
pub fn glyph(name: impl Into<SharedString>, size: Pixels) -> Glyph {
    Glyph(svg().path(name).size(size).flex_shrink_0())
}

#[derive(IntoElement)]
pub struct Glyph(Svg);

impl Styled for Glyph {
    fn style(&mut self) -> &mut StyleRefinement {
        self.0.style()
    }
}

impl RenderOnce for Glyph {
    fn render(mut self, window: &mut Window, _: &mut App) -> impl IntoElement {
        if self
            .0
            .style()
            .text
            .as_ref()
            .and_then(|style| style.color)
            .is_none()
        {
            self.0.text_color(window.text_style().color)
        } else {
            self.0
        }
    }
}

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(asset(path).map(Cow::Borrowed))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

pub fn asset(path: &str) -> Option<&'static [u8]> {
    // The toolkit still names its icons by path. Use the same artwork when
    // it renders one of the commands the file window draws itself.
    let path = match path {
        "icons/arrow-down.svg" => "arrow-down",
        "icons/arrow-up.svg" => "arrow-up",
        "icons/check.svg" => "check",
        "icons/chevron-down.svg" => "chevron-down",
        "icons/chevron-left.svg" => "back",
        "icons/chevron-right.svg" => "chevron",
        "icons/chevron-up.svg" => "chevron-up",
        "icons/chevrons-up-down.svg" => "model-arrows",
        "icons/copy.svg" => "copy",
        "icons/ellipsis.svg" => "more",
        "icons/info.svg" => "info",
        "icons/plus.svg" => "plus",
        "icons/search.svg" => "search",
        "icons/settings.svg" => "settings",
        "icons/window-close.svg" => "window-close",
        "icons/close.svg" | "icons/x.svg" => "close",
        "icons/window-maximize.svg" => "window-maximize",
        "icons/window-minimize.svg" => "window-minimize",
        "icons/window-restore.svg" => "window-restore",
        _ => path,
    };
    Some(match path {
        "window-brand.png" => include_bytes!("../../../../desktop/assets/icon-32.png"),
        "color-dot" => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="6.4"/></svg>"#,
        "agent-new-chat" => include_bytes!("../../assets/fluent/agent-new-chat.svg"),
        "appearance" => include_bytes!("../../assets/fluent/appearance.svg"),
        "arrow-down" => include_bytes!("../../assets/fluent/arrow-down.svg"),
        "arrow-up" => include_bytes!("../../assets/fluent/arrow-up.svg"),
        "automations" => include_bytes!("../../assets/fluent/automations.svg"),
        "book-open" => include_bytes!("../../assets/fluent/book-open.svg"),
        "branch-fork" => include_bytes!("../../assets/fluent/branch-fork.svg"),
        "back-20" => include_bytes!("../../assets/fluent/back-20.svg"),
        "back" => include_bytes!("../../assets/fluent/back.svg"),
        "caret-right" => include_bytes!("../../assets/fluent/caret-right.svg"),
        "chat-archive" => include_bytes!("../../assets/fluent/chat-archive.svg"),
        "chat" => include_bytes!("../../assets/fluent/chat.svg"),
        "check-circle" => include_bytes!("../../assets/fluent/check-circle.svg"),
        "check-20" => include_bytes!("../../assets/fluent/check-20.svg"),
        "check" => include_bytes!("../../assets/fluent/check.svg"),
        "checkbox-checked" => include_bytes!("../../assets/fluent/checkbox-checked.svg"),
        "checkbox-unchecked" => include_bytes!("../../assets/fluent/checkbox-unchecked.svg"),
        "chevron-down" => include_bytes!("../../assets/fluent/chevron-down.svg"),
        "chevron-up" => include_bytes!("../../assets/fluent/chevron-up.svg"),
        "chevron" => include_bytes!("../../assets/fluent/chevron.svg"),
        "clock" => include_bytes!("../../assets/fluent/clock.svg"),
        "close-12" => include_bytes!("../../assets/fluent/close-12.svg"),
        "close-20" => include_bytes!("../../assets/fluent/close-20.svg"),
        "close" => include_bytes!("../../assets/fluent/close.svg"),
        "connect" => include_bytes!("../../assets/fluent/connect.svg"),
        "copy" => include_bytes!("../../assets/fluent/copy.svg"),
        "desktop" => include_bytes!("../../assets/fluent/desktop.svg"),
        "dismiss-circle" => include_bytes!("../../assets/fluent/dismiss-circle.svg"),
        "documents" => include_bytes!("../../assets/fluent/documents.svg"),
        "downloads" => include_bytes!("../../assets/fluent/downloads.svg"),
        "drive" => include_bytes!("../../assets/fluent/drive.svg"),
        "eject" => include_bytes!("../../assets/fluent/eject.svg"),
        "file-link" => include_bytes!("../../assets/fluent/file-link.svg"),
        "folder-open" => include_bytes!("../../assets/fluent/folder-open.svg"),
        "folder" => include_bytes!("../../assets/fluent/folder.svg"),
        "forward" => include_bytes!("../../assets/fluent/forward.svg"),
        "go-to-folder" => include_bytes!("../../assets/fluent/go-to-folder.svg"),
        "grid" => include_bytes!("../../assets/fluent/grid.svg"),
        "history" => include_bytes!("../../assets/fluent/history.svg"),
        "home" => include_bytes!("../../assets/fluent/home.svg"),
        "info" => include_bytes!("../../assets/fluent/info.svg"),
        "keyboard" => include_bytes!("../../assets/fluent/keyboard.svg"),
        "list" => include_bytes!("../../assets/fluent/list.svg"),
        "message-send" => include_bytes!("../../assets/fluent/message-send.svg"),
        "model-arrows" => include_bytes!("../../assets/fluent/model-arrows.svg"),
        "models" => include_bytes!("../../assets/fluent/models.svg"),
        "more-16" => include_bytes!("../../assets/fluent/more-16.svg"),
        "more" => include_bytes!("../../assets/fluent/more.svg"),
        "notice-error" => include_bytes!("../../assets/fluent/notice-error.svg"),
        "notice-info" => include_bytes!("../../assets/fluent/notice-info.svg"),
        "notice-success" => include_bytes!("../../assets/fluent/notice-success.svg"),
        "open" => include_bytes!("../../assets/fluent/open.svg"),
        "options" => include_bytes!("../../assets/fluent/options.svg"),
        "panel" => include_bytes!("../../assets/fluent/panel.svg"),
        "pause-circle" => include_bytes!("../../assets/fluent/pause-circle.svg"),
        "pictures" => include_bytes!("../../assets/fluent/pictures.svg"),
        "place-desktop" => include_bytes!("../../assets/fluent/place-desktop.svg"),
        "place-documents" => include_bytes!("../../assets/fluent/place-documents.svg"),
        "place-downloads" => include_bytes!("../../assets/fluent/place-downloads.svg"),
        "place-drive" => include_bytes!("../../assets/fluent/place-drive.svg"),
        "place-folder" => include_bytes!("../../assets/fluent/place-folder.svg"),
        "place-home" => include_bytes!("../../assets/fluent/place-home.svg"),
        "place-icloud" => include_bytes!("../../assets/fluent/place-icloud.svg"),
        "place-pictures" => include_bytes!("../../assets/fluent/place-pictures.svg"),
        "place-recents" => include_bytes!("../../assets/fluent/place-recents.svg"),
        "place-removable-drive" => include_bytes!("../../assets/fluent/place-removable-drive.svg"),
        "place-settings" => include_bytes!("../../assets/fluent/place-settings.svg"),
        "place-trash" => include_bytes!("../../assets/fluent/place-trash.svg"),
        "plus" => include_bytes!("../../assets/fluent/plus.svg"),
        "providers" => include_bytes!("../../assets/fluent/providers.svg"),
        "refresh" => include_bytes!("../../assets/fluent/refresh.svg"),
        "search-20" => include_bytes!("../../assets/fluent/search-20.svg"),
        "search" => include_bytes!("../../assets/fluent/search.svg"),
        "send" => include_bytes!("../../assets/fluent/send.svg"),
        "settings" => include_bytes!("../../assets/fluent/settings.svg"),
        "sparkle" => include_bytes!("../../assets/fluent/sparkle.svg"),
        "spinner" => include_bytes!("../../assets/fluent/spinner.svg"),
        "stop" => include_bytes!("../../assets/fluent/stop.svg"),
        "subtract-circle" => include_bytes!("../../assets/fluent/subtract-circle.svg"),
        "suggest-chat" => include_bytes!("../../assets/fluent/suggest-chat.svg"),
        "sync-16" => include_bytes!("../../assets/fluent/sync-16.svg"),
        "terminal" => include_bytes!("../../assets/fluent/terminal.svg"),
        "trash" => include_bytes!("../../assets/fluent/trash.svg"),
        "update-hide" => include_bytes!("../../assets/fluent/update-hide.svg"),
        "warning" => include_bytes!("../../assets/fluent/warning.svg"),
        "window-close" => include_bytes!("../../assets/fluent/window-close.svg"),
        "window-maximize" => include_bytes!("../../assets/fluent/window-maximize.svg"),
        "window-minimize" => include_bytes!("../../assets/fluent/window-minimize.svg"),
        "window-restore" => include_bytes!("../../assets/fluent/window-restore.svg"),
        _ => return None,
    })
}
