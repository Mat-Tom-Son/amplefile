use super::*;
use crate::appearance::theme::Color;
use crate::path_entry::{self, Completion};
use crate::semantics::{self, Click, Description};
use accesskit::{Live, NodeId, Role};
use amplefile_desktop::ui::{
    Field, FieldKind, IconButton, IconButtonSize, PathSheetFrame, tokens::*,
};
use gpui::{KeyBinding, ScrollHandle, WeakEntity};
use gpui_component::input::{Input, InputEvent, InputState};
use std::rc::Rc;
use std::time::Duration;

gpui::actions!(
    path_sheet,
    [
        ChoosePath,
        CompletePath,
        NextPath,
        PreviousPath,
        DismissPath
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    let input = Some("PathSheet > Input");
    cx.bind_keys([
        KeyBinding::new("enter", ChoosePath, input),
        KeyBinding::new("tab", CompletePath, input),
        KeyBinding::new("down", NextPath, input),
        KeyBinding::new("up", PreviousPath, input),
        KeyBinding::new("escape", DismissPath, Some("PathSheet")),
    ]);
}

pub(crate) struct PathSheet {
    owner: WeakEntity<FileManager>,
    base: PathBuf,
    hidden: bool,
    input: Entity<InputState>,
    rows: Vec<Completion>,
    active: Option<usize>,
    scroll: ScrollHandle,
    message: Option<String>,
    resolved: bool,
    generation: u64,
    pending: Option<gpui::Task<()>>,
}

impl FileManager {
    pub(crate) fn open_path_sheet(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if crate::dialog::active(w, cx) {
            return;
        }
        let owner = cx.weak_entity();
        let base = self.nav.path.clone();
        let hidden = self.browser.hidden;
        let sheet = cx.new(|sc: &mut Context<PathSheet>| {
            let input = sc.new(|cx| {
                let mut field = InputState::new(w, cx).placeholder("Type a path, like ~/Documents");
                let mut value = base.to_string_lossy().into_owned();
                if !value.ends_with('/') {
                    value.push('/');
                }
                field.set_value(value, w, cx);
                field
            });
            sc.subscribe_in(&input, w, |v, _, ev, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    v.refresh(cx)
                }
            })
            .detach();
            PathSheet {
                owner,
                base,
                hidden,
                input,
                rows: vec![],
                active: None,
                scroll: ScrollHandle::new(),
                message: None,
                resolved: false,
                generation: 0,
                pending: None,
            }
        });
        sheet.update(cx, |s, cx| s.refresh(cx));
        let closing = sheet.downgrade();
        let input = sheet.read(cx).input.clone();
        crate::dialog::FileDialog::new("Go to Folder", move || sheet.clone())
            .anchored_sheet(PATH_SHEET_WIDTH, PATH_SHEET_TOP)
            .select_input(input)
            .on_close(move |cx| {
                let _ = closing.update(cx, |v, _| {
                    v.generation += 1;
                    v.pending = None;
                });
            })
            .show(w, cx);
        cx.notify();
    }
}
impl PathSheet {
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.pending = None;
        self.rows.clear();
        self.active = None;
        self.message = None;
        self.resolved = false;
        let value = self.input.read(cx).value().to_string();
        if !value.trim().is_empty() {
            let hidden = self.hidden;
            let base = self.base.clone();
            let generation = self.generation;
            self.pending = Some(cx.spawn(async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let rows = path_entry::complete(&base, &value, hidden);
                        let resolved = rows.is_empty() && path_entry::locate(&base, &value).is_ok();
                        (rows, resolved)
                    })
                    .await;
                let _ = view.update(cx, |v, cx| {
                    if v.generation == generation {
                        (v.rows, v.resolved) = result;
                        cx.notify()
                    }
                });
            }));
        }
        cx.notify();
    }
    fn open(&mut self, path: String, w: &Window, cx: &mut Context<Self>) {
        if path.trim().is_empty() {
            return;
        }
        self.generation += 1;
        self.pending = None;
        let generation = self.generation;
        let base = self.base.clone();
        self.message = Some("Opening…".into());
        let lookup = cx
            .background_executor()
            .spawn(async move { path_entry::locate(&base, &path) });
        self.pending = Some(cx.spawn_in(w, async move |view, w| {
            let result = lookup.await;
            let _ = view.update_in(w, |v, w, cx| {
                if v.generation != generation || !crate::dialog::active(w, cx) {
                    return;
                }
                match result {
                    Ok(target) => {
                        crate::dialog::close(w, cx);
                        let _ = v.owner.update(cx, |owner, cx| {
                            owner.arrive_at_path(target, w, cx);
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        v.message = Some(if e.kind() == std::io::ErrorKind::NotFound {
                            "There’s no folder or file at that path.".into()
                        } else {
                            e.to_string()
                        });
                        cx.notify()
                    }
                }
            });
        }));
        cx.notify()
    }
    fn step(&mut self, next: bool, cx: &mut Context<Self>) {
        let count = self.rows.len();
        if count == 0 {
            return;
        }
        let index = match self.active {
            Some(i) if next => (i + 1) % count,
            Some(i) => (i + count - 1) % count,
            None if next => 0,
            None => count - 1,
        };
        self.active = Some(index);
        self.scroll.scroll_to_item(index);
        cx.notify();
    }
    fn complete(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = self.rows.get(self.active.unwrap_or(0)) {
            let mut path = c.path.to_string_lossy().into_owned();
            if c.folder && !path.ends_with('/') {
                path.push('/');
            }
            self.input.update(cx, |s, cx| s.set_value(path, w, cx));
        }
    }
    fn choose(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let path = self
            .active
            .and_then(|i| self.rows.get(i))
            .map(|c| c.path.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.input.read(cx).value().to_string());
        self.open(path, w, cx);
    }
    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.generation += 1;
        self.pending = None;
        crate::dialog::close(w, cx);
        let _ = self.owner.update(cx, |v, cx| {
            v.focus.focus(w);
            cx.notify()
        });
    }
}

