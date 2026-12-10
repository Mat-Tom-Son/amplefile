//! Persisted sidebar section order, collapse states, and drag-and-drop item order.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;

const LAYOUT_FILE: &str = "native-window/sidebar-layout.json";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum SidebarSection {
    Drives,
    Standard,
    Connected,
    Chats,
}

impl SidebarSection {
    pub(crate) const DEFAULT_ORDER: [Self; 4] =
        [Self::Drives, Self::Standard, Self::Connected, Self::Chats];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Drives => "Drives",
            Self::Standard => "Standard Folders",
            Self::Connected => "Connected Folders",
            Self::Chats => "Chats",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Drives => "drives",
            Self::Standard => "standard",
            Self::Connected => "connected",
            Self::Chats => "chats",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DropEdge {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SidebarLayoutData {
    pub(crate) sections: Vec<SidebarSection>,
    pub(crate) folded: BTreeSet<SidebarSection>,
    pub(crate) standard_order: Vec<PathBuf>,
    pub(crate) connected_order: Vec<String>,
    pub(crate) drives_order: Vec<String>,
}

impl Default for SidebarLayoutData {
    fn default() -> Self {
        Self {
            sections: SidebarSection::DEFAULT_ORDER.to_vec(),
            folded: BTreeSet::new(),
            standard_order: Vec::new(),
            connected_order: Vec::new(),
            drives_order: Vec::new(),
        }
    }
}

impl SidebarLayoutData {
    pub(crate) fn normalize(&mut self) {
        let mut seen = BTreeSet::new();
        let mut normalized = Vec::with_capacity(SidebarSection::DEFAULT_ORDER.len());
        for &section in &self.sections {
            if seen.insert(section) {
                normalized.push(section);
            }
        }
        for section in SidebarSection::DEFAULT_ORDER {
            if seen.insert(section) {
                normalized.push(section);
            }
        }
        self.sections = normalized;
    }

    pub(crate) fn is_folded(&self, section: SidebarSection) -> bool {
        self.folded.contains(&section)
    }

    pub(crate) fn toggle_folded(&mut self, section: SidebarSection) -> bool {
        if !self.folded.remove(&section) {
            self.folded.insert(section);
            true
        } else {
            false
        }
    }

    pub(crate) fn move_section(
        &mut self,
        dragged: SidebarSection,
        target: SidebarSection,
        edge: DropEdge,
    ) -> bool {
        self.normalize();
        let Some(from) = self.sections.iter().position(|&s| s == dragged) else {
            return false;
        };
        let Some(over) = self.sections.iter().position(|&s| s == target) else {
            return false;
        };
        let Some(to) = drop_index(from, over, edge) else {
            return false;
        };
        if from == to {
            return false;
        }
        let section = self.sections.remove(from);
        self.sections.insert(to, section);
        true
    }

    pub(crate) fn reorder_standard(
        &mut self,
        visible: &[PathBuf],
        dragged: &Path,
        target: &Path,
        edge: DropEdge,
    ) -> bool {
        reorder_group(
            &mut self.standard_order,
            visible,
            &dragged.to_path_buf(),
            &target.to_path_buf(),
            edge,
            true,
        )
    }

    pub(crate) fn reorder_connected(
        &mut self,
        siblings: &[String],
        dragged: &str,
        target: &str,
        edge: DropEdge,
    ) -> bool {
        reorder_group(
            &mut self.connected_order,
            siblings,
            &dragged.to_owned(),
            &target.to_owned(),
            edge,
            false,
        )
    }

    pub(crate) fn reorder_drives(
        &mut self,
        visible: &[String],
        dragged: &str,
        target: &str,
        edge: DropEdge,
    ) -> bool {
        reorder_group(
            &mut self.drives_order,
            visible,
            &dragged.to_owned(),
            &target.to_owned(),
            edge,
            true,
        )
    }
}

#[derive(Clone, Default)]
pub(crate) struct SidebarLayout(pub(crate) SidebarLayoutData);

impl gpui::Global for SidebarLayout {}

impl SidebarLayout {
    fn file(state: &Path) -> PathBuf {
        state.join(LAYOUT_FILE)
    }

    pub(crate) fn load(state: &Path) -> Self {
        let mut data: SidebarLayoutData = preferences::read(&Self::file(state))
            .ok()
            .flatten()
            .unwrap_or_default();
        data.normalize();
        Self(data)
    }

    pub(crate) fn observe(state: &Path, cx: &mut Context<FileManager>) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::load(state));
        }
        cx.observe_global::<Self>(|view, cx| {
            view.sidebar.rebuild_tree(cx);
            cx.notify();
        })
        .detach();
    }

    pub(crate) fn update(
        state: &Path,
        cx: &mut Context<FileManager>,
        mutate: impl FnOnce(&mut SidebarLayoutData) -> bool,
    ) -> io::Result<()> {
        let mut next = cx
            .try_global::<Self>()
            .map(|layout| layout.0.clone())
            .unwrap_or_else(|| Self::load(state).0);
        if !mutate(&mut next) {
            return Ok(());
        }
        next.normalize();
        preferences::write(&Self::file(state), &next)?;
        cx.set_global(Self(next));
        Ok(())
    }
}

