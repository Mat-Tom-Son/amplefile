mod thumbnail_cache;

use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::Button;
use gpui::{Div, Image, ImageFormat, ObjectFit, SharedString, div, img, uniform_list};
use rustix::fs::{Mode, OFlags};
use std::{
    fs::File,
    io::{self, Cursor, Read},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

actions!(
    preview,
    [PreviewFile, ClosePreview, NextPreview, PreviousPreview]
);
pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("space", PreviewFile, Some("Files")),
        KeyBinding::new("space", ClosePreview, Some("FilePreview")),
        KeyBinding::new("escape", ClosePreview, Some("FilePreview")),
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
pub enum Body {
    Loading,
    Text(Vec<SharedString>, bool),
    Picture(Arc<Image>),
    Unsupported,
    Message(String),
}
pub struct Preview {
    key: Fingerprint,
    kind: amplefile_core::EntryKind,
    kind_label: String,
    page: u32,
    version: u64,
    pub body: Body,
    focus: FocusHandle,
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
fn pdf(file: File, page: u32, side: u32) -> io::Result<Vec<u8>> {
    if file.metadata()?.len() > 200 * 1024 * 1024 {
        return Err(invalid("This PDF is too large to preview."));
    }
    let mut child = Command::new("pdftoppm")
        .args([
            "-f",
            &page.to_string(),
            "-l",
            &page.to_string(),
            "-singlefile",
            "-scale-to",
            &side.to_string(),
            "-png",
            "-",
        ])
        .stdin(Stdio::from(file))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                invalid("PDF Preview needs Poppler. Open the file in its default app.")
            } else {
                e
            }
        })?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(invalid("Could not read the PDF page."));
    };
    std::thread::scope(|scope| {
        let pipe = scope.spawn(move || {
            let mut result = vec![];
            stdout
                .take(12 * 1024 * 1024 + 1)
                .read_to_end(&mut result)
                .map(|_| result)
        });
        let start = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait()? {
                break s;
            }
            if start.elapsed() > Duration::from_secs(10) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(invalid("PDF Preview timed out."));
            }
            std::thread::sleep(Duration::from_millis(16))
        };
        let bytes = pipe
            .join()
            .map_err(|_| invalid("Could not read the PDF page."))??;
        if !status.success() || bytes.len() > 12 * 1024 * 1024 || !bytes.starts_with(b"\x89PNG") {
            return Err(invalid("This PDF page could not be displayed."));
        }
        Ok(bytes)
    })
}
fn picture(key: &Fingerprint, page: u32, side: u32) -> io::Result<Arc<Image>> {
    picture_file(open_file(key)?, key, page, side)
}

fn picture_file(file: File, key: &Fingerprint, page: u32, side: u32) -> io::Result<Arc<Image>> {
    let kind = ext(&key.path);
    let png = if kind == "pdf" {
        pdf(file, page, side)?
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
fn load(key: &Fingerprint, page: u32) -> io::Result<Body> {
    let ext = ext(&key.path);
    if image_kind(&ext) || ext == "pdf" {
        return picture(key, page, 1200).map(Body::Picture);
    }
    let f = open_file(key)?;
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
impl FileManager {
    pub fn show_preview(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.cursor else { return };
        let i = i
            .saturating_add_signed(delta)
            .min(self.entries.len().saturating_sub(1));
        let Some(file) = self.entries.get(i) else {
            return;
        };
        let key = Fingerprint::from(file);
        let kind = file.kind;
        let kind_label = places::kind_label(file);
        let regular = file.kind == amplefile_core::EntryKind::File;
        if self.preview.as_ref().is_none_or(|p| p.key != key) {
            self.select(i, false, false, window, cx);
            let focus = cx.focus_handle();
            self.preview = Some(Preview {
                key,
                kind,
                kind_label,
                page: 1,
                version: 0,
                focus,
                body: Body::Loading,
            });
        }
        if let Some(p) = &self.preview {
            p.focus.focus(window);
        }
        if regular {
            self.read_preview(cx)
        } else if let Some(p) = &mut self.preview {
            p.body = Body::Unsupported;
            cx.notify()
        }
    }
    pub fn read_preview(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.preview else { return };
        p.version += 1;
        p.body = Body::Loading;
        let key = p.key.clone();
        let page = p.page;
        let version = p.version;
        let target = key.clone();
        let read = cx
            .background_executor()
            .spawn(async move { load(&target, page) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this
                    .preview
                    .as_mut()
                    .filter(|p| p.key == key && p.version == version)
                {
                    p.body = result.unwrap_or_else(|e| Body::Message(e.to_string()));
                    cx.notify()
                }
            });
        })
        .detach();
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
                this.thumbs.pending.remove(&key);
                if this.thumbs.rows.len() >= 128 {
                    this.thumbs.rows.pop_front();
                }
                this.thumbs.rows.push_back((key, pic));
                cx.notify()
            });
        })
        .detach();
        None
    }
}

