mod pdf;
mod thumbnail_cache;

pub(crate) use pdf::{RENDER_ARGUMENT, run_render_worker};

use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::Button;
use crate::views::caption;
use amplefile_desktop::ui::{Button as DesignButton, ButtonSize, IconButton, PreviewFrame, tokens};
use gpui::{Div, Image, ImageFormat, ObjectFit, SharedString, div, img, uniform_list};
use rustix::fs::{Mode, OFlags};
use std::{
    fs::File,
    io::{self, Cursor, Read},
    sync::Arc,
    time::{Duration, SystemTime},
};

actions!(
    preview,
    [
        PreviewFile,
        ClosePreview,
        NextPreview,
        PreviousPreview,
        PdfDown,
        PdfUp,
        PdfPageDown,
        PdfPageUp
    ]
);
pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("space", PreviewFile, Some("Files")),
        KeyBinding::new("space", ClosePreview, Some("FilePreview")),
        KeyBinding::new("escape", ClosePreview, Some("FilePreview")),
        KeyBinding::new("space", PdfPageDown, Some("PdfPreview")),
        KeyBinding::new("pagedown", PdfPageDown, Some("PdfPreview")),
        KeyBinding::new("shift-space", PdfPageUp, Some("PdfPreview")),
        KeyBinding::new("pageup", PdfPageUp, Some("PdfPreview")),
        KeyBinding::new("down", PdfDown, Some("PdfPreview")),
        KeyBinding::new("right", PdfDown, Some("PdfPreview")),
        KeyBinding::new("up", PdfUp, Some("PdfPreview")),
        KeyBinding::new("left", PdfUp, Some("PdfPreview")),
        KeyBinding::new("escape", ClosePreview, Some("PdfPreview")),
        KeyBinding::new("right", NextPreview, Some("FilePreview")),
        KeyBinding::new("down", NextPreview, Some("FilePreview")),
        KeyBinding::new("left", PreviousPreview, Some("FilePreview")),
        KeyBinding::new("up", PreviousPreview, Some("FilePreview")),
    ])
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fingerprint {
    path: PathBuf,
    size: Option<u64>,
    modified: Option<SystemTime>,
}
impl From<&FileEntry> for Fingerprint {
    fn from(f: &FileEntry) -> Self {
        Self {
            path: f.path.clone(),
            size: f.size_bytes,
            modified: f.modified,
        }
    }
}
enum Body {
    Loading,
    Text(Vec<SharedString>, bool),
    Picture(Arc<Image>),
    Pdf(Entity<pdf::PdfPreview>),
    Unsupported,
    Message(String),
}
pub struct Preview {
    key: Fingerprint,
    kind: amplefile_core::EntryKind,
    kind_label: String,
    version: u64,
    read: Option<gpui::Task<()>>,
    body: Body,
    opening_pdf: Option<Arc<pdf::Cancellation>>,
    focus: FocusHandle,
}
impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(opening) = self.opening_pdf.take() {
            opening.cancel();
        }
    }
}