pub(crate) fn drop_index(from: usize, over: usize, edge: DropEdge) -> Option<usize> {
    if from == over {
        return None;
    }
    Some(over - usize::from(from < over) + usize::from(edge == DropEdge::After))
}

fn reorder_group<T: PartialEq + Clone>(
    saved: &mut Vec<T>,
    visible: &[T],
    dragged: &T,
    target: &T,
    edge: DropEdge,
    front: bool,
) -> bool {
    let Some(from) = visible.iter().position(|item| item == dragged) else {
        return false;
    };
    let Some(over) = visible.iter().position(|item| item == target) else {
        return false;
    };
    let Some(to) = drop_index(from, over, edge) else {
        return false;
    };
    if from == to {
        return false;
    }
    let mut reordered = visible.to_vec();
    let moved = reordered.remove(from);
    reordered.insert(to, moved);

    let mut remaining = Vec::with_capacity(saved.len());
    for item in saved.drain(..) {
        if !reordered.contains(&item) {
            remaining.push(item);
        }
    }
    if front {
        saved.extend(reordered);
        saved.extend(remaining);
    } else {
        saved.extend(remaining);
        saved.extend(reordered);
    }
    true
}

#[derive(Clone)]
pub(crate) struct DraggedSidebarSection {
    pub(crate) section: SidebarSection,
    pub(crate) owner: gpui::EntityId,
    pub(crate) title: gpui::SharedString,
}

impl Render for DraggedSidebarSection {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(tokens::RADIUS_CONTROL)
            .px(tokens::SPACE_8)
            .py(tokens::SPACE_4)
            .bg(rgb(Color::Button))
            .text_color(rgb(Color::Text))
            .text_size(crate::appearance::ui().metrics.font(tokens::Text::Caption))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(self.title.clone())
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum SidebarItemKey {
    Standard(PathBuf),
    Connected { id: String, parent: Option<String> },
    Drive(String),
}

impl SidebarItemKey {
    pub(super) fn element_id(&self) -> String {
        match self {
            Self::Standard(path) => format!("sidebar-drag-standard:{}", path.display()),
            Self::Connected { id, .. } => format!("sidebar-drag-connected:{id}"),
            Self::Drive(id) => format!("sidebar-drag-drive:{id}"),
        }
    }

    pub(super) fn same_group(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Standard(_), Self::Standard(_)) | (Self::Drive(_), Self::Drive(_)) => true,
            (Self::Connected { parent: a, .. }, Self::Connected { parent: b, .. }) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone)]
pub(super) struct DraggedSidebarItem {
    pub(super) key: SidebarItemKey,
    pub(super) owner: gpui::EntityId,
    pub(super) title: gpui::SharedString,
}

