//! Current location, back and forward history, and navigation effects.
mod folder_load;
use super::*;

impl FileManager {
    pub(super) fn open_link(
        &mut self,
        path: PathBuf,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revision = self.nav.load_revision;
        let name = places::folder_name(&path);
        let resolve = cx.background_executor().spawn(async move {
            let target = amplefile_core::resolve_content_path(&path)?;
            let folder = std::fs::metadata(&target)?.is_dir();
            Ok::<_, std::io::Error>((target, folder))
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = resolve.await;
            let _ = view.update_in(cx, |this, w, cx| {
                if this.nav.load_revision != revision {
                    return;
                }
                match result {
                    Ok((path, _)) if reveal => {
                        if let Some(parent) = path.parent().map(Path::to_owned) {
                            this.nav.reveal_on_load = Some(path);
                            if this.nav.path == parent && this.nav.special.is_none() {
                                this.load(w, cx);
                            } else {
                                this.go(parent, w, cx);
                            }
                        } else {
                            this.go(path, w, cx);
                        }
                    }
                    Ok((path, true)) => this.go(path, w, cx),
                    Ok((path, false)) => cx.open_with_system(&path),
                    Err(error) => {
                        this.chrome.error = Some(
                            if matches!(
                                error.kind(),
                                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                            ) || error.raw_os_error()
                                == Some(rustix::io::Errno::LOOP.raw_os_error())
                            {
                                format!("“{name}” is a broken link. What it points to isn’t there.")
                            } else {
                                format!("Couldn’t open what “{name}” points to. {error}")
                            },
                        );
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

/// The current location, navigation history and in-flight folder load.
pub(super) struct NavigationState {
    #[cfg(target_os = "macos")]
    pub(crate) volume: Option<amplefile_platform::MacVolumeBinding>,
    #[cfg(target_os = "macos")]
    pub(crate) restoring_volumes: Vec<amplefile_platform::MacVolumeBinding>,
    pub(crate) path: PathBuf,
    pub(crate) active_connected_folder: Rc<RefCell<Option<String>>>,
    pub(crate) folder: Option<ConnectedFolder>,
    pub(crate) title: String,
    pub(crate) reveal_on_load: Option<PathBuf>,
    pub(crate) back: Vec<Location>,
    pub(crate) forward: Vec<Location>,
    pub(crate) special: Option<SpecialPlace>,
    pub(crate) restoring: Option<tabs::SavedView>,
    pub(crate) load_revision: u64,
    pub(crate) loading: bool,
    pub(crate) unavailable: bool,
    pub(crate) front_tab: bool,
    pub(crate) tab_strip: Option<Entity<tabs::FolderTabStrip>>,
    pub(crate) watch: Option<folder_watch::FileWatch>,
}

impl NavigationState {
    pub(super) fn new(path: PathBuf, front_tab: bool) -> Self {
        Self {
            path,
            #[cfg(target_os = "macos")]
            volume: None,
            #[cfg(target_os = "macos")]
            restoring_volumes: Vec::new(),
            active_connected_folder: Default::default(),
            folder: None,
            title: "AmpleFile".into(),
            reveal_on_load: None,
            back: Vec::new(),
            forward: Vec::new(),
            special: None,
            restoring: None,
            load_revision: 0,
            loading: true,
            unavailable: false,
            front_tab,
            tab_strip: None,
            watch: None,
        }
    }
}

impl FileManager {
    pub(crate) fn publish_window_title(&self, window: &mut Window, cx: &Context<Self>) {
        let title = self.nav.window_title();
        window.set_window_title(title);
        self.accessibility.set_front_view(title, cx);
    }

    pub(crate) fn finish_location_load(&mut self) {
        self.nav.loading = false;
        self.chrome.boot_loading = false;
        self.chrome.boot_brand_started = None;
    }

    pub(crate) fn resolve_folder_title(&mut self, window: &mut Window, cx: &Context<Self>) {
        if self.nav.update_title() && self.nav.front_tab && !self.agent {
            self.publish_window_title(window, cx);
        }
    }

    pub(crate) fn go(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.nav.path == path && self.nav.special.is_none() {
            return;
        }
        self.nav.push_location();
        self.show_location(Location::Folder(path), window, cx);
    }
    pub(crate) fn show_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.inspector.preview = None;
        self.browser.trash.leave();
        self.search.close(window, cx);
        self.sidebar.location = None;
        self.stash_draft(cx);
        if self.nav.front_tab {
            if self.nav.special.is_some() {
                self.publish_window_title(window, cx);
            }
            self.clear_name(window, cx);
            self.focus.focus(window);
        }
        self.chrome.operation_notice = None;
        self.clear_folder_warning();
        if self.nav.special.is_some() {
            self.nav.title = self.nav.window_title().to_owned();
        }
        #[cfg(target_os = "macos")]
        if self.nav.path != path {
            // Even Back before the first inventory must use the saved disk.
            self.nav.volume = self
                .nav
                .restoring_volumes
                .iter()
                .find(|old| path.starts_with(old.root()))
                .cloned();
        }
        // A failed or slow restoration cannot carry an old Chat or
        // selection into another folder chosen by the person.
        self.nav.restoring = None;
        self.nav.reveal_on_load = self
            .nav
            .reveal_on_load
            .take()
            .filter(|item| item.parent() == Some(path.as_path()));
        self.nav.path = path;
        cx.emit(tabs::TabEvent::Navigated);
        self.nav.folder = None;
        self.browser.clear_folder();
        self.chat.reset(window, cx);
        self.refresh_composer_hint(window, cx);
        self.refresh_folder_suggestions(cx);
        self.load(window, cx);
    }
    pub(crate) fn history_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = self.nav.back_destination() {
            self.navigate_location(place, recents::Navigation::Back, window, cx);
        }
    }
    pub(crate) fn history_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = self.nav.forward_destination() {
            self.navigate_location(place, recents::Navigation::Forward, window, cx);
        }
    }
}

impl NavigationState {
    pub fn location(&self) -> Location {
        self.special
            .map_or_else(|| Location::Folder(self.path.clone()), Location::Special)
    }
    pub fn is_trash(&self) -> bool {
        self.special == Some(SpecialPlace::Trash)
    }
    pub fn place_name(&self) -> String {
        if let Some(place) = self.special {
            place.name().into()
        } else {
            self.folder
                .as_ref()
                .filter(|f| f.root == self.path)
                .map_or_else(|| places::folder_name(&self.path), |f| f.name.clone())
        }
    }
    pub(crate) fn window_title(&self) -> &str {
        match self.special {
            Some(place) if cfg!(target_os = "macos") => place.name(),
            Some(_) => "AmpleFile",
            None => &self.title,
        }
    }

    fn update_title(&mut self) -> bool {
        #[cfg(target_os = "macos")]
        let current = self.place_name();
        #[cfg(target_os = "macos")]
        let title = current.as_str();
        #[cfg(not(target_os = "macos"))]
        let title = self
            .folder
            .as_ref()
            .map_or("AmpleFile", |folder| folder.name.as_str());
        if self.title == title {
            return false;
        }
        title.clone_into(&mut self.title);
        true
    }

    pub(crate) fn push_location(&mut self) {
        self.back.push(self.location());
        self.forward.clear();
    }

    fn back_destination(&mut self) -> Option<Location> {
        let destination = self.back.pop()?;
        self.forward.push(self.location());
        Some(destination)
    }

    fn forward_destination(&mut self) -> Option<Location> {
        let destination = self.forward.pop()?;
        self.back.push(self.location());
        Some(destination)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn window_titles_distinguish_ordinary_folders_and_special_views() {
        let mut nav = NavigationState::new("/Volumes/Sample/Day One".into(), true);
        assert!(nav.update_title());
        assert_eq!(nav.window_title(), "Day One");
        assert!(!nav.update_title());
        nav.special = Some(SpecialPlace::Recents);
        assert_eq!(nav.window_title(), "Recents");
        nav.special = Some(SpecialPlace::Trash);
        assert_eq!(nav.window_title(), "Trash");
        nav.special = None;
        nav.path = "/Volumes/Sample/Day Two".into();
        assert!(nav.update_title());
        assert_eq!(nav.window_title(), "Day Two");
    }
}
