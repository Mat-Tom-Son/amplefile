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
impl FileManager {
    pub(super) fn recent_location(&self, file: &Path) -> String {
        let Some(parent) = file.parent() else {
            return String::new();
        };
        let connected = self
            .folders
            .iter()
            .filter(|folder| parent.starts_with(&folder.root))
            .max_by_key(|folder| folder.root.components().count())
            .map(|folder| (folder.root.as_path(), folder.name.as_str()));
        let place = connected.or_else(|| {
            self.standard
                .iter()
                .filter(|(path, _, _)| parent.starts_with(path))
                .max_by_key(|(path, _, _)| path.components().count())
                .map(|(path, name, _)| (path.as_path(), name.as_str()))
        });
        let Some((root, name)) = place else {
            return parent.display().to_string();
        };
        let mut label = name.to_owned();
        if let Ok(path) = parent.strip_prefix(root) {
            for part in path.iter() {
                label.push_str(" › ");
                label.push_str(&part.to_string_lossy());
            }
        }
        label
    }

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
    pub fn go_recent(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.go_special(SpecialPlace::Recents, w, cx)
    }
    pub fn go_special(&mut self, place: SpecialPlace, w: &mut Window, cx: &mut Context<Self>) {
        if self.special == Some(place) {
            self.load(w, cx);
            return;
        }
        self.direction.push(self.location());
        self.forward.clear();
        self.show_location(Location::Special(place), w, cx)
    }
    pub fn show_location(&mut self, place: Location, w: &mut Window, cx: &mut Context<Self>) {
        self.folder_slide = match &place {
            Location::Folder(path) if self.special.is_none() => {
                crate::motion::FolderSlide::between(&self.path, path)
                    .map(|direction| (direction, None))
            }
            _ => None,
        };
        let path = match place {
            Location::Folder(path) => {
                self.special = None;
                path
            }
            Location::Special(place) => {
                self.special = Some(place);
                self.sort = Sort::Modified;
                self.descending = true;
                self.mode = ViewMode::List;
                self.path.clone()
            }
        };
        self.show_path(path, w, cx)
    }
    pub fn read_recent(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.revision += 1;
        let ticket = self.revision;
        let state = self.state.clone();
        let standard = self
            .standard
            .iter()
            .filter(|(_, _, kind)| matches!(*kind, "desktop" | "documents" | "downloads"))
            .map(|(p, _, _)| p.clone())
            .collect::<Vec<_>>();
        self.loading = true;
        self.error = None;
        let (sort, descending) = (self.sort, self.descending);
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
                if this.special != Some(SpecialPlace::Recents) || this.revision != ticket {
                    return;
                }
                this.loading = false;
                match result {
                    Ok((entries, folders)) => {
                        let search_changed =
                            this.search.open && !same_recent_rows(&this.entries, &entries);
                        this.entry_icons.clear();
                        this.entries = entries;
                        this.replace_folders(folders, cx);
                        this.selected
                            .retain(|path| this.entries.index(path).is_some());
                        this.cursor = this.first_selected_row();
                        if search_changed {
                            this.search_files(false, cx);
                        }
                    }
                    Err(e) => {
                        let search_changed = this.search.open && !this.entries.is_empty();
                        this.entries.clear();
                        this.error = Some(e.to_string());
                        if search_changed {
                            this.search_files(false, cx);
                        }
                    }
                }
                this.restore_tab(w, cx);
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
