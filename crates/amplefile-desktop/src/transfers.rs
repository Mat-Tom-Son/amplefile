use super::*;
use crate::appearance::rgb;
use amplefile_host::{HostClient, WindowAction};
use gpui::{WeakEntity, div};
use crate::controls::Button;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use crate::file_clipboard::Selection;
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
                cut, ..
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
                    cut, ..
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
                    cut, ..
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
    pub fn review_paste(&mut self, files: Selection, move_items: bool, w: &Window, cx: &mut Context<Self>) {
        self.review_placement(Placement::Transfer {
            sources: files.paths.clone(), destination: self.path.clone(), cut: files.cut || move_items, clipboard: Some(files),
        }, w, cx)
    }
    pub fn extract(&mut self, path: PathBuf, w: &Window, cx: &mut Context<Self>) {
        self.review_placement(Placement::Extract(path), w, cx)
    }
    fn review_placement(&mut self, placement: Placement, w: &Window, cx: &mut Context<Self>) {
        if self.edits.busy {
            return;
        }
        let state = self.state.clone();
        let action = placement.review();
        self.edits.busy = true;
        let request = cx
            .background_executor()
            .spawn(async move { HostClient::launch(&state)?.window_action(action) });
        cx.spawn_in(w, async move |this, w| {
            let review = request.await;
            let _ = this.update_in(w, |manager, w, cx| {
                manager.edits.busy = false;
                match review {
                    Err(e) => manager.error = Some(e.to_string()),
                    Ok(review) if review["conflicts"].as_array().is_some_and(Vec::is_empty) => {
                        if let Some(token) = review["token"].as_str() {
                            let moved = placement.moved_selection();
                            manager.window_action_for_selection(placement.place(token, None), moved, w, cx)
                        } else {
                            manager.error =
                                Some("The folder changed. Try the operation again.".into());
                        }
                    }
                    Ok(review) => {
                        let handle = w.window_handle();
                        open(placement, review, cx.weak_entity(), handle, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
}
struct Conflicts {
    focus: FocusHandle,
    placement: Option<Placement>,
    review: Value,
    choices: BTreeMap<String, String>,
    inside: BTreeMap<String, String>,
    manager: WeakEntity<FileManager>,
    parent: gpui::AnyWindowHandle,
}
impl Conflicts {
    fn finish(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.placement.take() else {
            return;
        };
        let Some(token) = self.review["token"].as_str() else {
            return;
        };
        let selection = t.clipboard().cloned();
        let moved = t.moved_selection();
        let action = t.place(token, Some(json!({"apply":"keep-both","items":self.choices,"inside":"keep-both","insideItems":self.inside})));
        let manager = self.manager.clone();
        let _ = self.parent.update(cx, |_, parent, cx| {
            if let Some(expected) = selection {
                let read = crate::file_clipboard::read(cx);
                parent.spawn(cx, async move |parent| {
                    let selected = read.await;
                    let _ = parent.update(|parent, cx| manager.update(cx, |m,cx| {
                        match selected {
                            Ok(current) if current.still_matches(&expected) => m.window_action_for_selection(action, moved, parent, cx),
                            Ok(_) => m.error = Some("The clipboard changed. Paste again.".into()),
                            Err(e) => m.error = Some(e.to_string()),
                        }
                        cx.notify()
                    }));
                }).detach();
            } else {
                let _ = manager.update(cx, |m, cx| m.window_action(action, parent, cx));
            }
            parent.activate_window();
        });
        w.remove_window()
    }
}
impl Render for Conflicts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div()
            .id("collisions")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(10.));
        let mut root = div()
            .size_full()
            .p(px(15.))
            .bg(rgb(0x202024))
            .text_color(rgb(0xf1f1f3))
            .text_size(px(13.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .track_focus(&self.focus)
            .on_action(|_: &crate::tabs::CloseTab, w, _| w.remove_window());
        for (i, entry) in self.review["conflicts"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let Some(key) = entry["key"].as_str().map(str::to_owned) else {
                continue;
            };
            let selected = self
                .choices
                .get(&key)
                .map(String::as_str)
                .unwrap_or("keep-both");
            let mut item = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(5.))
                .p(px(8.))
                .bg(rgb(0x29292d))
                .rounded_md()
                .child(entry["name"].as_str().unwrap_or(&key).to_owned());
            let info = |title: &str, v: &Value| {
                let size = v["sizeBytes"]
                    .as_u64()
                    .map(places::bytes)
                    .unwrap_or_default();
                format!(
                    "{title} · {} {size} · {}",
                    v["kind"].as_str().unwrap_or("item"),
                    v["modifiedAt"].as_str().unwrap_or("")
                )
            };
            item = item
                .child(
                    div()
                        .text_size(px(11.))
                        .child(info("Incoming", &entry["source"])),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .child(info("Existing", &entry["existing"])),
                );
            let mut actions = div().flex().gap(px(5.));
            for (j, (value, title)) in [
                ("keep-both", "Keep Both"),
                ("skip", "Skip"),
                ("replace", "Replace"),
                ("merge", "Merge"),
            ]
            .into_iter()
            .enumerate()
            {
                if value == "merge" && entry["canMerge"] != true {
                    continue;
                }
                let key = key.clone();
                actions = actions.child(
                    Button::new(("choice", i * 4 + j))
                        .compact()
                        .label(title)
                        .when(selected == value, |b| b.bg(rgb(0x365b82)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choices.insert(key.clone(), value.into());
                            cx.notify()
                        })),
                );
            }
            item = item.child(actions);
            if selected == "merge" && entry["insideClashes"].as_u64().unwrap_or(0) > 0 {
                let mut inside = div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child("Matching items inside");
                for (j, (value, label)) in [
                    ("keep-both", "Keep Both"),
                    ("skip", "Skip"),
                    ("replace", "Replace"),
                ]
                .into_iter()
                .enumerate()
                {
                    let key = key.clone();
                    inside = inside.child(
                        Button::new(("inside-choice", i * 3 + j))
                            .compact()
                            .label(label)
                            .when(
                                self.inside
                                    .get(&key)
                                    .map(String::as_str)
                                    .unwrap_or("keep-both")
                                    == value,
                                |b| b.bg(rgb(0x365b82)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.inside.insert(key.clone(), value.into());
                                cx.notify()
                            })),
                    );
                }
                item = item.child(inside);
            }
            list = list.child(item);
        }
        if let Some(t) = &self.placement {
            root = root.child(format!(
                "Items already exist in {}",
                t.destination().display()
            ));
        }
        root.child(list).child(
            div()
                .flex()
                .justify_end()
                .gap(px(6.))
                .child(
                    Button::new("cancel")
                        .label("Cancel")
                        .on_click(|_, w, _| w.remove_window()),
                )
                .child(
                    Button::new("continue")
                        .label("Continue")
                        .on_click(cx.listener(|this, _, w, cx| this.finish(w, cx))),
                ),
        )
    }
}
fn open(
    t: Placement,
    review: Value,
    manager: WeakEntity<FileManager>,
    parent: gpui::AnyWindowHandle,
    cx: &mut App,
) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(590.), px(430.)),
            cx,
        ))),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, move |w, cx| {
        w.set_window_title("Resolve File Conflicts — AmpleFile");
        let view = cx.new(|cx| {
            let focus = cx.focus_handle();
            focus.focus(w);
            Conflicts {
                focus,
                placement: Some(t),
                review,
                choices: Default::default(),
                inside: Default::default(),
                manager,
                parent,
            }
        });
        cx.new(|cx| Root::new(view, w, cx))
    }) {
        eprintln!("Could not open transfer decisions: {e}");
    }
}

