//! File and picture selections are shared with other desktop applications.
//! Text controls use the GPUI text clipboard.
use gpui::{App, Global, Task, Window};
use std::{
    io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Selection {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
    token: Option<String>,
    #[cfg(target_os = "linux")]
    stamp: u64,
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use amplefile_clipboard::{Files, MAX_BYTES, TIMEOUT, X11, read_files};
    use gpui::{ClipboardSelection, MimeClipboard};
    use std::{collections::HashSet, os::unix::fs::MetadataExt, sync::Arc, thread};

    struct Clipboard {
        x11: Option<Arc<X11>>,
        // Join outstanding readers before GPUI disconnects its Wayland display.
        readers: Vec<thread::JoinHandle<()>>,
        instance: String,
        consumed: Option<u64>,
        own_cut: Option<Arc<CutSelection>>,
    }

    struct CutSelection {
        token: String,
        pins: Vec<(u64, u64)>,
        paths: HashSet<PathBuf>,
    }
    impl Global for Clipboard {}
    impl Drop for Clipboard {
        fn drop(&mut self) {
            for reader in self.readers.drain(..) {
                let _ = reader.join();
            }
        }
    }
    fn identities(paths: &[PathBuf]) -> io::Result<Vec<(u64, u64)>> {
        paths
            .iter()
            .map(|p| std::fs::symlink_metadata(p).map(|m| (m.dev(), m.ino())))
            .collect()
    }
    pub fn install(_: &Window, cx: &mut App) {
        if cx.has_global::<Clipboard>() {
            return;
        }
        cx.set_global(Clipboard {
            x11: (cx.compositor_name() != "Wayland").then(Arc::default),
            own_cut: None,
            consumed: None,
            instance: Uuid::new_v4().to_string(),
            readers: vec![],
        });
        cx.on_app_quit(|cx| {
            drop(cx.remove_global::<Clipboard>());
            async {}
        })
        .detach();
    }
    fn wayland(cx: &App) -> io::Result<&dyn MimeClipboard> {
        cx.mime_clipboard()
            .ok_or_else(|| io::Error::other("The Wayland clipboard is unavailable."))
    }
    pub fn write(paths: Vec<PathBuf>, cut: bool, cx: &mut App) -> io::Result<()> {
        let clip = cx.global::<Clipboard>();
        let token = format!("{}:{}", clip.instance, Uuid::new_v4());
        let owned = if cut {
            Some(Arc::new(CutSelection {
                token: token.clone(),
                pins: identities(&paths)?,
                paths: paths.iter().cloned().collect(),
            }))
        } else {
            None
        };
        let files = Files {
            paths,
            cut,
            token: Some(token.clone()),
        };
        if let Some(x11) = &clip.x11 {
            x11.write(&files, None)?;
        } else {
            wayland(cx)?.write(files.formats()?, Some(token))?;
        }
        let clip = cx.global_mut::<Clipboard>();
        let redraw = clip.own_cut.is_some() || owned.is_some();
        clip.own_cut = owned;
        clip.consumed = None;
        if redraw {
            cx.refresh_windows();
        }
        Ok(())
    }
    pub fn write_png(bytes: Vec<u8>, cx: &mut App) -> io::Result<()> {
        if let Some(x11) = &cx.global::<Clipboard>().x11 {
            x11.write_png(bytes)?;
        } else {
            wayland(cx)?.write(vec![("image/png", bytes.into())], None)?;
        }
        let clip = cx.global_mut::<Clipboard>();
        let redraw = clip.own_cut.take().is_some();
        clip.consumed = None;
        if redraw {
            cx.refresh_windows();
        }
        Ok(())
    }
    pub fn read(cx: &mut App) -> Task<io::Result<Selection>> {
        let clip = cx.global::<Clipboard>();
        type ReadSelection = Box<dyn FnOnce() -> io::Result<(Files, u64)> + Send>;
        let read: ReadSelection = if let Some(x11) = &clip.x11 {
            let x11 = x11.clone();
            Box::new(move || x11.read())
        } else {
            let reader =
                match wayland(cx).and_then(|clipboard| clipboard.reader(MAX_BYTES, TIMEOUT)) {
                    Ok(reader) => reader,
                    Err(error) => return Task::ready(Err(error)),
                };
            Box::new(move || {
                let files = read_files(|mime| reader.read(mime))?;
                Ok((files, reader.generation()))
            })
        };
        let consumed = clip.consumed;
        let cut = clip.own_cut.clone();
        let instance = clip.instance.clone();
        let (send, recv) = async_channel::bounded(1);
        let clip = cx.global_mut::<Clipboard>();
        clip.readers.retain(|r| !r.is_finished());
        // GPUI may itself own the text selection. Leave its event loop free
        // while another client (or our own editor) delivers clipboard data.
        let reader = thread::Builder::new()
            .name("Read file selection".into())
            .spawn(move || {
                let result = (|| -> io::Result<Selection> {
                    let (f, stamp) = read()?;
                    if f.cut && consumed == Some(stamp) {
                        return Err(io::Error::other(
                            "Those cut files were already pasted. Cut the files again.",
                        ));
                    }
                    if f.cut
                        && let Some(token) = &f.token
                        && token.split_once(':').is_some_and(|(id, _)| id == instance)
                    {
                        let valid = cut.as_ref().is_some_and(|saved| {
                            &saved.token == token
                                && identities(&f.paths)
                                    .as_ref()
                                    .is_ok_and(|now| now == &saved.pins)
                        });
                        if !valid {
                            return Err(io::Error::other(
                                "The cut selection changed. Cut the files again.",
                            ));
                        }
                    }
                    Ok(Selection {
                        paths: f.paths,
                        cut: f.cut,
                        token: f.token,
                        stamp,
                    })
                })();
                let _ = send.send_blocking(result);
            });
        match reader {
            Ok(thread) => clip.readers.push(thread),
            Err(e) => return Task::ready(Err(e)),
        }
        cx.background_executor()
            .spawn(async move { recv.recv().await.map_err(io::Error::other)? })
    }
    pub fn consumed(selection: &Selection, cx: &mut App) -> io::Result<()> {
        let clip = cx.global_mut::<Clipboard>();
        if let Some(key) = &selection.token
            && clip.own_cut.as_ref().is_some_and(|cut| &cut.token == key)
        {
            return cancel(Some(key), cx);
        }
        clip.consumed = Some(selection.stamp);
        if let Some(x11) = &clip.x11 {
            x11.clear_reviewed(selection.stamp)
        } else {
            wayland(cx)?.clear(ClipboardSelection::Generation(selection.stamp))
        }
    }
    pub fn cancel(token: Option<&str>, cx: &mut App) -> io::Result<()> {
        let clip = cx.global::<Clipboard>();
        let Some(current) = &clip.own_cut else {
            return Ok(());
        };
        if token.is_some_and(|s| s != current.token) {
            return Ok(());
        }
        if let Some(x11) = &clip.x11 {
            x11.clear_if_owned(&current.token)?;
        } else {
            wayland(cx)?.clear(ClipboardSelection::Owner(&current.token))?;
        }
        cx.global_mut::<Clipboard>().own_cut = None;
        cx.refresh_windows();
        Ok(())
    }

    pub fn has_cut(cx: &App) -> bool {
        cx.try_global::<Clipboard>()
            .is_some_and(|clip| clip.own_cut.is_some())
    }

    pub fn is_cut(path: &Path, cx: &App) -> bool {
        cx.try_global::<Clipboard>()
            .and_then(|clip| clip.own_cut.as_ref())
            .is_some_and(|cut| cut.paths.contains(path))
    }
}
#[cfg(not(target_os = "linux"))]
mod platform {
    use super::*;
    use gpui::ClipboardItem;
    use url::Url;
    impl Global for Selection {}
    pub fn install(_: &Window, _: &mut App) {}
    pub fn write_png(bytes: Vec<u8>, cx: &mut App) -> io::Result<()> {
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes);
        cx.write_to_clipboard(ClipboardItem::new_image(&image));
        if has_cut(cx) {
            cx.remove_global::<Selection>();
            cx.refresh_windows();
        }
        Ok(())
    }
    pub fn write(paths: Vec<PathBuf>, cut: bool, cx: &mut App) -> io::Result<()> {
        let uris = paths
            .iter()
            .filter_map(|p| Url::from_file_path(p).ok())
            .map(String::from)
            .collect::<Vec<_>>();
        let token = Uuid::new_v4().to_string();
        cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(
            uris.join("\r\n"),
            token.clone(),
        ));
        cx.set_global(Selection {
            paths,
            cut,
            token: Some(token),
        });
        cx.refresh_windows();
        Ok(())
    }
    pub fn read(cx: &mut App) -> Task<io::Result<Selection>> {
        let clip = cx.read_from_clipboard();
        if let Some(saved) = cx.try_global::<Selection>()
            && clip.as_ref().and_then(|c| c.metadata()) == saved.token.as_ref()
        {
            return Task::ready(Ok(saved.clone()));
        }
        let paths = clip
            .and_then(|c| c.text())
            .unwrap_or_default()
            .lines()
            .filter_map(|s| Url::parse(s).ok()?.to_file_path().ok())
            .collect();
        Task::ready(Ok(Selection {
            paths,
            cut: false,
            token: None,
        }))
    }
    pub fn consumed(selection: &Selection, cx: &mut App) -> io::Result<()> {
        if selection.cut
            && let Some(token) = selection.token.as_deref()
        {
            cancel(Some(token), cx)?;
        }
        Ok(())
    }
    pub fn cancel(token: Option<&str>, cx: &mut App) -> io::Result<()> {
        if let Some(saved) = cx.try_global::<Selection>().filter(|s| s.cut).cloned()
            && token.is_none_or(|k| saved.token.as_deref() == Some(k))
            && cx.read_from_clipboard().and_then(|c| c.metadata().cloned()) == saved.token
        {
            write(saved.paths, false, cx)?;
        }
        Ok(())
    }

    pub fn has_cut(cx: &App) -> bool {
        cx.try_global::<Selection>()
            .is_some_and(|selection| selection.cut)
    }

    pub fn is_cut(path: &Path, cx: &App) -> bool {
        cx.try_global::<Selection>().is_some_and(|selection| {
            selection.cut && selection.paths.iter().any(|saved| saved == path)
        })
    }
}
pub use platform::{cancel, consumed, has_cut, install, is_cut, read, write, write_png};
impl Selection {
    pub fn still_matches(&self, reviewed: &Self) -> bool {
        #[cfg(target_os = "linux")]
        if self.token.is_none() && self.stamp != reviewed.stamp {
            return false;
        }
        self.paths == reviewed.paths && self.cut == reviewed.cut && self.token == reviewed.token
    }
}
