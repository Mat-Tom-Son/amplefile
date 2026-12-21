//! The file window coordinates its domain owners and GPUI subscriptions.
use super::*;

pub(crate) struct FileManager {
    pub(crate) accessibility: accessibility::Accessibility,
    pub(crate) agent: bool,
    pub(crate) state: PathBuf,
    pub(crate) window: gpui::AnyWindowHandle,
    pub(crate) focus: FocusHandle,
    pub(crate) chat: ChatPanel,
    pub(crate) search: search::FileSearch,
    pub(crate) nav: navigation::NavigationState,
    pub(crate) browser: file_list::FileBrowser,
    pub(crate) sidebar: sidebar::SidebarState,
    pub(crate) inspector: views::InspectorState,
    pub(crate) chrome: window_chrome::WindowChrome,
}

impl Focusable for FileManager {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FileManager {
    pub(crate) fn new(
        path: PathBuf,
        state: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::surface(path, state, false, window, cx)
    }
    pub(crate) fn surface(
        path: PathBuf,
        state: PathBuf,
        agent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        cx.on_focus(&focus, window, |_, _, cx| cx.notify()).detach();
        cx.on_blur(&focus, window, |_, _, cx| cx.notify()).detach();
        let mut view = Self {
            nav: navigation::NavigationState::new(path, !agent),
            browser: file_list::FileBrowser::new(window, cx),
            sidebar: sidebar::SidebarState::new(&state),
            inspector: views::InspectorState::new(&state, cx),
            chrome: window_chrome::WindowChrome::new(&state, window, cx),
            accessibility: accessibility::Accessibility::new(window, cx),
            agent,
            state,
            window: window.window_handle(),
            focus,
            chat: ChatPanel::new(agent, window, cx),
            search: search::FileSearch::new(window, cx),
        };
        folder_setup::observe(cx);
        customize::observe(window, cx);
        view.read_worker_setup(cx);
        trash::observe(window, cx);
        smart_search::observe(cx);
        sidebar_chats::observe_reply_status(&mut view, cx);
        if !agent {
            #[cfg(target_os = "macos")]
            view.accessibility.observe_covered_window(window, cx);
            view.observe_sidebar(cx);
            drives::DriveInventory::observe(cx);
            let host_state = view.state.clone();
            cx.background_executor()
                .spawn(async move {
                    if let Err(e) = amplefile_host::HostClient::launch(&host_state) {
                        eprintln!("Could not start the AmpleFile Engine: {e}");
                    }
                })
                .detach();
            view.observe_chat_sidebar(window, cx);
            cx.observe_window_activation(window, |view, w, cx| {
                view.chat_window_activation(w, cx);
                if !w.is_window_active() {
                    view.finish_rectangle(cx);
                }
                if w.is_window_active() {
                    if view.nav.front_tab && view.nav.is_trash() {
                        view.read_trash(w, cx);
                    }
                    view.advance_tour_for_location(w, cx);
                    if view.chrome.tour.step == Some(tour::Step::Model) {
                        view.read_tour_apps(cx);
                    }
                    cx.notify();
                }
            })
            .detach();
        }
        if agent {
            view.accessibility.set_front_view("AmpleFile Agent", cx);
            cx.observe_window_activation(window, |view, w, cx| {
                if w.is_window_active() {
                    view.refresh_agent_history_day(cx);
                }
            })
            .detach();
            view.observe_agent_history_day(cx);
            view.load_agent(window, cx);
        }
        view
    }

    pub(crate) fn set_front_tab(
        &mut self,
        front: bool,
        show_hidden: bool,
        chats_filter: sidebar_chats::Filter,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.front_tab == front {
            return;
        }
        self.nav.front_tab = front;
        self.chat_window_activation(window, cx);
        if !front {
            self.finish_rectangle(cx);
            self.search.cancel_worker_search();
            self.cancel_size_walk();
            self.browser.close_menus();
            self.inspector.folder_panel.suggestion_read = None;
        } else if self.inspector.visible && self.chat.tab == chat::PanelTab::Info {
            self.refresh_item_info(cx);
        }
        self.watch_folder(true, window, cx);
        if front {
            self.set_sidebar_chats_filter(chats_filter, cx);
            if self.browser.hidden != show_hidden {
                self.browser.hidden = show_hidden;
                self.load(window, cx);
            } else if self.nav.is_trash() {
                self.read_trash(window, cx);
            }
        }
    }
}
