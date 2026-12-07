use super::*;

#[derive(Clone, PartialEq)]
pub enum Location {
    Folder(PathBuf),
    Recents,
}
impl FileManager {
    pub fn location(&self) -> Location {
        if self.recents {
            Location::Recents
        } else {
            Location::Folder(self.path.clone())
        }
    }
    pub fn place_name(&self) -> String {
        if self.recents {
            "Recents".into()
        } else {
            self.folder
                .as_ref()
                .filter(|f| f.root == self.path)
                .map_or_else(|| places::folder_name(&self.path), |f| f.name.clone())
        }
    }
    pub fn go_recent(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.recents {
            return;
        }
        self.direction.push(self.location());
        self.forward.clear();
        self.show_location(Location::Recents, w, cx)
    }
    pub fn show_location(&mut self, place: Location, w: &mut Window, cx: &mut Context<Self>) {
        match place {
            Location::Folder(path) => {
                self.recents = false;
                self.show_path(path, w, cx)
            }
            Location::Recents => {
                self.recents = true;
                self.sort = Sort::Modified;
                self.descending = true;
                self.mode = ViewMode::List;
                self.show_path(self.path.clone(), w, cx);
            }
        }
    }
    pub fn read_recent(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.revision += 1;
        let ticket = self.revision;
        let state = self.state.clone();
        let standard = self
            .standard
            .iter()
            .filter(|(_, label, _)| matches!(label.as_str(), "Desktop" | "Documents" | "Downloads"))
            .map(|(p, _, _)| p.clone())
            .collect::<Vec<_>>();
        self.loading = true;
        self.error = None;
        self.measured = None;
        let work = cx.background_executor().spawn(async move {
            let registry = amplefile_core::Registry::load(&state)?;
            Ok::<_, std::io::Error>((
                amplefile_core::list_recents(&state, &standard)?,
                registry.folders().to_vec(),
            ))
        });
        cx.spawn_in(w, async move |this, w| {
            let result = work.await;
            let _ = this.update_in(w, |this, w, cx| {
                if !this.recents || this.revision != ticket {
                    return;
                }
                this.loading = false;
                match result {
                    Ok((mut entries, folders)) => {
                        this.sort.apply(&mut entries, this.descending);
                        this.entries = entries;
                        this.folders = folders;
                        this.selected
                            .retain(|p| this.entries.iter().any(|e| e.path == *p));
                        this.cursor = this
                            .entries
                            .iter()
                            .position(|e| this.selected.contains(&e.path));
                    }
                    Err(e) => {
                        this.entries.clear();
                        this.error = Some(e.to_string())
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