#[derive(Clone)]
pub struct Dragged {
    path: PathBuf,
    manager: WeakEntity<FileManager>,
    files: std::rc::Rc<std::cell::RefCell<Vec<PathBuf>>>,
}
impl Dragged {
    pub fn from_row(path: PathBuf, manager: WeakEntity<FileManager>) -> Self {
        Self {
            path,
            manager,
            files: Default::default(),
        }
    }
    pub fn begin(&self, cx: &mut App) -> Entity<DragLabel> {
        let paths = self
            .manager
            .upgrade()
            .map(|m| m.read(cx))
            .filter(|m| m.selected.contains(&self.path))
            .map(|m| m.selected.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_else(|| vec![self.path.clone()]);
        let label = if paths.len() == 1 {
            places::folder_name(&self.path)
        } else {
            format!("{} items", paths.len())
        };
        self.files.replace(paths);
        cx.new(|_| DragLabel(label))
    }
    pub(super) fn paths(&self) -> Vec<PathBuf> {
        self.files.borrow().clone()
    }
}
pub struct DragLabel(String);
impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(0x365b82))
            .text_color(rgb(0xf1f1f3))
            .px(px(8.))
            .py(px(4.))
            .rounded_md()
            .child(self.0.clone())
    }
}
pub fn destination<E: gpui::InteractiveElement>(
    element: E,
    destination: PathBuf,
    cx: &Context<FileManager>,
) -> E {
    let outside = destination.clone();
    element
        .on_drop(cx.listener(move |this, drag: &Dragged, w, cx| {
            cx.stop_propagation();
            this.review_transfer(drag.paths(), destination.clone(), true, w, cx)
        }))
        .on_drop(
            cx.listener(move |this, paths: &gpui::ExternalPaths, w, cx| {
                cx.stop_propagation();
                this.review_transfer(paths.paths().to_vec(), outside.clone(), false, w, cx)
            }),
        )
}
