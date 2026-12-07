use super::*;
use crate::appearance::rgb;
use amplefile_host::{HostClient, WindowAction};
use amplefile_platform::system_trash::TrashItem;
use gpui::{div, uniform_list};
use serde::Deserialize;
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Contents {
    items: Vec<TrashItem>,
    put_back_available: bool,
}
struct TrashView {
    state: PathBuf,
    contents: Contents,
    busy: bool,
    error: Option<String>,
    focus: FocusHandle,
}
impl TrashView {
    fn confirm_delete(
        &mut self,
        ids: Vec<String>,
        names: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() || self.busy {
            return;
        }
        let title = if names.len() == 1 {
            format!("Delete “{}” immediately?", names[0])
        } else {
            format!("Delete {} items from Trash?", names.len())
        };
        let list = names
            .iter()
            .take(8)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let more = if names.len() > 8 {
            format!(" and {} more", names.len() - 8)
        } else {
            String::new()
        };
        let detail = format!("{list}{more} will be deleted permanently. This cannot be undone.");
        let choice = w.prompt(
            gpui::PromptLevel::Critical,
            &title,
            Some(&detail),
            &["Cancel", "Delete Immediately"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if choice.await == Ok(1) {
                let _ = this.update(cx, |this, cx| {
                    this.update(Some(WindowAction::DeleteTrashItems { ids }), cx)
                });
            }
        })
        .detach()
    }

    fn update(&mut self, operation: Option<WindowAction>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            let host = HostClient::launch(&state)?;
            if let Some(operation) = operation {
                host.window_action(operation)?;
            }
            let result = host.window_action(WindowAction::ListTrash)?;
            Ok::<Contents, std::io::Error>(serde_json::from_value(result)?)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(contents) => this.contents = contents,
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
impl Render for TrashView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut content = div()
            .size_full()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(12.))
            .bg(rgb(0x202024))
            .text_color(rgb(0xf1f1f3))
            .text_size(px(13.))
            .on_action(|_: &crate::tabs::CloseTab, w, _| w.remove_window())
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.update(None, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child("Trash")
                    .when(!self.contents.items.is_empty(), |d| {
                        d.child(
                            gpui_component::button::Button::new("empty-trash")
                                .compact()
                                .label("Empty Trash…")
                                .on_click(cx.listener(|this, _, w, cx| {
                                    let (ids, names) = this
                                        .contents
                                        .items
                                        .iter()
                                        .map(|item| (item.id.clone(), item.name.clone()))
                                        .unzip();
                                    this.confirm_delete(ids, names, w, cx)
                                })),
                        )
                    })
                    .child(
                        gpui_component::button::Button::new("refresh-trash")
                            .compact()
                            .label("Refresh")
                            .on_click(cx.listener(|this, _, _, cx| this.update(None, cx))),
                    ),
            );
        if let Some(err) = &self.error {
            content = content.child(err.clone())
        }
        if self.contents.items.is_empty() {
            return content.child(div().m_auto().child(if self.busy {
                "Loading…"
            } else {
                "Trash is empty"
            }));
        }
        content.child(
            uniform_list(
                "trash-items",
                self.contents.items.len(),
                cx.processor(|this, range: std::ops::Range<usize>, w, cx| {
                    let content_width = (w.viewport_size().width - px(24.)).max(px(1.));
                    range
                        .map(|i| {
                            let item = &this.contents.items[i];
                            let id = item.id.clone();
                            let erase = id.clone();
                            let name = item.name.clone();
                            div()
                                .w(content_width)
                                .h(px(49.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .when(i % 2 == 1, |d| d.bg(rgb(0x28282d)))
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(div().truncate().child(item.name.clone()))
                                        .when_some(item.original_path.as_ref(), |d, p| {
                                            d.child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(11.))
                                                    .text_color(rgb(0xaaaab4))
                                                    .child(p.display().to_string()),
                                            )
                                        }),
                                )
                                .child(
                                    gpui_component::button::Button::new(("delete-immediately", i))
                                        .compact()
                                        .label("Delete Immediately…")
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.confirm_delete(
                                                vec![erase.clone()],
                                                vec![name.clone()],
                                                w,
                                                cx,
                                            )
                                        })),
                                )
                                .when(
                                    this.contents.put_back_available
                                        && item.original_path.is_some(),
                                    |d| {
                                        d.child(
                                            gpui_component::button::Button::new(("put-back", i))
                                                .compact()
                                                .label("Put Back")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.update(
                                                        Some(WindowAction::PutBack {
                                                            id: id.clone(),
                                                        }),
                                                        cx,
                                                    )
                                                })),
                                        )
                                    },
                                )
                        })
                        .collect()
                }),
            )
            .flex_1(),
        )
    }
}
pub fn open(state: PathBuf, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(610.), px(520.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Trash — AmpleFile".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, move |w, cx| {
        w.set_window_title("Trash — AmpleFile");
        let view = cx.new(|cx| {
            let focus = cx.focus_handle();
            focus.focus(w);
            let mut view = TrashView {
                state,
                contents: Default::default(),
                busy: false,
                error: None,
                focus,
            };
            view.update(None, cx);
            view
        });
        cx.new(|cx| Root::new(view, w, cx))
    }) {
        eprintln!("Could not open Trash: {e}")
    }
}
