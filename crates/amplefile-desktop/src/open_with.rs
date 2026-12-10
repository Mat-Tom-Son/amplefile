use super::{FileManager, OperationNotice};
use crate::menus::{PopupMenu, PopupMenuItem};
use amplefile_desktop::ui::tokens::ICON;
use amplefile_platform::linux_file_manager::open_with::{self, Application};
use gpui::{
    App, Context, Image, ImageFormat, PathPromptOptions, Render, WeakEntity, Window, div, img,
    prelude::*,
};
use std::{
    fs::OpenOptions,
    io,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

mod cache;

/// The released Linux window opens a separate chooser from this command.
/// Starting on activation leaves the file row menu independent of XDG I/O.
pub(super) fn item(view: WeakEntity<FileManager>, target: PathBuf) -> PopupMenuItem {
    PopupMenuItem::new("Open With").on_click(move |_, w, cx| {
        let view = view.clone();
        let target = target.clone();
        let position = w.mouse_position();
        w.defer(cx, move |w, cx| {
            let _ = view.update(cx, |this, cx| {
                let focus = this.focus.clone();
                let loading = PopupMenu::build(w, cx, |menu, _, _| {
                    menu.named("Open With")
                        .returning_to(focus)
                        .label("Loading…")
                });
                let loading_view = loading.downgrade();
                this.browser
                    .item_menu
                    .show(position, loading, w, cx, |view| &mut view.browser.item_menu);
                let file = target.clone();
                let lookup = cx
                    .background_executor()
                    .spawn(async move { cache::applications(&file) });
                this.browser.item_menu.pending = Some(cx.spawn_in(w, async move |view, cx| {
                    let apps = lookup.await;
                    let _ = view.update_in(cx, |this, w, cx| {
                        if !this.nav.front_tab || !this.browser.item_menu.showing(&loading_view) {
                            return;
                        }
                        let focus = this.focus.clone();
                        let menu = PopupMenu::build(w, cx, |menu, _, cx| {
                            choices(
                                menu.named("Open With").returning_to(focus),
                                view.clone(),
                                target.clone(),
                                &apps,
                                cx,
                            )
                        });
                        this.browser
                            .item_menu
                            .show(position, menu, w, cx, |view| &mut view.browser.item_menu);
                    });
                }));
            });
        });
    })
}

fn choices(
    mut menu: PopupMenu,
    view: WeakEntity<FileManager>,
    target: PathBuf,
    apps: &[Application],
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    if apps.is_empty() {
        menu = menu.entry(PopupMenuItem::new("No Apps for This Type").disabled(true));
    }
    let start = Instant::now();
    for app in apps {
        let label = app.label.clone();
        let icon = app
            .icon
            .clone()
            .map(|path| cx.new(|cx| MenuIcon::new(path, start, cx)));
        let item = PopupMenuItem::new(label.clone()).when_some(icon, |item, icon| {
            item.content(move |_, _| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon.clone())
                    .child(label.clone())
            })
        });
        let app = app.clone();
        let target = target.clone();
        let view = view.clone();
        menu = menu.entry(item.on_click(move |_, _, cx| {
            launch(&view, Choice::Associated(app.clone()), target.clone(), cx);
        }));
    }
    menu.separator().entry(
        PopupMenuItem::new("Other Application…").on_click(move |_, w, cx| {
            let target = target.clone();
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
                        let _ = cx.update(|_, cx| launch(&view, Choice::Picked(path), target, cx));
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
}

enum Choice {
    Associated(Application),
    Picked(PathBuf),
}

fn launch(view: &WeakEntity<FileManager>, choice: Choice, file: PathBuf, cx: &mut App) {
    let Some(view) = view.upgrade() else { return };
    view.update(cx, |_, cx| {
        let run = cx.background_executor().spawn(async move {
            match choice {
                Choice::Associated(app) => open_with::launch(&app, &file),
                Choice::Picked(path) => open_with::launch_picked(&path, &file),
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
        this.chrome.operation_notice = Some(OperationNotice::Error(error));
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
            .size(ICON)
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
