use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::file_clipboard::Selection;
use amplefile_desktop::ui::tokens::{SPACE_4, SPACE_8};
use amplefile_host::{HostClient, WindowAction};
use gpui::{WeakEntity, div};
use serde_json::{Value, json};
#[path = "transfer_conflict_dialog.rs"]
mod conflict;
pub(super) use conflict::bind;

enum Placement {
    Transfer {
        sources: Vec<PathBuf>,
        destination: PathBuf,
        cut: bool,
        clipboard: Option<Selection>,
    },
    Extract(PathBuf),
}
impl Placement {
    fn clipboard(&self) -> Option<&Selection> {
        match self {
            Self::Transfer { clipboard, .. } => clipboard.as_ref(),
            Self::Extract(_) => None,
        }
    }
    fn moved_selection(&self) -> Option<Selection> {
        self.clipboard().filter(|files| files.cut).cloned()
    }
    fn destination(&self) -> &Path {
        match self {
            Self::Transfer { destination, .. } => destination,
            Self::Extract(path) => path.parent().unwrap_or(path),
        }
    }
    fn review(&self) -> WindowAction {
        match self {
            Self::Transfer {
                sources,
                destination,
                cut,
                ..
            } => WindowAction::ReviewTransfer {
                sources: sources.clone(),
                destination: destination.clone(),
                cut: *cut,
            },
            Self::Extract(path) => WindowAction::ReviewExtract { path: path.clone() },
        }
    }
    fn place(self, token: &str, policy: Option<Value>) -> WindowAction {
        match (self, policy) {
            (
                Self::Transfer {
                    sources,
                    destination,
                    cut,
                    ..
                },
                None,
            ) => WindowAction::Paste {
                sources,
                destination,
                cut,
            },
            (
                Self::Transfer {
                    sources,
                    destination,
                    cut,
                    ..
                },
                Some(policy),
            ) => WindowAction::ResolveTransfer {
                sources,
                destination,
                cut,
                token: token.into(),
                policy,
            },
            (Self::Extract(path), policy) => WindowAction::Extract {
                path,
                token: token.into(),
                policy: policy.unwrap_or_else(|| json!({})),
            },
        }
    }
}
impl FileManager {
    pub fn review_transfer(
        &mut self,
        sources: Vec<PathBuf>,
        destination: PathBuf,
        cut: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if !sources.is_empty() {
            self.review_placement(
                Placement::Transfer {
                    sources,
                    destination,
                    cut,
                    clipboard: None,
                },
                w,
                cx,
            );
        }
    }
    pub fn review_paste(
        &mut self,
        files: Selection,
        destination: PathBuf,
        move_items: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        self.review_placement(
            Placement::Transfer {
                sources: files.paths.clone(),
                destination,
                cut: files.cut || move_items,
                clipboard: Some(files),
            },
            w,
            cx,
        )
    }
    pub fn extract(&mut self, path: PathBuf, w: &Window, cx: &mut Context<Self>) {
        self.review_placement(Placement::Extract(path), w, cx)
    }
    fn review_placement(&mut self, placement: Placement, w: &Window, cx: &mut Context<Self>) {
        if self.browser.name_editor.busy {
            return;
        }
        let state = self.state.clone();
        let action = placement.review();
        self.browser.name_editor.busy = true;
        let request = cx
            .background_executor()
            .spawn(async move { HostClient::launch(&state)?.window_action(action) });
        cx.spawn_in(w, async move |this, w| {
            let review = request.await;
            let _ = this.update_in(w, |manager, w, cx| {
                manager.browser.name_editor.busy = false;
                match review {
                    Err(e) => manager.chrome.error = Some(e.to_string()),
                    Ok(review) if review["conflicts"].as_array().is_some_and(Vec::is_empty) => {
                        if let Some(token) = review["token"].as_str() {
                            let moved = placement.moved_selection();
                            manager.window_action_for_selection(
                                placement.place(token, None),
                                moved,
                                w,
                                cx,
                            )
                        } else {
                            manager.chrome.error =
                                Some("The folder changed. Try the operation again.".into());
                        }
                    }
                    Ok(review) => {
                        let destination = placement.destination();
                        let name = manager
                            .sidebar
                            .folders
                            .iter()
                            .find(|folder| folder.root == destination)
                            .map_or_else(
                                || places::folder_name(destination),
                                |folder| folder.name.clone(),
                            );
                        if let Err(error) =
                            conflict::open(placement, name, review, cx.weak_entity(), w, cx)
                        {
                            manager.chrome.error = Some(error.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
}
#[derive(Default)]
struct DragSelection {
    paths: Vec<PathBuf>,
    can_move: bool,
}

impl DragSelection {
    // A drag can cross windows and tabs. Decide once at its source so
    // Recents stays copy-only and hover never walks a large selection.
    fn new(paths: Vec<PathBuf>, origin: Option<SpecialPlace>) -> Self {
        let can_move = crate::file_actions::selection_parent(origin, &paths).is_some();
        Self { paths, can_move }
    }
}

#[derive(Clone)]
pub struct Dragged {
    path: PathBuf,
    manager: WeakEntity<FileManager>,
    origin: Option<SpecialPlace>,
    files: Rc<RefCell<DragSelection>>,
}
impl Dragged {
    pub fn from_row(
        path: PathBuf,
        manager: WeakEntity<FileManager>,
        origin: Option<SpecialPlace>,
    ) -> Self {
        Self {
            path,
            manager,
            origin,
            files: Default::default(),
        }
    }
    pub fn begin(&self, window: &Window, cx: &mut App) -> Entity<DragLabel> {
        let paths = self
            .manager
            .upgrade()
            .map(|m| m.read(cx))
            .filter(|m| m.browser.selected.contains(&self.path))
            .map(|m| m.browser.selected.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_else(|| vec![self.path.clone()]);
        let label = if paths.len() == 1 {
            places::folder_name(&self.path)
        } else {
            format!("{} items", paths.len())
        };
        #[cfg(target_os = "linux")]
        let label = {
            static ICON: std::sync::OnceLock<Option<gpui::FileDragImage>> =
                std::sync::OnceLock::new();
            let icon = ICON.get_or_init(|| {
                let png = include_bytes!("../../../desktop/assets/icon-32.png");
                let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
                    .ok()?
                    .into_rgba8();
                gpui::FileDragImage::new(image)
            });
            if window.start_file_drag(&paths, icon.as_ref()) {
                None
            } else {
                Some(label)
            }
        };
        #[cfg(target_os = "macos")]
        let label = (!window.start_file_drag(&paths, None)).then_some(label);
        self.files.replace(DragSelection::new(paths, self.origin));
        cx.new(|_| DragLabel(label))
    }
    pub(super) fn move_on_drop(&self) -> bool {
        self.files.borrow().can_move
    }

    pub(super) fn paths(&self) -> Vec<PathBuf> {
        self.files.borrow().paths.clone()
    }
}

pub struct DragLabel(Option<String>);
impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().children(self.0.as_ref().map(|label| {
            div()
                .bg(rgb(Color::ActiveSelection))
                .text_color(rgb(Color::Text))
                .px(SPACE_8)
                .py(SPACE_4)
                .rounded_md()
                .child(label.clone())
        }))
    }
}

pub(super) fn drop_feedback<E: gpui::InteractiveElement>(
    element: E,
    width: gpui::Pixels,
    fill: bool,
) -> E {
    let accent = gpui::rgb(crate::appearance::selection_color(true));
    let mut tint = accent;
    tint.a = 0.14;
    let style = move |style: gpui::StyleRefinement| {
        let style = style.inset_outline(width, accent);
        if fill { style.bg(tint) } else { style }
    };
    element
        .drag_over::<Dragged>(move |target, _, _, _| style(target))
        .drag_over::<gpui::ExternalPaths>(move |target, _, _, _| style(target))
}

pub fn destination<E: gpui::InteractiveElement>(
    element: E,
    destination: PathBuf,
    cx: &Context<FileManager>,
) -> E {
    let outside = destination.clone();
    element
        .on_transfer(
            Dragged::move_on_drop,
            cx.listener(move |this, drag: &Dragged, w, cx| {
                cx.stop_propagation();
                this.review_transfer(drag.paths(), destination.clone(), w.is_move_drop(), w, cx)
            }),
        )
        .on_drop(
            cx.listener(move |this, paths: &gpui::ExternalPaths, w, cx| {
                cx.stop_propagation();
                this.review_transfer(paths.paths().to_vec(), outside.clone(), false, w, cx)
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ordinary_sibling_files_offer_a_move() {
        let siblings = vec![PathBuf::from("/one/a"), PathBuf::from("/one/b")];
        assert!(DragSelection::new(siblings.clone(), None).can_move);
        assert!(!DragSelection::new(siblings, Some(SpecialPlace::Recents)).can_move);
        let mixed = vec![PathBuf::from("/one/a"), PathBuf::from("/two/b")];
        assert!(!DragSelection::new(mixed, None).can_move);
        assert!(!DragSelection::new(Vec::new(), None).can_move);
    }
}
