use super::FileManager;
use amplefile_platform::linux_file_manager::open_with::{self, Application};
use gpui::{
    App, Context, Image, ImageFormat, PathPromptOptions, Render, WeakEntity, Window, div, img,
    prelude::*, px,
};
use gpui_component::menu::{PopupMenu, PopupMenuItem};
use std::{
    fs::OpenOptions,
    io,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) fn submenu(
    menu: PopupMenu,
    view: WeakEntity<FileManager>,
    target: PathBuf,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(paths) = view.upgrade().map(|view| {
        let this = view.read(cx);
        if this.selected.contains(&target) {
            let mut files: Vec<_> = this
                .selected
                .iter()
                .filter(|p| p.is_file())
                .cloned()
                .collect();
            files.sort();
            files
        } else {
            vec![target.clone()]
        }
    }) else {
        return menu;
    };
    let apps = open_with::applications(&target);
    menu.submenu("Open With", w, cx, move |mut menu, _, cx| {
        if apps.is_empty() {
            menu = menu.item(PopupMenuItem::new("No Apps for This Type").disabled(true));
        }
        let start = Instant::now();
        for app in &apps {
            let label = app.label.clone();
            let icon = app
                .icon
                .clone()
                .map(|path| cx.new(|cx| MenuIcon::new(path, start, cx)));
            let item = if let Some(icon) = icon {
                PopupMenuItem::element(move |_, _| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon.clone())
                        .child(label.clone())
                })
            } else {
                PopupMenuItem::new(label)
            };
            let app = app.clone();
            let paths = paths.clone();
            let view = view.clone();
            menu = menu.item(item.on_click(move |_, _, cx| {
                let app = app.clone();
                let paths = paths.clone();
                launch(&view, Some(app), None, paths, cx);
            }));
        }
        let paths = paths.clone();
        let view = view.clone();
        menu.separator().item(
            PopupMenuItem::new("Other Application…").on_click(move |_, w, cx| {
                let paths = paths.clone();
                let view = view.clone();
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Choose an App".into()),
                });
                w.spawn(cx, async move |cx| match picker.await {
                    Ok(Ok(Some(picked))) => {
                        if let Some(path) = picked.into_iter().next() {
                            let _ = cx.update(|_, cx| launch(&view, None, Some(path), paths, cx));
                        }
                    }
                    Ok(Err(error)) => {
                        let _ = cx.update(|_, cx| show_error(&view, error.to_string(), cx));
                    }
                    _ => {}
                })
                .detach();
            }),
        )
    })
}

fn launch(
    view: &WeakEntity<FileManager>,
    app: Option<Application>,
    picked: Option<PathBuf>,
    files: Vec<PathBuf>,
    cx: &mut App,
) {
    let Some(view) = view.upgrade() else { return };
    view.update(cx, |_, cx| {
        let run = cx.background_executor().spawn(async move {
            if let Some(app) = app {
                open_with::launch(&app, &files)
            } else if let Some(path) = picked {
                open_with::launch_picked(&path, &files)
            } else {
                Ok(())
            }
        });
        cx.spawn(async move |view, cx| {
            if let Err(error) = run.await {
                let _ = cx.update(|cx| show_error(&view, error.to_string(), cx));
            }
        })
        .detach();
    });
}

fn show_error(view: &WeakEntity<FileManager>, error: String, cx: &mut App) {
    let _ = view.update(cx, |this, cx| {
        this.error = Some(error);
        cx.notify();
    });
}

struct MenuIcon(Option<Arc<Image>>);

impl MenuIcon {
    fn new(path: PathBuf, start: Instant, cx: &mut Context<Self>) -> Self {
        let render = cx
            .background_executor()
            .spawn(async move { read_icon(&path) });
        cx.spawn(async move |view, cx| {
            if let Ok(image) = render.await
                && start.elapsed() <= Duration::from_millis(400)
            {
                let _ = view.update(cx, |this, cx| {
                    this.0 = Some(image);
                    cx.notify();
                });
            }
        })
        .detach();
        Self(None)
    }
}

impl Render for MenuIcon {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size(px(16.))
            .when_some(self.0.clone(), |row, pic| row.child(img(pic).size_full()))
    }
}

fn read_icon(path: &Path) -> io::Result<Arc<Image>> {
    const LIMIT: usize = 512 * 1024;
    let mut bytes = Vec::new();
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Choose a regular application icon."));
    }
    file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(io::Error::other("The application icon is too large."));
    }
    if path.extension().is_some_and(|ext| ext == "svg") {
        let png = super::preview::svg_thumbnail(&bytes, 32)?;
        Ok(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
    } else {
        super::preview::raster_thumbnail(bytes, 32)
    }
}