impl FileManager {
    pub fn preview_overlay(&self, cx: &Context<Self>) -> Option<Div> {
        let p = self.preview.as_ref()?;
        let path = p.key.path.clone();
        let title = format!("Preview of {}", places::folder_name(&path));
        let mut bar = div().flex().w_full().gap(px(6.)).items_center().child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(places::folder_name(&path)),
        );
        if ext(&path) == "pdf" {
            if p.page > 1 {
                bar = bar.child(
                    Button::new("prev-page")
                        .accessible()
                        .label("Previous Page")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(p) = &mut this.preview {
                                p.page = p.page.saturating_sub(1).max(1);
                                this.read_preview(cx)
                            }
                        })),
                );
            }
            bar = bar.child(format!("Page {}", p.page)).child(
                Button::new("next-page")
                    .accessible()
                    .label("Next Page")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(p) = &mut this.preview {
                            p.page = p.page.saturating_add(1);
                            this.read_preview(cx)
                        }
                    })),
            );
        }
        bar = bar
            .child(
                Button::new("open-preview-file")
                    .accessible()
                    .label("Open")
                    .on_click(move |_, _, cx| cx.open_with_system(&path)),
            )
            .child(
                Button::new("close-preview")
                    .accessible_as(accesskit::Role::Button, "Close Preview")
                    .label("Close")
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.preview = None;
                        this.focus.focus(w);
                        cx.notify()
                    })),
            );
        let mut panel = div()
            .id("preview-body")
            .track_focus(&p.focus)
            .key_context("FilePreview")
            .absolute()
            .inset_0()
            .m(px(38.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(Color::ScrollbarThumb))
            .bg(rgb(Color::Window))
            .occlude()
            .on_action(cx.listener(|this, _: &ClosePreview, w, cx| {
                this.preview = None;
                this.focus.focus(w);
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &NextPreview, w, cx| this.show_preview(1, w, cx)))
            .on_action(cx.listener(|this, _: &PreviousPreview, w, cx| this.show_preview(-1, w, cx)))
            .child(bar);
        match &p.body {
            Body::Loading => panel = panel.child("Loading…"),
            Body::Picture(pic) => {
                panel = panel.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(img(pic.clone()).size_full().object_fit(ObjectFit::Contain)),
                )
            }
            Body::Unsupported => {
                panel = panel.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(crate::views::entry_glyph(
                            &p.key.path,
                            p.kind == amplefile_core::EntryKind::Folder,
                            76.,
                        ))
                        .child(p.kind_label.clone())
                        .children(p.key.size.map(places::bytes)),
                )
            }
            Body::Message(message) => {
                panel = panel.child(message.clone()).child(
                    Button::new("retry-preview")
                        .accessible()
                        .label("Try Again")
                        .on_click(cx.listener(|this, _, _, cx| this.read_preview(cx))),
                )
            }
            Body::Text(lines, truncated) => {
                panel = panel.child(
                    uniform_list(
                        "preview-lines",
                        lines.len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, _| {
                            let Some(Preview {
                                body: Body::Text(lines, _),
                                ..
                            }) = &this.preview
                            else {
                                return vec![];
                            };
                            range
                                .filter_map(|i| lines.get(i))
                                .map(|s| {
                                    div()
                                        .h(px(20.))
                                        .font_family("monospace")
                                        .text_size(px(13.))
                                        .child(s.clone())
                                })
                                .collect()
                        }),
                    )
                    .flex_1(),
                );
                if *truncated {
                    panel = panel.child("Showing the first 256 KB")
                }
            }
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .bg(crate::appearance::theme::quick_look_backdrop())
                .occlude()
                .child(
                    crate::semantics::Description::new(
                        "preview-dialog",
                        accesskit::Role::Dialog,
                        title,
                    )
                    .focused_with(p.focus.clone())
                    .modal()
                    .wrap(panel),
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
        assert!(matches!(load(&key(doc), 1)?, Body::Unsupported));
        assert!(!thumbnail_kind(&ext(&svg)));
        assert!(matches!(load(&key(svg), 1)?, Body::Picture(_)));
        Ok(())
    }
}