impl Render for DraggedSidebarItem {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(tokens::RADIUS_CONTROL)
            .px(tokens::SPACE_8)
            .py(tokens::SPACE_4)
            .bg(rgb(Color::Button))
            .text_color(rgb(Color::Text))
            .text_size(crate::appearance::ui().metrics.font(tokens::Text::Compact))
            .child(self.title.clone())
    }
}

pub(super) fn drop_indicator(accent: gpui::Rgba, edge: DropEdge) -> Div {
    let line = div()
        .absolute()
        .left(tokens::SPACE_6)
        .right(tokens::SPACE_6)
        .h(tokens::SPACE_2)
        .rounded_full()
        .bg(accent);
    match edge {
        DropEdge::Before => line.top_0(),
        DropEdge::After => line.bottom_0(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_order_places_drives_above_standard_folders() {
        let data = SidebarLayoutData::default();
        assert_eq!(
            data.sections,
            [
                SidebarSection::Drives,
                SidebarSection::Standard,
                SidebarSection::Connected,
                SidebarSection::Chats,
            ]
        );
    }

    #[test]
    fn normalize_deduplicates_and_restores_missing_sections() {
        let mut data = SidebarLayoutData {
            sections: vec![SidebarSection::Chats, SidebarSection::Chats],
            ..Default::default()
        };
        data.normalize();
        assert_eq!(
            data.sections,
            [
                SidebarSection::Chats,
                SidebarSection::Drives,
                SidebarSection::Standard,
                SidebarSection::Connected,
            ]
        );
    }

    #[test]
    fn sections_reorder_and_collapse_cleanly() {
        let mut data = SidebarLayoutData::default();
        assert!(data.move_section(
            SidebarSection::Connected,
            SidebarSection::Drives,
            DropEdge::Before,
        ));
        assert_eq!(
            data.sections,
            [
                SidebarSection::Connected,
                SidebarSection::Drives,
                SidebarSection::Standard,
                SidebarSection::Chats,
            ]
        );
        assert!(data.toggle_folded(SidebarSection::Drives));
        assert!(data.is_folded(SidebarSection::Drives));
        assert!(!data.toggle_folded(SidebarSection::Drives));
        assert!(!data.is_folded(SidebarSection::Drives));
    }

    #[test]
    fn standard_and_connected_reordering_preserves_unlisted_and_other_sibling_groups() {
        let mut data = SidebarLayoutData::default();
        let visible = vec![
            PathBuf::from("/home/u/Desktop"),
            PathBuf::from("/home/u/Documents"),
            PathBuf::from("/home/u/Downloads"),
        ];
        assert!(data.reorder_standard(
            &visible,
            Path::new("/home/u/Downloads"),
            Path::new("/home/u/Desktop"),
            DropEdge::Before,
        ));
        assert_eq!(
            data.standard_order,
            [
                PathBuf::from("/home/u/Downloads"),
                PathBuf::from("/home/u/Desktop"),
                PathBuf::from("/home/u/Documents"),
            ]
        );

        let top = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert!(data.reorder_connected(&top, "c", "a", DropEdge::Before));
        let children = vec!["a1".to_owned(), "a2".to_owned()];
        assert!(data.reorder_connected(&children, "a2", "a1", DropEdge::Before));
        assert_eq!(data.connected_order, ["c", "a", "b", "a2", "a1"]);
    }

    #[test]
    fn layout_persists_across_reloads() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let profile = fixture.path().join("profile");
        let mut data = SidebarLayoutData::default();
        data.move_section(
            SidebarSection::Standard,
            SidebarSection::Chats,
            DropEdge::After,
        );
        data.toggle_folded(SidebarSection::Standard);
        preferences::write(&SidebarLayout::file(&profile), &data)?;

        let loaded = SidebarLayout::load(&profile).0;
        assert_eq!(loaded, data);
        Ok(())
    }
}
