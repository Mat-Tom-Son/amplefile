use super::*;
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct ExpandedFolders(Rc<BTreeSet<String>>);

impl gpui::Global for ExpandedFolders {}

impl ExpandedFolders {
    fn file(state: &Path) -> PathBuf {
        state.join("native-window/sidebar-expanded.json")
    }

    pub(super) fn observe(state: &Path, cx: &mut Context<FileManager>) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self(Rc::new(
                preferences::read(&Self::file(state))
                    .ok()
                    .flatten()
                    .unwrap_or_default(),
            )));
        }
        cx.observe_global::<Self>(|_, cx| cx.notify()).detach();
    }

    fn save(
        expanded: BTreeSet<String>,
        state: &Path,
        cx: &mut Context<FileManager>,
    ) -> std::io::Result<()> {
        preferences::write(&Self::file(state), &expanded)?;
        cx.set_global(Self(Rc::new(expanded)));
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct FolderTree {
    rows: Vec<FolderRow>,
    roots: HashMap<PathBuf, usize>,
    visible: RefCell<Option<VisibleRows>>,
}

struct VisibleRows {
    expanded: Rc<BTreeSet<String>>,
    rows: Rc<[(usize, bool)]>,
}

pub(crate) struct FolderRow {
    pub(super) folder: usize,
    pub(super) depth: usize,
    descendants_end: usize,
}

impl FolderTree {
    pub(super) fn contains(&self, path: &Path) -> bool {
        self.roots.contains_key(path)
    }

    pub(super) fn index(&self, path: &Path) -> Option<usize> {
        self.roots.get(path).copied()
    }

    pub(crate) fn parent_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows
            .iter()
            .enumerate()
            .filter(|(index, row)| row.descendants_end > index + 1)
            .map(|(_, row)| row.folder)
    }
    pub(crate) fn parent_id<'a>(
        &self,
        folders: &'a [ConnectedFolder],
        folder_id: &str,
    ) -> Option<&'a str> {
        let index = folders.iter().position(|f| f.id == folder_id)?;
        let row_pos = self.rows.iter().position(|r| r.folder == index)?;
        let depth = self.rows[row_pos].depth;
        if depth == 0 {
            return None;
        }
        self.rows[..row_pos]
            .iter()
            .rev()
            .find(|r| r.depth + 1 == depth)
            .map(|r| folders[r.folder].id.as_str())
    }

    pub(crate) fn sibling_ids(&self, folders: &[ConnectedFolder], folder_id: &str) -> Vec<String> {
        let target_parent = self.parent_id(folders, folder_id);
        self.rows
            .iter()
            .map(|r| folders[r.folder].id.as_str())
            .filter(|id| self.parent_id(folders, id) == target_parent)
            .map(str::to_owned)
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn new(folders: &[ConnectedFolder]) -> Self {
        Self::new_ordered(folders, &[])
    }

    pub(crate) fn new_ordered(folders: &[ConnectedFolder], order: &[String]) -> Self {
        let by_root: HashMap<_, _> = folders
            .iter()
            .enumerate()
            .map(|(i, folder)| (folder.root.as_path(), i))
            .collect();
        let rank: HashMap<&str, usize> = order
            .iter()
            .enumerate()
            .map(|(position, id)| (id.as_str(), position))
            .collect();
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); folders.len() + 1];
        let root = folders.len();
        let names: Vec<_> = folders
            .iter()
            .map(|folder| folder.name.to_lowercase())
            .collect();
        for (index, folder) in folders.iter().enumerate() {
            let parent = folder
                .root
                .ancestors()
                .skip(1)
                .find_map(|path| by_root.get(path).copied());
            children[parent.unwrap_or(root)].push(index);
        }
        for siblings in &mut children {
            siblings.sort_by(|a, b| {
                let rank_a = rank
                    .get(folders[*a].id.as_str())
                    .copied()
                    .unwrap_or(usize::MAX);
                let rank_b = rank
                    .get(folders[*b].id.as_str())
                    .copied()
                    .unwrap_or(usize::MAX);
                (rank_a, &names[*a], &folders[*a].root).cmp(&(
                    rank_b,
                    &names[*b],
                    &folders[*b].root,
                ))
            });
        }
        let mut tree = Self {
            roots: by_root
                .into_iter()
                .map(|(path, index)| (path.to_owned(), index))
                .collect(),
            ..Self::default()
        };
        tree.append_children(&children, root, 0);
        tree
    }

    fn append_children(&mut self, children: &[Vec<usize>], parent: usize, depth: usize) {
        for &folder in &children[parent] {
            let index = self.rows.len();
            self.rows.push(FolderRow {
                folder,
                depth,
                descendants_end: 0,
            });
            self.append_children(children, folder, depth + 1);
            self.rows[index].descendants_end = self.rows.len();
        }
    }

    fn visible<'a>(
        &'a self,
        folders: &'a [ConnectedFolder],
        expanded: &Rc<BTreeSet<String>>,
    ) -> impl Iterator<Item = VisibleFolder<'a>> + Clone {
        let rows = {
            let mut cache = self.visible.borrow_mut();
            if let Some(current) = cache.as_ref().filter(|c| Rc::ptr_eq(&c.expanded, expanded)) {
                Rc::clone(&current.rows)
            } else {
                let mut rows = Vec::new();
                let mut index = 0;
                while let Some(row) = self.rows.get(index) {
                    let open = expanded.contains(&folders[row.folder].id);
                    rows.push((index, open));
                    index = if open { index + 1 } else { row.descendants_end };
                }
                let rows: Rc<[_]> = rows.into();
                *cache = Some(VisibleRows {
                    expanded: expanded.clone(),
                    rows: rows.clone(),
                });
                rows
            }
        };
        (0..rows.len()).map(move |position| {
            let (index, open) = rows[position];
            let row = &self.rows[index];
            let folder = &folders[row.folder];
            VisibleFolder {
                row,
                folder,
                descendants: &self.rows[index + 1..row.descendants_end],
                parent: row.descendants_end > index + 1,
                open,
            }
        })
    }
}