#[derive(Default)]
pub struct Thumbnails {
    rows: std::collections::VecDeque<(Fingerprint, Option<Arc<Image>>)>,
    pending: std::collections::HashSet<Fingerprint>,
}
fn ext(path: &Path) -> String {
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
fn image_kind(ext: &str) -> bool {
    ["jpg", "jpeg", "gif", "png", "webp", "bmp", "svg", "avif"]
        .iter()
        .any(|kind| ext.eq_ignore_ascii_case(kind))
}
fn thumbnail_kind(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("pdf") || (!ext.eq_ignore_ascii_case("svg") && image_kind(ext))
}
fn invalid(s: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s.to_string())
}
fn open_file(key: &Fingerprint) -> io::Result<File> {
    let file = File::from(rustix::fs::open(
        &key.path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    let md = file.metadata()?;
    if !md.is_file()
        || key.size.is_some_and(|n| n != md.len())
        || key.modified.is_some_and(|t| md.modified().ok() != Some(t))
    {
        return Err(invalid(
            "The item changed. Refresh the folder and try again.",
        ));
    }
    Ok(file)
}
fn picture_file(file: File, key: &Fingerprint, side: u32) -> io::Result<Arc<Image>> {
    let kind = ext(&key.path);
    let png = if kind == "pdf" {
        pdf::thumbnail(file, side)?
    } else {
        let mut source = vec![];
        file.take((12 << 20) + 1).read_to_end(&mut source)?;
        if source.len() > 12 << 20 {
            return Err(invalid("This image is too large to preview."));
        }
        if kind == "svg" {
            svg_thumbnail(&source, side)?
        } else {
            return raster_thumbnail(source, side);
        }
    };
    Ok(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}
pub(super) fn svg_thumbnail(source: &[u8], side: u32) -> io::Result<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_data(source, &Default::default()).map_err(invalid)?;
    let size = tree.size();
    let zoom = (side as f32 / size.width().max(size.height())).min(1.);
    let mut pixels = resvg::tiny_skia::Pixmap::new(
        (size.width() * zoom).ceil() as u32,
        (size.height() * zoom).ceil() as u32,
    )
    .ok_or_else(|| invalid("Invalid image size."))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(zoom, zoom),
        &mut pixels.as_mut(),
    );
    pixels.encode_png().map_err(invalid)
}
pub(super) fn raster_thumbnail(source: Vec<u8>, side: u32) -> io::Result<Arc<Image>> {
    let mut reader = image::ImageReader::new(Cursor::new(source)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(160 << 20);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits);
    let picture = reader.decode().map_err(invalid)?.thumbnail(side, side);
    let mut bytes = Cursor::new(vec![]);
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(invalid)?;
    Ok(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        bytes.into_inner(),
    )))
}
fn load(key: &Fingerprint) -> io::Result<Body> {
    let ext = ext(&key.path);
    let f = open_file(key)?;
    if image_kind(&ext) {
        return picture_file(f, key, 1200).map(Body::Picture);
    }
    let mut bytes = Vec::new();
    f.take(256 * 1024 + 1).read_to_end(&mut bytes)?;
    let truncated = bytes.len() > 256 * 1024;
    bytes.truncate(256 * 1024);
    if bytes
        .iter()
        .take(4096)
        .any(|b| *b == 0 || (b < &9) || (14..32).contains(b))
    {
        return Ok(Body::Unsupported);
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok(Body::Text(
        text.lines()
            .map(|s| SharedString::from(s.to_owned()))
            .collect(),
        truncated,
    ))
}
enum Loaded {
    Pdf(pdf::Document, pdf::Layout),
    Other(Body),
}

impl FileManager {
    pub fn show_preview(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.browser.cursor else { return };
        let i = i
            .saturating_add_signed(delta)
            .min(self.browser.entries.len().saturating_sub(1));
        let Some(file) = self.browser.entries.get(i) else {
            return;
        };
        let key = Fingerprint::from(file);
        let kind = file.kind;
        let kind_label = places::kind_label(file);
        let regular = file.kind == amplefile_core::EntryKind::File;
        let different = self.inspector.preview.as_ref().is_none_or(|p| p.key != key);
        if different {
            self.select(i, false, false, window, cx);
            let focus = cx.focus_handle();
            self.inspector.preview = Some(Preview {
                key,
                kind,
                kind_label,
                version: 0,
                read: None,
                opening_pdf: None,
                focus,
                body: Body::Loading,
            });
        }
        if let Some(p) = &self.inspector.preview {
            p.focus.focus(window);
        }
        if regular {
            if different {
                self.read_preview(window, cx);
            }
        } else if let Some(p) = &mut self.inspector.preview {
            p.body = Body::Unsupported;
            cx.notify()
        }
    }
    fn scroll_pdf(&mut self, direction: f32, page: bool, cx: &mut Context<Self>) {
        if let Some(Preview {
            body: Body::Pdf(view),
            ..
        }) = &self.inspector.preview
        {
            view.update(cx, |pdf, cx| pdf.scroll(direction, page, cx));
        }
    }

    pub fn read_preview(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.inspector.preview else {
            return;
        };
        p.version += 1;
        p.body = Body::Loading;
        let key = p.key.clone();
        let version = p.version;
        let target = key.clone();
        let layout = pdf::Layout::for_window(window);
        if let Some(opening) = p.opening_pdf.take() {
            opening.cancel();
        }
        p.opening_pdf =
            (ext(&target.path) == "pdf").then(|| Arc::new(pdf::Cancellation::default()));
        let opening = p.opening_pdf.clone();
        let read = cx.background_executor().spawn(async move {
            if let Some(opening) = opening {
                return open_file(&target)
                    .and_then(|file| pdf::Document::open(file, &opening))
                    .map(|document| Loaded::Pdf(document, layout));
            }
            load(&target).map(Loaded::Other)
        });
        let task = cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this
                    .inspector
                    .preview
                    .as_mut()
                    .filter(|p| p.key == key && p.version == version)
                {
                    p.opening_pdf = None;
                    p.body = match result {
                        Ok(Loaded::Pdf(document, layout)) => {
                            Body::Pdf(cx.new(|cx| pdf::PdfPreview::new(document, layout, cx)))
                        }
                        Ok(Loaded::Other(body)) => body,
                        Err(error) => Body::Message(error.to_string()),
                    };
                    cx.notify()
                }
            });
        });
        p.read = Some(task);
        cx.notify()
    }
}

