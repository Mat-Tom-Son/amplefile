use super::*;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpecialPlace {
    Recents,
    Trash,
}
impl SpecialPlace {
    pub fn name(self) -> &'static str {
        match self {
            Self::Recents => "Recents",
            Self::Trash => "Trash",
        }
    }
}
#[derive(Clone, PartialEq)]
pub enum Location {
    Folder(PathBuf),
    Special(SpecialPlace),
}
#[derive(Clone, Copy)]
pub(super) enum Navigation {
    Push,
    Back,
    Forward,
}

fn navigation_slide(
    from: &Location,
    to: &Location,
    same_place: bool,
    mode: Navigation,
) -> Option<motion::FolderSlide> {
    use motion::FolderSlide;
    if from == to {
        return None;
    }
    match (from, to, mode) {
        (Location::Special(SpecialPlace::Recents), Location::Folder(_), _)
        | (_, Location::Special(SpecialPlace::Recents), _) => Some(FolderSlide::Settle),
        (_, Location::Special(_), _) => None,
        (Location::Special(_), Location::Folder(_), _) => Some(FolderSlide::InPlace),
        (_, _, Navigation::Back) => Some(FolderSlide::Left),
        (_, _, Navigation::Forward) => Some(FolderSlide::Right),
        (Location::Folder(from), Location::Folder(to), Navigation::Push) => {
            FolderSlide::between(from, to, same_place)
        }
    }
}

fn containing_place<'a>(
    path: &Path,
    roots: impl Iterator<Item = (&'a Path, bool)>,
) -> Option<(&'a Path, bool)> {
    roots
        .filter(|(root, _)| path.starts_with(root))
        .max_by_key(|(root, connected)| (root.components().count(), *connected))
}

fn panel_visibility_for_navigation(
    from: &Location,
    to: &Location,
    visible: bool,
    panel_before_special: Option<bool>,
) -> (bool, Option<bool>) {
    match to {
        Location::Special(_) => {
            let saved = if matches!(from, Location::Folder(_)) && panel_before_special.is_none() {
                Some(visible)
            } else {
                panel_before_special
            };
            (false, saved)
        }
        Location::Folder(_) => {
            if matches!(from, Location::Special(_))
                && let Some(was_visible) = panel_before_special
            {
                (was_visible, None)
            } else {
                (visible, panel_before_special)
            }
        }
    }
}

impl FileManager {
    pub(super) fn recent_location(&self, file: &Path) -> String {
        let Some(parent) = file.parent() else {
            return String::new();
        };
        let connected = self
            .sidebar
            .folders
            .iter()
            .filter(|folder| parent.starts_with(&folder.root))
            .max_by_key(|folder| folder.root.components().count())
            .map(|folder| folder.name.as_str());
        let place = connected.or_else(|| {
            self.sidebar
                .standard
                .iter()
                .filter(|(path, _, _)| parent.starts_with(path))
                .max_by_key(|(path, _, _)| path.components().count())
                .map(|(_, name, _)| name.as_str())
        });
        place.map_or_else(|| parent.display().to_string(), str::to_owned)
    }

    pub fn go_recent(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.go_special(SpecialPlace::Recents, w, cx)
    }
    pub fn go_special(&mut self, place: SpecialPlace, w: &mut Window, cx: &mut Context<Self>) {
        if self.nav.special == Some(place) {
            self.load(w, cx);
            return;
        }
        self.nav.push_location();
        self.show_location(Location::Special(place), w, cx)
    }
    pub(super) fn show_location(
        &mut self,
        place: Location,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate_location(place, Navigation::Push, w, cx);
    }

