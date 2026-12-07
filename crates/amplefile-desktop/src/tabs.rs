use super::*;
use crate::appearance::rgb;
use gpui::{EventEmitter, Subscription, div, svg};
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
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-]"
            } else {
                "ctrl-pagedown"
            },
            NextTab,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-["
            } else {
                "ctrl-pageup"
            },
            PriorTab,
            None,
        ),
    ]);
}
pub enum TabEvent {
    Navigated,
    Open(PathBuf),
    OpenRecent,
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
    back: Vec<SavedPlace>,
    forward: Vec<SavedPlace>,
    #[serde(default)]
    recents: bool,
    #[serde(default)]
    view: SavedView,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SavedView {
    panel: Option<bool>,
    selected: Vec<Vec<u8>>,
    offset: [f32; 2],
    chat: Option<(String, String)>,
    query: Option<String>,
    history: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum SavedPlace {
    Folder(Vec<u8>),
    Recents { recents: bool },
}
impl SavedPlace {
    fn from_place(loc: &Location) -> Self {
        match loc {
            Location::Folder(p) => Self::Folder(p.as_os_str().as_bytes().to_vec()),
            Location::Recents => Self::Recents { recents: true },
        }
    }
    fn read(&self) -> Option<Location> {
        match self {
            Self::Folder(bytes) => {
                let p = PathBuf::from(std::ffi::OsString::from_vec(bytes.clone()));
                p.is_absolute().then_some(Location::Folder(p))
            }
            Self::Recents { recents } => recents.then_some(Location::Recents),
        }
    }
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
    fn from_view(view: &FileManager, cx: &App) -> Self {
        let history = |paths: &[Location]| {
            paths
                .iter()
                .skip(paths.len().saturating_sub(20))
                .map(SavedPlace::from_place)
                .collect()
        };
        let offset = view.scroll.0.borrow().base_handle.offset();
        let saved_view = view.restoring.clone().unwrap_or_else(|| SavedView {
            panel: Some(view.panel),
            selected: view
                .selected
                .iter()
                .map(|p| p.as_os_str().as_bytes().to_vec())
                .collect(),
            offset: [offset.x.into(), offset.y.into()],
            chat: view
                .folder
                .as_ref()
                .filter(|_| view.chat.tab == chat::PanelTab::Chat && !view.chat.id.is_empty())
                .map(|f| (f.id.clone(), view.chat.id.clone())),
            query: view
                .search
                .open
                .then(|| view.search.input.read(cx).value().to_string()),
            history: view.chat.tab == chat::PanelTab::History,
        });
        Self {
            view: saved_view,
            location: view.path.as_os_str().as_bytes().to_vec(),
            recents: view.recents,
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
    jobs: Entity<crate::file_jobs::FileJobs>,
    tabs: Vec<Tab>,
    active: usize,
    show_bar: bool,
    session: Option<PathBuf>,
    mark_ready: bool,
    #[cfg(target_os = "linux")]
    menus: Entity<gpui_component::menu::AppMenuBar>,
    state: PathBuf,
}
impl FileTabs {
    pub fn new(
        path: PathBuf,
        state: PathBuf,
        file: PathBuf,
        explicit: bool,
        mark_ready: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = Some(file);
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
        if explicit && (tabs[active].saved.recents || tabs[active].saved.path() != path) {
            tabs[active] = Tab::from(SavedTab::at(&path));
        }
        let mut view = Self {
            jobs: cx.new(|_| crate::file_jobs::FileJobs::new(state.clone())),
            tabs,
            active,
            show_bar: saved.show_bar,
            mark_ready,
            #[cfg(target_os = "linux")]
            menus: gpui_component::menu::AppMenuBar::new(window, cx),
            session,
            state,
        };
        view.activate(active, window, cx);
        view
    }
    pub fn save(&self, cx: &App) {
        let Some(file) = &self.session else { return };
        let tabs = self
            .tabs
            .iter()
            .map(|tab| {
                tab.view.as_ref().map_or_else(
                    || tab.saved.clone(),
                    |v| SavedTab::from_view(v.read(cx), cx),
                )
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
        let first = self.mark_ready && self.tabs.iter().all(|tab| tab.view.is_none());

        for (i, tab) in self.tabs.iter().enumerate() {
            if let Some(manager) = &tab.view {
                manager.update(cx, |m, cx| {
                    if m.front_tab != (i == index) {
                        m.front_tab = i == index;
                        m.watch_folder(true, window, cx);
                    }
                });
            }
        }
        self.active = index;
        let tab = &mut self.tabs[index];
        if tab.view.is_none() {
            let saved = &tab.saved;
            let paths = |saved: &[SavedPlace]| saved.iter().filter_map(SavedPlace::read).collect();
            let view = cx.new(|cx| {
                let mut manager = FileManager::new(saved.path(), self.state.clone(), window, cx);
                manager.edits.jobs = Some(self.jobs.clone());
                if first {
                    manager.ready_marker =
                        env::var_os("AMPLEFILE_BENCHMARK_READY_FILE").map(PathBuf::from);
                }
                if saved.recents {
                    manager.show_location(Location::Recents, window, cx);
                }
                manager.restoring = Some(saved.view.clone());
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
                    TabEvent::OpenRecent => this.open_recent(window, cx),
                }),
            );
            tab.view = Some(view);
        }
        let view = tab.view.as_ref().expect("active tab has a view").read(cx);
        window.set_window_title(&format!("{} — AmpleFile", view.place_name()));
        view.focus.focus(window);
        self.save(cx);
        cx.notify();
    }
    pub fn refresh_panel(&mut self, cx: &mut Context<Self>) {
        if let Some(manager) = &self.tabs[self.active].view {
            manager.update(cx, |manager, cx| {
                manager.read_sidebar_chats(true, cx);
                manager.read_saved_model(true, cx);
            });
        }
    }
    pub fn front_folder(&self, cx: &App) -> Option<ConnectedFolder> {
        self.tabs[self.active]
            .view
            .as_ref()
            .and_then(|v| v.read(cx).folder.clone())
    }
    #[cfg(target_os = "linux")]
    pub fn handed_target(
        &mut self,
        folder: PathBuf,
        selected: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = &self.tabs[self.active].view {
            view.update(cx, |v, cx| {
                v.reveal_on_load = selected;
                if v.path == folder && !v.recents {
                    v.load(w, cx)
                } else {
                    v.go(folder, w, cx)
                }
            });
        }
    }
    pub fn handed(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = &self.tabs[self.active].view {
            view.update(cx, |v, cx| v.go(path, w, cx));
        }
    }
    fn open_recent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() >= 64 {
            return;
        }
        let mut saved = SavedTab::at(&self.tabs[self.active].path(cx));
        saved.recents = true;
        self.tabs.push(Tab::from(saved));
        self.activate(self.tabs.len() - 1, window, cx)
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
            self.save(cx);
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
                if this.tabs[this.active]
                    .view
                    .as_ref()
                    .is_some_and(|v| v.read(cx).recents)
                {
                    this.open_recent(w, cx)
                } else {
                    this.open(this.tabs[this.active].path(cx), w, cx)
                }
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
        #[cfg(target_os = "linux")]
        {
            use gpui::Styled;
            let badge = div()
                .w(px(20.))
                .h(px(14.))
                .ml(px(4.))
                .mr(px(6.))
                .rounded(px(3.))
                .bg(rgb(0xeec165))
                .flex()
                .justify_end()
                .items_end()
                .pr(px(2.))
                .pb(px(2.))
                .child(div().size(px(5.)).rounded_full().bg(rgb(0x376ec5)));
            body = body.child(
                gpui_component::TitleBar::new()
                    .bg(rgb(0x23292a))
                    .text_color(rgb(0xebeded))
                    .child(badge)
                    .child(self.menus.clone()),
            );
        }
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
                                .child(
                                    if tab
                                        .view
                                        .as_ref()
                                        .map_or(tab.saved.recents, |v| v.read(cx).recents)
                                    {
                                        "Recents".into()
                                    } else {
                                        places::folder_name(&tab.path(cx))
                                    },
                                )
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
                            if this.tabs[this.active]
                                .view
                                .as_ref()
                                .is_some_and(|v| v.read(cx).recents)
                            {
                                this.open_recent(w, cx)
                            } else {
                                this.open(this.tabs[this.active].path(cx), w, cx)
                            }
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
        .child(self.jobs.clone())
    }
}

impl FileManager {
    pub fn restore_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.restoring.take() else {
            return;
        };
        let wanted: BTreeSet<_> = saved
            .selected
            .into_iter()
            .map(|b| PathBuf::from(std::ffi::OsString::from_vec(b)))
            .collect();
        self.selected = self
            .entries
            .iter()
            .filter(|f| wanted.contains(&f.path))
            .map(|f| f.path.clone())
            .collect();
        self.cursor = self
            .entries
            .iter()
            .position(|f| self.selected.contains(&f.path));
        self.anchor = self.cursor;
        self.refresh_item_info(cx);
        if let Some(panel) = saved.panel {
            self.panel = panel;
        }
        if saved.offset.iter().all(|n| n.is_finite()) && saved.offset != [0., 0.] {
            self.scroll
                .0
                .borrow()
                .base_handle
                .set_offset(gpui::point(px(saved.offset[0]), px(saved.offset[1])));
        }
        if let Some((id, chat)) = saved.chat
            && self.folder.as_ref().is_some_and(|f| f.id == id)
        {
            self.open_chat(chat, w, cx);
        } else if saved.history && self.folder.is_some() {
            self.show_history(cx);
        }
        if let Some(q) = saved.query
            && !self.recents
        {
            self.search.open = true;
            self.search.input.update(cx, |s, cx| s.set_value(q, w, cx));
            self.search_files(false, cx);
        }
    }
}