impl Thumbnails {
    pub(crate) fn get(
        &mut self,
        state: &Path,
        file: &FileEntry,
        cx: &mut Context<FileManager>,
    ) -> Option<Arc<Image>> {
        self.get_for(state, file, cx, |this| &mut this.inspector.thumbnails)
    }

    pub(crate) fn get_for<T: 'static>(
        &mut self,
        state: &Path,
        file: &FileEntry,
        cx: &mut Context<T>,
        project: fn(&mut T) -> &mut Thumbnails,
    ) -> Option<Arc<Image>> {
        if file.kind != amplefile_core::EntryKind::File
            || !file
                .path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(thumbnail_kind)
        {
            return None;
        }
        if let Some((_, img)) = self.rows.iter().find(|(key, _)| {
            key.path == file.path && key.size == file.size_bytes && key.modified == file.modified
        }) {
            return img.clone();
        }
        if self.pending.len() >= 2 {
            return None;
        }
        let key = Fingerprint::from(file);
        if !self.pending.insert(key.clone()) {
            return None;
        }
        let target = key.clone();
        let profile = state.to_owned();
        let read = cx
            .background_executor()
            .spawn(async move { thumbnail_cache::thumbnail(&profile, &target).ok() });
        cx.spawn(async move |this, cx| {
            let pic = read.await;
            let _ = this.update(cx, |this, cx| {
                let cache = project(this);
                cache.pending.remove(&key);
                if cache.rows.len() >= 128 {
                    cache.rows.pop_front();
                }
                cache.rows.push_back((key, pic));
                cx.notify()
            });
        })
        .detach();
        None
    }
}