    pub(super) fn navigate_location(
        &mut self,
        place: Location,
        mode: Navigation,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self.nav.location();
        let same_place = match (&from, &place) {
            (Location::Folder(from), Location::Folder(to)) => {
                let key = |path: &Path| {
                    let connected = self
                        .sidebar
                        .folders
                        .iter()
                        .map(|folder| (folder.root.as_path(), true));
                    let standard = self
                        .sidebar
                        .standard
                        .iter()
                        .map(|(root, _, _)| root.as_path())
                        .chain(Self::added_places(cx).map(PathBuf::as_path))
                        .chain(drives::DriveInventory::mount_roots(cx))
                        .map(|root| (root, false));
                    containing_place(path, connected.chain(standard))
                };
                key(from) == key(to)
            }
            _ => false,
        };
        self.browser.slide =
            navigation_slide(&from, &place, same_place, mode).map(|direction| (direction, None));
        let (next_visible, next_saved) = panel_visibility_for_navigation(
            &from,
            &place,
            self.inspector.visible,
            self.inspector.panel_before_special,
        );
        self.inspector.visible = next_visible;
        self.inspector.panel_before_special = next_saved;
        let path = match place {
            Location::Folder(path) => {
                self.nav.special = None;
                path
            }
            Location::Special(place) => {
                self.cancel_size_walk();
                self.nav.special = Some(place);
                self.browser.sort = Sort::Modified;
                self.browser.descending = true;
                self.browser.mode = ViewMode::List;
                self.nav.path.clone()
            }
        };
        self.show_path(path, w, cx)
    }
    pub fn read_recent(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.nav.load_revision += 1;
        let ticket = self.nav.load_revision;
        let state = self.state.clone();
        let standard = self
            .sidebar
            .standard
            .iter()
            .filter(|(_, _, kind)| matches!(*kind, "desktop" | "documents" | "downloads"))
            .map(|(p, _, _)| p.clone())
            .collect::<Vec<_>>();
        self.nav.loading = true;
        self.chrome.error = None;
        let (sort, descending) = (self.browser.sort, self.browser.descending);
        let work = cx.background_executor().spawn(async move {
            let registry = amplefile_core::Registry::load(&state)?;
            let mut entries = amplefile_core::list_recents(&state, &standard)?;
            sort.apply(&mut entries, descending);
            Ok::<_, std::io::Error>((
                file_list::Listing::new(entries),
                registry.folders().to_vec(),
            ))
        });
        cx.spawn_in(w, async move |this, w| {
            let result = work.await;
            let _ = this.update_in(w, |this, w, cx| {
                if this.nav.special != Some(SpecialPlace::Recents)
                    || this.nav.load_revision != ticket
                {
                    return;
                }
                this.finish_location_load();
                match result {
                    Ok((entries, folders)) => {
                        let search_changed = this.search.has_query
                            && !same_recent_rows(&this.browser.entries, &entries);
                        this.browser.icons.clear();
                        this.browser.entries = entries;
                        this.replace_folders(folders, cx);
                        this.browser
                            .selected
                            .retain(|path| this.browser.entries.index(path).is_some());
                        this.browser.cursor = this.browser.first_selected_row();
                        if search_changed {
                            this.search_files(false, cx);
                        }
                    }
                    Err(e) => {
                        let search_changed =
                            this.search.has_query && !this.browser.entries.is_empty();
                        this.browser.entries.clear();
                        this.chrome.error = Some(e.to_string());
                        if search_changed {
                            this.search_files(false, cx);
                        }
                    }
                }
                this.restore_tab(w, cx);
                this.advance_tour_for_location(w, cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}

fn same_recent_rows(before: &[FileEntry], after: &[FileEntry]) -> bool {
    // Recents search displays name and containing folder in listing order.
    before.len() == after.len()
        && before
            .iter()
            .zip(after)
            .all(|(a, b)| a.path == b.path && a.name == b.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use motion::FolderSlide;

    #[test]
    fn navigation_uses_place_keys_and_settles_in_place_when_leaving_special_places() {
        let folder = |path: &str| Location::Folder(path.into());
        let home = folder("/home");
        let documents = folder("/home/Documents");
        let child = folder("/home/Documents/Child");
        let sibling = folder("/home/Documents/Sibling");
        let roots = [
            (Path::new("/home"), true),
            (Path::new("/home/Documents"), true),
            (Path::new("/home/Documents"), false),
            (Path::new("/home/Documents/Projects"), false),
        ];
        for (path, expected) in [
            ("/home/Documents/Child", roots[1]),
            ("/home/Documents-Old", roots[0]),
            ("/home/Documents/Projects/Drafts", roots[3]),
        ] {
            assert_eq!(
                containing_place(Path::new(path), roots.into_iter()),
                Some(expected)
            );
        }

        for (from, to, same_place, history, expected) in [
            (
                &home,
                &documents,
                false,
                Navigation::Push,
                Some(FolderSlide::InPlace),
            ),
            (
                &documents,
                &home,
                false,
                Navigation::Push,
                Some(FolderSlide::InPlace),
            ),
            (
                &documents,
                &child,
                true,
                Navigation::Push,
                Some(FolderSlide::Right),
            ),
            (
                &child,
                &documents,
                true,
                Navigation::Push,
                Some(FolderSlide::Left),
            ),
            (
                &child,
                &sibling,
                true,
                Navigation::Push,
                Some(FolderSlide::InPlace),
            ),
            (&child, &child, true, Navigation::Push, None),
            (
                &documents,
                &home,
                false,
                Navigation::Back,
                Some(FolderSlide::Left),
            ),
            (
                &home,
                &documents,
                false,
                Navigation::Forward,
                Some(FolderSlide::Right),
            ),
        ] {
            assert_eq!(navigation_slide(from, to, same_place, history), expected);
        }
        for mode in [Navigation::Push, Navigation::Back, Navigation::Forward] {
            for special in [SpecialPlace::Recents, SpecialPlace::Trash] {
                assert_eq!(
                    navigation_slide(&Location::Special(special), &documents, false, mode),
                    Some(if special == SpecialPlace::Recents {
                        FolderSlide::Settle
                    } else {
                        FolderSlide::InPlace
                    })
                );
            }
        }
    }

    #[test]
    fn right_panel_collapses_on_recents_and_trash_and_restores_on_folders() {
        let folder = Location::Folder(PathBuf::from("/home/u/Downloads"));
        let recents = Location::Special(SpecialPlace::Recents);
        let trash = Location::Special(SpecialPlace::Trash);

        // Open panel collapses when entering Recents, stays collapsed switching to Trash,
        // and restores when returning to a regular folder.
        let (vis, saved) = panel_visibility_for_navigation(&folder, &recents, true, None);
        assert_eq!((vis, saved), (false, Some(true)));
        let (vis, saved) = panel_visibility_for_navigation(&recents, &trash, vis, saved);
        assert_eq!((vis, saved), (false, Some(true)));
        let (vis, saved) = panel_visibility_for_navigation(&trash, &folder, vis, saved);
        assert_eq!((vis, saved), (true, None));

        // Manually hidden panel stays hidden after visiting Recents and returning to a folder.
        let (vis, saved) = panel_visibility_for_navigation(&folder, &recents, false, None);
        assert_eq!((vis, saved), (false, Some(false)));
        let (vis, saved) = panel_visibility_for_navigation(&recents, &folder, vis, saved);
        assert_eq!((vis, saved), (false, None));
    }
}
