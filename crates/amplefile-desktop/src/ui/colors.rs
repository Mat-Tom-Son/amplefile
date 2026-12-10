//! File-window colors used by the released file artwork and List selection.

pub const FILE_SELECTION_ACCENT: u32 = 0x0a64d6;

pub(super) const FOLDER_TAB: u32 = 0x4a9de6;
pub(super) const FOLDER_FRONT: u32 = 0x62b3f4;
pub(super) const DOCUMENT_OUTLINE: u32 = 0xc4c4cb;
pub(super) const DOCUMENT_RULE: u32 = 0xdadae0;
pub(super) const DOCUMENT_PDF: u32 = 0xde4339;
pub(super) const DOCUMENT_WRITING: u32 = 0x2f6ddb;
pub(super) const DOCUMENT_TABLE: u32 = 0x1e8a4c;
pub(super) const DOCUMENT_SLIDES: u32 = 0xd9622a;
pub(super) const DOCUMENT_WEB: u32 = 0xc2410c;
pub(super) const DOCUMENT_DATA: u32 = 0x0f766e;
pub(super) const DOCUMENT_CODE: u32 = 0x6b57c9;
pub(super) const DOCUMENT_DEFAULT: u32 = 0x77777f;
pub(super) const IMAGE_ARTWORK: u32 = 0x7fb3e0;
pub(super) const MEDIA_ARTWORK: u32 = 0xa98bd8;
pub(super) const PACKAGE_ARTWORK: u32 = 0xd8c29a;
pub(super) const PACKAGE_TAPE: u32 = 0xbd9d61;
pub(super) const SEARCH_MATCH: u32 = 0xffc400;

// Interpolate premultiplied channels so a translucent endpoint can become
// opaque without a visible jump when the transition lands.
pub(super) fn interpolate_rgba(off: gpui::Rgba, on: gpui::Rgba, progress: f32) -> gpui::Rgba {
    let from = off.a * (1. - progress);
    let to = on.a * progress;
    let alpha = from + to;
    if alpha == 0. {
        return gpui::Rgba::default();
    }
    let channel = |off, on| (off * from + on * to) / alpha;
    gpui::Rgba {
        r: channel(off.r, on.r),
        g: channel(off.g, on.g),
        b: channel(off.b, on.b),
        a: alpha,
    }
}