impl FileManager {
    pub fn preview_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let p = self.inspector.preview.as_ref()?;
        let path = p.key.path.clone();
        let title = format!("Preview of {}", places::folder_name(&path));
        let ui = crate::appearance::ui();
        let line = rgb(Color::Border);
        let open_path = path.clone();
        let bar = PreviewFrame::heading(ui, places::folder_name(&path), line)
            .when(p.kind == amplefile_core::EntryKind::File, |bar| {
                bar.child(
                    crate::semantics::Description::new(
                        "open-preview-file",
                        accesskit::Role::Button,
                        "Open",
                    )
                    .press(
                        DesignButton::new(ui, "open-preview-file", "Open")
                            .size(ButtonSize::Compact)
                            .build(),
                        move |_, _, cx| cx.open_with_system(&open_path),
                    ),
                )
            })
            .child(
                crate::semantics::Description::new(
                    "close-preview",
                    accesskit::Role::Button,
                    "Close Preview",
                )
                .press(
                    IconButton::new(ui, "close-preview", "Close Preview", "close").build(),
                    cx.listener(|this, _, w, cx| {
                        this.inspector.preview = None;
                        this.focus.focus(w);
                        cx.notify()
                    }),
                ),
            );
        let panel = PreviewFrame::layout(ui, window.viewport_size(), line)
            .id("preview-body")
            .track_focus(&p.focus)
            .key_context(if ext(&p.key.path) == "pdf" {
                "PdfPreview"
            } else {
                "FilePreview"
            })
            .occlude()
            .on_action(cx.listener(|this, _: &ClosePreview, w, cx| {
                this.inspector.preview = None;
                this.focus.focus(w);
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &PdfDown, _, cx| this.scroll_pdf(1., false, cx)))
            .on_action(cx.listener(|this, _: &PdfUp, _, cx| this.scroll_pdf(-1., false, cx)))
            .on_action(cx.listener(|this, _: &PdfPageDown, _, cx| this.scroll_pdf(1., true, cx)))
            .on_action(cx.listener(|this, _: &PdfPageUp, _, cx| this.scroll_pdf(-1., true, cx)))
            .on_action(cx.listener(|this, _: &NextPreview, w, cx| this.show_preview(1, w, cx)))
            .on_action(cx.listener(|this, _: &PreviousPreview, w, cx| this.show_preview(-1, w, cx)))
            .child(bar);
        let mut body = PreviewFrame::body(rgb(Color::Window));
        match &p.body {
            Body::Loading => body = body.child("Loading…"),
            Body::Picture(pic) => {
                body = body.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .p(tokens::SPACE_16)
                        .child(img(pic.clone()).size_full().object_fit(ObjectFit::Contain)),
                )
            }
            Body::Pdf(view) => body = body.child(view.clone()),
            Body::Unsupported => {
                body = body.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(tokens::SPACE_4)
                        .child(crate::views::file_glyph(
                            &p.key.path,
                            p.kind == amplefile_core::EntryKind::Folder,
                            f32::from(tokens::PREVIEW_CARD_ICON),
                        ))
                        .child(p.kind_label.clone())
                        .children(p.key.size.map(places::bytes)),
                )
            }
            Body::Message(message) => {
                body = body.child(message.clone()).child(
                    Button::file_manager("retry-preview")
                        .accessible()
                        .label("Try Again")
                        .on_click(cx.listener(|this, _, window, cx| this.read_preview(window, cx))),
                )
            }
            Body::Text(lines, truncated) => {
                let font = gpui::font(crate::appearance::preview_code_family());
                body = body.child(PreviewFrame::text_content(
                    uniform_list(
                        "preview-lines",
                        lines.len(),
                        cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                            let Some(Preview {
                                body: Body::Text(lines, _),
                                ..
                            }) = &this.inspector.preview
                            else {
                                return vec![];
                            };
                            range
                                .filter_map(|i| lines.get(i))
                                .map(|s| PreviewFrame::text_line(ui, s.clone(), font.clone()))
                                .collect()
                        }),
                    )
                    .flex_1(),
                ));
                if *truncated {
                    body = body.child(
                        caption("Preview stops at 256 KB.")
                            .px(tokens::SPACE_18)
                            .pb(tokens::SPACE_14),
                    )
                }
            }
        }
        Some(
            PreviewFrame::overlay(if cfg!(target_os = "linux") {
                tokens::LINUX_TITLEBAR_HEIGHT
            } else {
                gpui::Pixels::ZERO
            })
            .child(
                crate::semantics::Description::new(
                    "preview-dialog",
                    accesskit::Role::Dialog,
                    title,
                )
                .focused_with(p.focus.clone())
                .wrap(panel.child(body)),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_binary_has_metadata_and_svg_remains_previewable() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let doc = fixture.path().join("Notes.docx");
        std::fs::write(&doc, b"PK\x03\x04\0\0")?;
        let svg = fixture.path().join("Artwork.SVG");
        std::fs::write(&svg, br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>"#)?;
        let key = |path| Fingerprint {
            path,
            size: None,
            modified: None,
        };
        assert!(matches!(load(&key(doc))?, Body::Unsupported));
        assert!(!thumbnail_kind(&ext(&svg)));
        assert!(matches!(load(&key(svg))?, Body::Picture(_)));
        Ok(())
    }
}
