//! Bundled Microsoft Fluent UI System Icons, pinned to the Linux 0.4.1 release.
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
        "icons/window-close.svg" | "icons/close.svg" | "icons/x.svg" => "close",
        "icons/window-maximize.svg" => "window-maximize",
        "icons/window-minimize.svg" => "window-minimize",
        "icons/window-restore.svg" => "window-restore",
        _ => path,
    };
    Some(match path {
        "agent-new-chat" => include_bytes!("../../assets/fluent/agent-new-chat.svg"),
        "appearance" => include_bytes!("../../assets/fluent/appearance.svg"),
        "arrow-down" => include_bytes!("../../assets/fluent/arrow-down.svg"),
        "arrow-up" => include_bytes!("../../assets/fluent/arrow-up.svg"),
        "automations" => include_bytes!("../../assets/fluent/automations.svg"),
        "book-open" => include_bytes!("../../assets/fluent/book-open.svg"),
        "branch-fork" => include_bytes!("../../assets/fluent/branch-fork.svg"),
        "back" => include_bytes!("../../assets/fluent/back.svg"),
        "chat-archive" => include_bytes!("../../assets/fluent/chat-archive.svg"),
        "caret-right" => include_bytes!("../../assets/fluent/caret-right.svg"),
        "chat" => include_bytes!("../../assets/fluent/chat.svg"),
        "checkbox-checked" => include_bytes!("../../assets/fluent/checkbox-checked.svg"),
        "checkbox-unchecked" => include_bytes!("../../assets/fluent/checkbox-unchecked.svg"),
        "check-circle" => include_bytes!("../../assets/fluent/check-circle.svg"),
        "check" => include_bytes!("../../assets/fluent/check.svg"),
        "chevron-down" => include_bytes!("../../assets/fluent/chevron-down.svg"),
        "chevron-up" => include_bytes!("../../assets/fluent/chevron-up.svg"),
        "chevron" => include_bytes!("../../assets/fluent/chevron.svg"),
        "clock" => include_bytes!("../../assets/fluent/clock.svg"),
        "close" => include_bytes!("../../assets/fluent/close.svg"),
        "connect" => include_bytes!("../../assets/fluent/connect.svg"),
        "copy" => include_bytes!("../../assets/fluent/copy.svg"),
        "desktop" => include_bytes!("../../assets/fluent/desktop.svg"),
        "dismiss-circle" => include_bytes!("../../assets/fluent/dismiss-circle.svg"),
        "documents" => include_bytes!("../../assets/fluent/documents.svg"),
        "downloads" => include_bytes!("../../assets/fluent/downloads.svg"),
        "drive" => include_bytes!("../../assets/fluent/drive.svg"),
        "eject" => include_bytes!("../../assets/fluent/eject.svg"),
        "folder-open" => include_bytes!("../../assets/fluent/folder-open.svg"),
        "folder" => include_bytes!("../../assets/fluent/folder.svg"),
        "forward" => include_bytes!("../../assets/fluent/forward.svg"),
        "grid" => include_bytes!("../../assets/fluent/grid.svg"),
        "history" => include_bytes!("../../assets/fluent/history.svg"),
        "home" => include_bytes!("../../assets/fluent/home.svg"),
        "info" => include_bytes!("../../assets/fluent/info.svg"),
        "keyboard" => include_bytes!("../../assets/fluent/keyboard.svg"),
        "list" => include_bytes!("../../assets/fluent/list.svg"),
        "model-arrows" => include_bytes!("../../assets/fluent/model-arrows.svg"),
        "models" => include_bytes!("../../assets/fluent/models.svg"),
        "more" => include_bytes!("../../assets/fluent/more.svg"),
        "notice-error" => include_bytes!("../../assets/fluent/notice-error.svg"),
        "notice-info" => include_bytes!("../../assets/fluent/notice-info.svg"),
        "notice-success" => include_bytes!("../../assets/fluent/notice-success.svg"),
        "open" => include_bytes!("../../assets/fluent/open.svg"),
        "options" => include_bytes!("../../assets/fluent/options.svg"),
        "panel" => include_bytes!("../../assets/fluent/panel.svg"),
        "pause-circle" => include_bytes!("../../assets/fluent/pause-circle.svg"),
        "pictures" => include_bytes!("../../assets/fluent/pictures.svg"),
        "plus" => include_bytes!("../../assets/fluent/plus.svg"),
        "providers" => include_bytes!("../../assets/fluent/providers.svg"),
        "refresh" => include_bytes!("../../assets/fluent/refresh.svg"),
        "search" => include_bytes!("../../assets/fluent/search.svg"),
        "send" => include_bytes!("../../assets/fluent/send.svg"),
        "settings" => include_bytes!("../../assets/fluent/settings.svg"),
        "sparkle" => include_bytes!("../../assets/fluent/sparkle.svg"),
        "stop" => include_bytes!("../../assets/fluent/stop.svg"),
        "subtract-circle" => include_bytes!("../../assets/fluent/subtract-circle.svg"),
        "terminal" => include_bytes!("../../assets/fluent/terminal.svg"),
        "trash" => include_bytes!("../../assets/fluent/trash.svg"),
        "warning" => include_bytes!("../../assets/fluent/warning.svg"),
        "window-maximize" => include_bytes!("../../assets/fluent/window-maximize.svg"),
        "window-minimize" => include_bytes!("../../assets/fluent/window-minimize.svg"),
        "window-restore" => include_bytes!("../../assets/fluent/window-restore.svg"),
        _ => return None,
    })
}
