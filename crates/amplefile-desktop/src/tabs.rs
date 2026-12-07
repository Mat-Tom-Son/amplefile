use super::*;
use gpui::{EventEmitter, Subscription, div, rgb, svg};
use serde::{Deserialize, Serialize};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

actions!(
    folder_tabs,
    [NewTab, CloseTab, NextTab, PriorTab, ToggleTabBar]
);
pub fn bind(cx: &mut App) {
    let cmd = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.bind_keys([
        KeyBinding::new(&format!("{cmd}-t"), NewTab, None),
        KeyBinding::new(&format!("{cmd}-w"), CloseTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PriorTab, None),
    ]);
}
pub enum TabEvent {
    Navigated,
    Open(PathBuf),
}
impl EventEmitter<TabEvent> for FileManager {}

#[derive(Default, Serialize, Deserialize)]
struct SavedTabs {
    version: u8,
    active: usize,
    show_bar: bool,
    tabs: Vec<SavedTab>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct SavedTab {
    location: Vec<u8>,
    back: Vec<Vec<u8>>,
    forward: Vec<Vec<u8>>,
}
impl SavedTab {
    fn at(path: &std::path::Path) -> Self {
        Self {
            location: path.as_os_str().as_bytes().to_vec(),
            ..Default::default()
        }
    }
    fn path(&self) -> PathBuf {
        PathBuf::from(std::ffi::OsString::from_vec(self.location.clone()))
    }
    fn from_view(view: &FileManager) -> Self {
        let history = |paths: &[PathBuf]| {
            paths
                .iter()
                .skip(paths.len().saturating_sub(20))
                .map(|p| p.as_os_str().as_bytes().to_vec())
                .collect()
        };
        Self {
            location: view.path.as_os_str().as_bytes().to_vec(),
            back: history(&view.direction),
            forward: history(&view.forward),
        }
    }
}
struct Tab {
    saved: SavedTab,
    view: Option<Entity<FileManager>>,
    _events: Option<Subscription>,
}
impl Tab {
    fn from(saved: SavedTab) -> Self {
        Self {
            saved,
            view: None,
            _events: None,
        }
    }
    fn path(&self, cx: &App) -> PathBuf {
        self.view
            .as_ref()
            .map_or_else(|| self.saved.path(), |v| v.read(cx).path.clone())
    }
}
pub struct FileTabs {
    tabs: Vec<Tab>,
    active: usize,
    show_bar: bool,
    session: Option<PathBuf>,
    state: PathBuf,
}
impl FileTabs {
    pub fn new(
        path: PathBuf,
        state: PathBuf,
        session: bool,
        explicit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = session.then(|| state.join("native-window/tabs.json"));
        let saved = session
            .as_ref()
            .and_then(|p| {
                crate::preferences::read::<SavedTabs>(p)
                    .map_err(|e| eprintln!("Could not restore folder tabs: {e}"))
                    .ok()
                    .flatten()
            })
            .filter(|s| s.version == 1)
            .unwrap_or_default();
        let mut tabs: Vec<_> = saved
            .tabs
            .into_iter()
            .take(64)
            .filter(|t| t.path().is_absolute())
            .map(Tab::from)
            .collect();
        if tabs.is_empty() {
            tabs.push(Tab::from(SavedTab::at(&path)))
        }
        let active = saved.active.min(tabs.len() - 1);
        if explicit && tabs[active].saved.path() != path {
            tabs[active] = Tab::from(SavedTab::at(&path));
        }
        let mut view = Self {
            tabs,
            active,
            show_bar: saved.show_bar,
            session,
            state,
        };
        view.activate(active, window, cx);
        view
    }
    fn save(&self, cx: &App) {
        let Some(file) = &self.session else { return };
        let tabs = self
            .tabs
            .iter()
            .map(|tab| {
                tab.view
                    .as_ref()
                    .map_or_else(|| tab.saved.clone(), |v| SavedTab::from_view(v.read(cx)))
            })
            .collect();
        let saved = SavedTabs {
            version: 1,
            active: self.active,
            show_bar: self.show_bar,
            tabs,
        };
        if let Err(e) = crate::preferences::write(file, &saved) {
            eprintln!("Could not save folder tabs: {e}");
        }
    }
    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let first = self.session.is_some() && self.tabs.iter().all(|tab| tab.view.is_none());
        let changed = self.active != index;
        self.active = index;
        let tab = &mut self.tabs[index];
        if tab.view.is_none() {
            let saved = &tab.saved;
            let paths = |bytes: &[Vec<u8>]| {
                bytes
                    .iter()
                    .map(|s| PathBuf::from(std::ffi::OsString::from_vec(s.clone())))
                    .filter(|p| p.is_absolute())
                    .collect()
            };
            let view = cx.new(|cx| {
                let mut manager = FileManager::new(saved.path(), self.state.clone(), window, cx);
                if first {
                    manager.ready_marker =
                        env::var_os("AMPLEFILE_BENCHMARK_READY_FILE").map(PathBuf::from);
                }
                manager.direction = paths(&saved.back);
                manager.forward = paths(&saved.forward);
                manager
            });
            tab._events = Some(
                cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                    TabEvent::Navigated => {
                        this.save(cx);
                        cx.notify()
                    }
                    TabEvent::Open(path) => this.open(path.clone(), window, cx),
                }),
            );
            tab.view = Some(view);
        }
        let view = tab.view.as_ref().expect("active tab has a view").read(cx);
        if changed {
            window.set_window_title(&format!("{} — AmpleFile", places::folder_name(&view.path)));
        }
        view.focus.focus(window);
        self.save(cx);
        cx.notify();
    }
    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() >= 64 {
            return;
        }
        self.tabs.push(Tab::from(SavedTab::at(&path)));
        self.activate(self.tabs.len() - 1, window, cx)
    }
    fn close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() == 1 {
            window.remove_window();
            return;
        }
        self.tabs.remove(index);
        let next = if index < self.active {
            self.active - 1
        } else {
            self.active.min(self.tabs.len() - 1)
        };
        self.activate(next, window, cx)
    }
}
impl Render for FileTabs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &NewTab, w, cx| {
                this.open(this.tabs[this.active].path(cx), w, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTab, w, cx| this.close(this.active, w, cx)))
            .on_action(cx.listener(|this, _: &NextTab, w, cx| {
                this.activate((this.active + 1) % this.tabs.len(), w, cx)
            }))
            .on_action(cx.listener(|this, _: &PriorTab, w, cx| {
                this.activate((this.active + this.tabs.len() - 1) % this.tabs.len(), w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleTabBar, _, cx| {
                this.show_bar = !this.show_bar;
                this.save(cx);
                cx.notify()
            }));
        if self.show_bar || self.tabs.len() > 1 {
            let mut strip = div()
                .id("folder-tab-strip")
                .flex()
                .items_center()
                .gap(px(4.))
                .overflow_x_scroll()
                .px(px(8.))
                .h(px(35.))
                .bg(rgb(0x242428))
                .text_size(px(12.))
                .text_color(rgb(0xf0f0f2))
                .flex_shrink_0();
            for (i, tab) in self.tabs.iter().enumerate() {
                strip = strip.child(
                    div()
                        .flex()
                        .items_center()
                        .min_w(px(85.))
                        .max_w(px(205.))
                        .flex_1()
                        .h(px(26.))
                        .rounded_md()
                        .when(i == self.active, |d| d.bg(rgb(0x45454b)))
                        .child(
                            div()
                                .id(("activate-tab", i))
                                .flex_1()
                                .min_w_0()
                                .pl(px(9.))
                                .truncate()
                                .cursor_pointer()
                                .child(places::folder_name(&tab.path(cx)))
                                .on_click(
                                    cx.listener(move |this, _, w, cx| this.activate(i, w, cx)),
                                ),
                        )
                        .child(
                            div()
                                .id(("close-tab", i))
                                .flex()
                                .justify_center()
                                .items_center()
                                .size(px(22.))
                                .rounded_full()
                                .cursor_pointer()
                                .hover(|d| d.bg(rgb(0x55555c)))
                                .child(svg().path("close").size(px(12.)))
                                .on_click(cx.listener(move |this, _, w, cx| this.close(i, w, cx))),
                        ),
                );
            }
            body = body.child(
                strip.child(
                    div()
                        .id("add-tab")
                        .cursor_pointer()
                        .px(px(6.))
                        .child(svg().path("plus").size(px(15.)))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.open(this.tabs[this.active].path(cx), w, cx)
                        })),
                ),
            );
        }
        body.child(
            div().flex_1().min_h_0().child(
                self.tabs[self.active]
                    .view
                    .as_ref()
                    .expect("active tab")
                    .clone(),
            ),
        )
    }
}
