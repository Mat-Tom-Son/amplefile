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
    pub(crate) fn new(folders: &[ConnectedFolder]) -> Self {
        let by_root: HashMap<_, _> = folders
            .iter()
            .enumerate()
            .map(|(i, folder)| (folder.root.as_path(), i))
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
                (&names[*a], &folders[*a].root).cmp(&(&names[*b], &folders[*b].root))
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
    ) -> impl Iterator<Item = VisibleFolder<'a>> {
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
        self.sidebar_tree
            .visible(&self.folders, &cx.global::<ExpandedFolders>().0)
    }

    pub(crate) fn reveal_sidebar_parents(&mut self, cx: &mut Context<Self>) {
        let next = self.folder.as_ref().map(|f| f.root.clone());
        if self.sidebar_location == next {
            return;
        }
        self.sidebar_location = next;
        let Some(root) = self.sidebar_location.as_deref() else {
            return;
        };
        let before = cx.global::<ExpandedFolders>().0.clone();
        let mut open = (*before).clone();
        let mut changed = false;
        for folder in &self.folders {
            if folder.root != root && root.starts_with(&folder.root) {
                changed |= open.insert(folder.id.clone());
            }
        }
        if changed {
            match ExpandedFolders::save(open, &self.state, cx) {
                Ok(()) => self.sidebar_arrivals(&before, cx),
                Err(error) => {
                    self.operation_notice = Some(OperationNotice::Error(error.to_string()))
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
            self.operation_notice = Some(OperationNotice::Error(error.to_string()));
            cx.notify();
            return false;
        }
        self.sidebar_motion
            .disclosure(folder, open, std::time::Instant::now());
        if open {
            self.sidebar_arrivals(&before, cx);
        }
        true
    }

    fn sidebar_arrivals(&mut self, before: &Rc<BTreeSet<String>>, cx: &App) {
        if crate::appearance::reduce_motion() {
            return;
        }
        let after = &cx.global::<ExpandedFolders>().0;
        let before = self
            .sidebar_tree
            .visible(&self.folders, before)
            .map(|row| row.folder.id.as_str())
            .collect::<std::collections::HashSet<_>>();
        let arriving = self
            .sidebar_tree
            .visible(&self.folders, after)
            .filter(|row| !before.contains(row.folder.id.as_str()))
            .map(|row| row.folder.id.clone());
        self.sidebar_motion
            .arrive(arriving, std::time::Instant::now());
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
        Ok(())
    }
}
