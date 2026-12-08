use super::*;
use crate::appearance::theme::Color;
use crate::controls::ControlFeedback;
use crate::path_entry::{self, Completion};
use gpui::{Div, KeyBinding, ScrollHandle, WeakEntity, div};
use gpui_component::input::{Input, InputEvent, InputState};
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
    pub(crate) input: Entity<InputState>,
    pub(crate) rows: Vec<Completion>,
    pub(super) active: Option<usize>,
    scroll: ScrollHandle,
    pub(crate) message: Option<String>,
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
        let base = self.path.clone();
        let hidden = self.hidden;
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
        self.path_sheet = Some(sheet.downgrade());
        sheet.update(cx, |s, cx| s.refresh(cx));
        let owner = cx.weak_entity();
        let closing = sheet.downgrade();
        let input = sheet.read(cx).input.clone();
        crate::dialog::FileDialog::new("Go to Folder", move || sheet.clone())
            .anchored_sheet(560., 72.)
            .select_input(input)
            .on_close(move |cx| {
                let _ = closing.update(cx, |v, _| {
                    v.generation += 1;
                    v.pending = None;
                });
                let _ = owner.update(cx, |v, cx| {
                    if v.path_sheet.as_ref() == Some(&closing) {
                        v.path_sheet = None;
                        cx.notify();
                    }
                });
            })
            .show(w, cx);
        cx.notify();
    }
}
impl PathSheet {
    fn notify(&self, cx: &mut Context<Self>) {
        let owner = self.owner.clone();
        cx.defer(move |cx| {
            let _ = owner.update(cx, |_, cx| cx.notify());
        });
        cx.notify()
    }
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
                        v.notify(cx)
                    }
                });
            }));
        }
        self.notify(cx);
    }
    pub(crate) fn open(&mut self, path: String, w: &Window, cx: &mut Context<Self>) {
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
                            owner.path_sheet = None;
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
                        v.notify(cx)
                    }
                }
            });
        }));
        self.notify(cx)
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
        self.notify(cx);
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
            v.path_sheet = None;
            v.focus.focus(w);
            cx.notify()
        });
    }
}
impl Render for PathSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div()
            .id("path-completions")
            .max_h(px(285.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(px(2.));
        for (i, item) in self.rows.iter().enumerate() {
            let path = item.path.to_string_lossy().into_owned();
            list = list.child(
                div()
                    .id(("complete-path", i))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(29.))
                    .px(px(7.))
                    .rounded(px(5.))
                    .map(|d| {
                        if self.active == Some(i) {
                            d.filled_feedback(crate::appearance::rgb(Color::ActiveSelection))
                        } else {
                            d.control_feedback()
                        }
                    })
                    .child(
                        gpui::svg()
                            .path(if item.folder { "folder" } else { "documents" })
                            .size(px(15.))
                            .text_color(crate::appearance::rgb(Color::AccentText))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(gpui::relative(0.55))
                            .truncate()
                            .child(places::folder_name(&item.path)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(crate::appearance::rgb(Color::TextMuted))
                            .child(path.clone()),
                    )
                    .on_click(cx.listener(move |v, _, w, cx| v.open(path.clone(), w, cx))),
            );
        }
        let body: Div = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(10.))
            .bg(crate::appearance::rgb(Color::Card))
            .border_1()
            .border_color(crate::appearance::rgb(Color::Border))
            .rounded(px(12.))
            .key_context("PathSheet")
            .on_action(cx.listener(|s, _: &CompletePath, w, cx| s.complete(w, cx)))
            .on_action(cx.listener(|s, _: &ChoosePath, w, cx| s.choose(w, cx)))
            .on_action(cx.listener(|s, _: &NextPath, _, cx| s.step(true, cx)))
            .on_action(cx.listener(|s, _: &PreviousPath, _, cx| s.step(false, cx)))
            .on_action(cx.listener(|s, _: &DismissPath, w, cx| s.dismiss(w, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(Input::new(&self.input).w_full())
                    .when(!self.input.read(cx).value().is_empty(), |field| {
                        field.child(
                            crate::controls::icon_button(
                                "clear-path",
                                "Clear",
                                "close",
                                false,
                                true,
                            )
                            .on_click(cx.listener(|s, _, w, cx| {
                                s.input.update(cx, |input, cx| {
                                    input.set_value("", w, cx);
                                    input.focus(w, cx);
                                });
                                s.refresh(cx);
                            })),
                        )
                    }),
            )
            .child(list)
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
                        div()
                            .text_size(px(12.))
                            .text_color(crate::appearance::rgb(Color::TextMuted))
                            .child(msg),
                    )
                },
            );
        body
    }
}