fn completion_id(path: &std::path::Path) -> NodeId {
    crate::accessibility::id(("path-completion", path))
}

impl Render for PathSheet {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = crate::appearance::ui();
        let mut list = PathSheetFrame::list(
            "path-completions",
            &self.scroll,
            crate::appearance::rgb(Color::Panel),
        );
        for (i, item) in self.rows.iter().enumerate() {
            let path = item.path.to_string_lossy().into_owned();
            let candidate = item.path.clone();
            let label = places::folder_name(&candidate);
            let selected = self.active == Some(i);
            let key = completion_id(&candidate);
            let icon = PathSheetFrame::icon_size(ui, item.folder);
            let glyph = if item.folder {
                crate::views::glyph(true, false, f32::from(icon.width)).into_any_element()
            } else {
                crate::file_icons::file(&item.path, f32::from(icon.height))
                    .w(icon.width)
                    .into_any_element()
            };
            let click: Click = Rc::new(cx.listener(move |v, _, w, cx| {
                if v.rows.iter().any(|row| row.path == candidate) {
                    v.open(candidate.to_string_lossy().into_owned(), w, cx);
                }
            }));
            list = list.child(
                Description::new(("complete-path", key.0), Role::ListBoxOption, label.clone())
                    .identified_by(key)
                    .properties(|node| node.set_selected(selected))
                    .click(click.clone())
                    .wrap(
                        PathSheetFrame::option(
                            ui,
                            ("complete-path-row", key.0),
                            label,
                            path,
                            glyph,
                            selected,
                        )
                        .on_click(move |event, w, cx| click(event, w, cx)),
                    ),
            );
        }
        let completions = crate::accessibility::id("go-to-folder-completions");
        PathSheetFrame::layout(ui, w.viewport_size().height)
            .key_context("PathSheet")
            .on_action(cx.listener(|s, _: &CompletePath, w, cx| s.complete(w, cx)))
            .on_action(cx.listener(|s, _: &ChoosePath, w, cx| s.choose(w, cx)))
            .on_action(cx.listener(|s, _: &NextPath, _, cx| s.step(true, cx)))
            .on_action(cx.listener(|s, _: &PreviousPath, _, cx| s.step(false, cx)))
            .on_action(cx.listener(|s, _: &DismissPath, w, cx| s.dismiss(w, cx)))
            .child(
                Field::layout(ui, FieldKind::Path)
                    .child(
                        gpui::div().flex_1().min_w_0().child(
                            semantics::input(
                                "path-entry",
                                "Folder or file path",
                                &self.input,
                                cx,
                                Field::input(
                                    ui,
                                    FieldKind::Path,
                                    Input::new(&self.input).appearance(false),
                                ),
                            )
                            .properties(|node| {
                                node.set_role(Role::EditableComboBox);
                                node.set_auto_complete(accesskit::AutoComplete::List);
                                node.set_expanded(!self.rows.is_empty());
                                if !self.rows.is_empty() {
                                    node.set_controls(vec![completions]);
                                    if let Some(active) =
                                        self.active.and_then(|index| self.rows.get(index))
                                    {
                                        node.set_active_descendant(completion_id(&active.path));
                                    }
                                }
                            }),
                        ),
                    )
                    .when(!self.input.read(cx).value().is_empty(), |field| {
                        field.child(
                            Description::new("clear", Role::Button, "Clear").press(
                                IconButton::new(ui, "clear-path", "Clear", "close-12")
                                    .size(IconButtonSize::PathClear)
                                    .build(),
                                cx.listener(|s, _, w, cx| {
                                    s.input.update(cx, |input, cx| {
                                        input.set_value("", w, cx);
                                        input.focus(w, cx);
                                    });
                                    s.refresh(cx);
                                }),
                            ),
                        )
                    }),
            )
            .child(
                Description::new("completions", Role::ListBox, "Completions")
                    .identified_by(completions)
                    .wrap(list),
            )
            .when_some(
                self.message.clone().or_else(|| {
                    if self.resolved {
                        Some("Press Return to open".into())
                    } else if !self.rows.is_empty() {
                        Some("Tab completes a name · Return opens it".into())
                    } else {
                        None
                    }
                }),
                |d, msg| {
                    d.child(
                        Description::new("path-status", Role::Status, msg.clone())
                            .properties(|node| node.set_live(Live::Polite))
                            .wrap(PathSheetFrame::message(ui, msg)),
                    )
                },
            )
    }
}