pub(crate) struct VisibleFolder<'a> {
    pub(super) row: &'a FolderRow,
    pub(crate) folder: &'a ConnectedFolder,
    descendants: &'a [FolderRow],
    pub(crate) parent: bool,
    pub(crate) open: bool,
}

impl VisibleFolder<'_> {
    pub(super) fn activity(
        &self,
        folders: &[ConnectedFolder],
        activity: &impl Fn(&str) -> Option<Activity>,
    ) -> Option<Activity> {
        let own = activity(&self.folder.id);
        if self.open || own == Some(Activity::Working) {
            return own;
        }
        self.descendants
            .iter()
            .filter_map(|row| activity(&folders[row.folder].id))
            .chain(own)
            .max()
    }
}

impl FileManager {
    pub(crate) fn sidebar_folders<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = VisibleFolder<'a>> {
        self.sidebar
            .tree
            .visible(&self.sidebar.folders, &cx.global::<ExpandedFolders>().0)
    }

    pub(super) fn sync_sidebar_motion(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> std::time::Instant {
        let expanded = cx.global::<ExpandedFolders>().0.clone();
        let rows = self
            .sidebar
            .tree
            .visible(&self.sidebar.folders, &expanded)
            .map(|item| {
                (
                    item.folder.id.as_str(),
                    item.row.depth > 0,
                    item.parent.then_some(item.open),
                )
            });
        self.sidebar.motion.update(rows, window, cx)
    }

    pub(crate) fn reveal_sidebar_parents(&mut self, cx: &mut Context<Self>) {
        let next = self.nav.folder.as_ref().map(|f| f.root.clone());
        if self.sidebar.location == next {
            return;
        }
        self.sidebar.location = next;
        let Some(root) = self.sidebar.location.as_deref() else {
            return;
        };
        let before = cx.global::<ExpandedFolders>().0.clone();
        let mut open = (*before).clone();
        let mut changed = false;
        for folder in &self.sidebar.folders {
            if folder.root != root && root.starts_with(&folder.root) {
                changed |= open.insert(folder.id.clone());
            }
        }
        if changed {
            match ExpandedFolders::save(open, &self.state, cx) {
                Ok(()) => (),
                Err(error) => {
                    self.chrome.operation_notice = Some(OperationNotice::Error(error.to_string()))
                }
            }
        }
    }

    pub(crate) fn expand_sidebar_folder(
        &mut self,
        folder: &str,
        open: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let before = cx.global::<ExpandedFolders>().0.clone();
        let mut expanded = (*before).clone();
        let changed = if open {
            expanded.insert(folder.to_owned())
        } else {
            expanded.remove(folder)
        };
        if !changed {
            return false;
        }
        if let Err(error) = ExpandedFolders::save(expanded, &self.state, cx) {
            self.chrome.operation_notice = Some(OperationNotice::Error(error.to_string()));
            cx.notify();
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_nearest_registered_ancestors_with_siblings_in_name_order() -> std::io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("state");
        let root = fixture.path().join("Parent");
        let child = root.join("Unregistered").join("Child");
        let deep = child.join("Grandchild");
        let other = fixture.path().join("Another");
        for path in [&deep, &other] {
            std::fs::create_dir_all(path)?;
        }
        let folders = [deep, root, other, child]
            .iter()
            .map(|path| amplefile_core::Registry::connect(&state, path))
            .collect::<std::io::Result<Vec<_>>>()?;
        let tree = FolderTree::new(&folders);
        let fully_expanded: BTreeSet<_> = folders.iter().map(|f| f.id.clone()).collect();
        let visible = |expanded: &BTreeSet<String>| {
            tree.visible(&folders, &Rc::new(expanded.clone()))
                .map(|item| (item.folder.name.as_str(), item.row.depth))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            visible(&fully_expanded),
            [
                ("Another", 0),
                ("Parent", 0),
                ("Child", 1),
                ("Grandchild", 2),
            ]
        );
        assert_eq!(visible(&BTreeSet::new()), [("Another", 0), ("Parent", 0)]);
        assert_eq!(
            visible(&BTreeSet::from([folders[1].id.clone()])),
            [("Another", 0), ("Parent", 0), ("Child", 1),]
        );

        let ordered =
            FolderTree::new_ordered(&folders, &[folders[1].id.clone(), folders[2].id.clone()]);
        let ordered_top: Vec<_> = ordered
            .visible(&folders, &Rc::new(BTreeSet::new()))
            .map(|item| item.folder.name.as_str())
            .collect();
        assert_eq!(ordered_top, ["Parent", "Another"]);
        assert_eq!(
            ordered.sibling_ids(&folders, &folders[1].id),
            [folders[1].id.clone(), folders[2].id.clone()]
        );
        Ok(())
    }
}
